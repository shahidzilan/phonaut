//! Watches the keyboard for the key that starts and ends a dictation.
//!
//! Every key press passes through here, on every system that is how global keys work.
//! Only the chosen key, Escape during a dictation, and "some other key" are passed on.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use handy_keys::{BlockingHotkeys, Error, Hotkey, Key, KeyEvent, KeyboardListener, Modifiers};

use crate::conductor::Event;
use crate::taps::Press;

pub struct Keys {
    chosen: Mutex<Hotkey>,
    /// Kept from other programs, because it is meant for Phonaut.
    blocked: BlockingHotkeys,
    /// A dictation is running, so Escape belongs to it.
    pub dictating: AtomicBool,
    capturing: AtomicBool,
    held: AtomicBool, // a modifier key is down
}

impl Keys {
    pub fn start(chosen: &str, tell: Sender<Event>) -> Arc<Keys> {
        let keys = Arc::new(Keys { chosen: Mutex::new(parse(chosen)), blocked: Arc::new(Mutex::new(HashSet::new())), dictating: AtomicBool::new(false), capturing: AtomicBool::new(false), held: AtomicBool::new(false) });
        let watched = keys.clone();
        thread::Builder::new().name("keys".into()).spawn(move || watch(&watched, &tell)).expect("a thread for the keyboard");
        keys
    }

    pub fn choose(&self, key: &str) {
        *self.chosen.lock().unwrap() = parse(key);
        self.block(false);
    }

    /// The left Ctrl or Shift is the chosen key, so pasting has to press the right one.
    pub fn uses_left(&self) -> bool {
        let chosen = *self.chosen.lock().unwrap();
        chosen.key.is_none() && [Modifiers::CTRL_LEFT, Modifiers::SHIFT_LEFT].contains(&chosen.modifiers)
    }

    /// Waits until no modifier key is held, or the paste shortcut would become something else.
    #[cfg(target_os = "linux")]
    pub fn hands_off(&self) {
        let start = Instant::now();
        while self.held.load(SeqCst) && start.elapsed() < Duration::from_secs(1) {
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The next key pressed is reported instead of being used.
    pub fn capture(&self, on: bool) {
        self.capturing.store(on, SeqCst);
    }

    fn block(&self, escape: bool) {
        let chosen = *self.chosen.lock().unwrap();
        let mut blocked = self.blocked.lock().unwrap();
        blocked.clear();
        // Ctrl and Shift alone do nothing in other programs, so they keep working there.
        // Alt and the Windows key alone would open menus.
        if chosen.key.is_some() || chosen.modifiers.intersects(Modifiers::OPT | Modifiers::CMD | Modifiers::FN) {
            blocked.insert(chosen);
        }
        if escape {
            blocked.extend([Modifiers::empty(), chosen.modifiers].map(|modifiers| Hotkey { modifiers, key: Some(Key::Escape) }));
        }
    }
}

/// Someone else is at the screen now. The keyboard still reaches this account's programs then.
#[cfg(target_os = "linux")]
pub fn away() -> bool {
    let Ok(session) = std::env::var("XDG_SESSION_ID") else { return false };
    let said = std::process::Command::new("loginctl").args(["show-session", &session, "--property=Active", "--value"]).output();
    said.is_ok_and(|said| said.stdout.starts_with(b"no"))
}

fn parse(key: &str) -> Hotkey {
    key.parse().unwrap_or(Hotkey { modifiers: Modifiers::CTRL_RIGHT, key: None })
}

fn watch(keys: &Keys, tell: &Sender<Event>) {
    let mut failed = false;
    loop {
        // shortcut: on Linux nothing is held back, because all typing would have to run through
        // this process and hang with it. Escape reaches the other program there too.
        let listener = if cfg!(target_os = "linux") {
            KeyboardListener::new()
        } else {
            // Without the right to hold keys back, being able to see them is still enough.
            KeyboardListener::new_with_blocking(keys.blocked.clone()).or_else(|_| KeyboardListener::new())
        };
        match listener {
            Ok(listener) => {
                failed = false;
                keys.block(false);
                if tell.send(Event::KeysReady).is_err() {
                    return;
                }
                let mut hand = Hand::default();
                loop {
                    let wait = if hand.guarding { Duration::from_millis(100) } else { Duration::from_secs(3600) };
                    match listener.recv_timeout(wait) {
                        Ok(event) => hand.feel(keys, tell, event),
                        Err(Error::Timeout) => hand.settle(keys),
                        Err(_) => break,
                    }
                }
            }
            Err(e) if !failed => {
                failed = true;
                let _ = tell.send(Event::KeysFailed(e.to_string()));
            }
            Err(_) => {}
        }
        thread::sleep(Duration::from_secs(1)); // the permission may be granted any moment
    }
}

/// A held key repeats itself sooner than this, on the slowest setting too.
const LOST: Duration = Duration::from_millis(1500);

/// What is known about the keys that are down right now.
#[derive(Default)]
struct Hand {
    down: bool,           // the chosen key
    repeated: Option<Instant>, // when it last said so
    escape: bool,         // the Escape key
    guarding: bool,       // Escape is being kept from other programs
    captured: Option<Modifiers>, // most modifiers held at once while capturing
}

impl Hand {
    fn feel(&mut self, keys: &Keys, tell: &Sender<Event>, event: KeyEvent) {
        let now = Instant::now();
        keys.held.store(!event.modifiers.is_empty(), SeqCst);
        let say = |press| drop(tell.send(Event::Key(press, now)));
        if keys.capturing.load(SeqCst) {
            return self.capture(keys, tell, event);
        }
        self.captured = None;
        let chosen = *keys.chosen.lock().unwrap();
        let down = match chosen.key {
            Some(key) if event.key == Some(key) => event.is_key_down && (self.down || chosen.modifiers.matches(event.modifiers)),
            Some(_) => self.down,
            None if self.down => event.modifiers.contains(chosen.modifiers),
            None => event.key.is_none() && event.is_key_down && chosen.modifiers.matches(event.modifiers),
        };
        let pressed = event.is_key_down && chosen.key.is_some() && event.key == chosen.key;
        let before = if pressed { self.repeated.replace(now) } else { None };
        if down != self.down {
            self.down = down;
            if down {
                self.guarding = true;
                keys.block(true);
            }
            say(if down { Press::Down } else { Press::Up });
        } else if pressed && before.is_some_and(|at| now - at > LOST) {
            say(Press::Escape); // it came up unseen, behind the lock screen, and what was heard since is nobody's dictation
        } else if event.key == Some(Key::Escape) {
            self.escape = event.is_key_down;
            if event.is_key_down {
                say(Press::Escape);
            }
        } else if event.is_key_down && event.key != chosen.key && !is_mouse(event.key) {
            say(Press::Other);
        }
        self.settle(keys);
    }

    /// Hands Escape back once the dictation is over and the key has come up again.
    fn settle(&mut self, keys: &Keys) {
        if self.guarding && !self.down && !self.escape && !keys.dictating.load(SeqCst) {
            self.guarding = false;
            keys.block(false);
        }
    }

    /// A normal key counts when it goes down, a modifier when it comes up on its own.
    fn capture(&mut self, keys: &Keys, tell: &Sender<Event>, event: KeyEvent) {
        let hotkey = match event.key {
            Some(Key::Escape) if event.is_key_down => None,
            Some(key) if event.is_key_down && !is_mouse(event.key) => {
                let hotkey = Hotkey { modifiers: either_side(event.modifiers), key: Some(key) };
                if is_needed(hotkey.modifiers, key) {
                    self.captured = None; // letting go of Alt after Alt+Tab is not a choice either
                    let _ = tell.send(Event::KeyRefused);
                    return;
                }
                Some(hotkey)
            }
            Some(_) => return,
            None if event.is_key_down => {
                self.captured = Some(event.modifiers);
                return;
            }
            None => match self.captured.take() {
                Some(modifiers) => Some(Hotkey { modifiers, key: None }),
                None => return, // it was already down when the capture began
            },
        };
        self.captured = None;
        self.down = hotkey.is_some_and(|h| h.key.is_some()); // its repeats are not new presses
        keys.capture(false);
        let _ = tell.send(Event::KeyChosen(hotkey.map(|h| h.to_string())));
    }
}

fn is_mouse(key: Option<Key>) -> bool {
    matches!(key, Some(Key::MouseLeft | Key::MouseRight | Key::MouseMiddle | Key::MouseX1 | Key::MouseX2))
}

/// Keys that would be missed, or pressed by accident, if they started a dictation.
fn is_needed(modifiers: Modifiers, key: Key) -> bool {
    use Key::*;
    match key {
        Tab | V => true, // switching windows, and pasting
        Insert | F4 => !modifiers.is_empty(), // pasting too, and closing windows
        F1 | F2 | F3 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 | F13 | F14 | F15 | F16 | F17 | F18 | F19 | F20 | F21 | F22 | F23 | F24 | CapsLock | ScrollLock | ContextMenu | JisEisu | JisKana => false,
        _ => !modifiers.intersects(Modifiers::CTRL | Modifiers::OPT | Modifiers::CMD | Modifiers::FN), // Shift alone still types
    }
}

/// "Ctrl + Space" should work with either Ctrl key.
fn either_side(modifiers: Modifiers) -> Modifiers {
    [Modifiers::CTRL, Modifiers::OPT, Modifiers::SHIFT, Modifiers::CMD, Modifiers::FN].into_iter().filter(|m| m.intersects(modifiers)).fold(Modifiers::empty(), |all, m| all | m)
}

/// The key's name as printed on keyboards here, one part per keycap.
pub fn caps(key: &str) -> Vec<String> {
    let hotkey = parse(key);
    let (option, command) = if cfg!(target_os = "macos") {
        ("Option", "Command")
    } else if cfg!(windows) {
        ("Alt", "Win")
    } else {
        ("Alt", "Super")
    };
    let mut caps = Vec::new();
    for (left, right, name) in [
        (Modifiers::CTRL_LEFT, Modifiers::CTRL_RIGHT, "Ctrl"),
        (Modifiers::OPT_LEFT, Modifiers::OPT_RIGHT, option),
        (Modifiers::SHIFT_LEFT, Modifiers::SHIFT_RIGHT, "Shift"),
        (Modifiers::CMD_LEFT, Modifiers::CMD_RIGHT, command),
    ] {
        match (hotkey.modifiers.contains(left), hotkey.modifiers.contains(right)) {
            (true, true) => caps.push(name.to_string()),
            (true, false) => caps.push(format!("Left {name}")),
            (false, true) => caps.push(format!("Right {name}")),
            _ => {}
        }
    }
    if hotkey.modifiers.contains(Modifiers::FN) {
        caps.push("Fn".into());
    }
    caps.extend(hotkey.key.map(|key| match key {
        Key::CapsLock => "Caps Lock".into(),
        Key::ScrollLock => "Scroll Lock".into(),
        Key::ContextMenu => "Menu".into(),
        Key::Return => "Enter".into(),
        key => key.to_string(),
    }));
    caps
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn event(modifiers: Modifiers, key: Option<Key>, is_key_down: bool) -> KeyEvent {
        KeyEvent { modifiers, key, is_key_down, changed_modifier: None }
    }

    fn keys(chosen: &str) -> (Keys, Sender<Event>, Receiver<Event>) {
        let (tell, told) = channel();
        (Keys { chosen: Mutex::new(parse(chosen)), blocked: Default::default(), dictating: AtomicBool::new(false), capturing: AtomicBool::new(false), held: AtomicBool::new(false) }, tell, told)
    }

    fn presses(told: &Receiver<Event>) -> Vec<Press> {
        told.try_iter().filter_map(|e| if let Event::Key(press, _) = e { Some(press) } else { None }).collect()
    }

    const CTRL: Modifiers = Modifiers::CTRL_RIGHT;
    const NONE: Modifiers = Modifiers::empty();

    #[test]
    fn a_modifier_alone() {
        let (keys, tell, told) = keys("CtrlRight");
        let mut hand = Hand::default();
        for e in [event(CTRL, None, true), event(CTRL, Some(Key::C), true), event(CTRL, Some(Key::C), false), event(NONE, None, false), event(NONE, Some(Key::A), true)] {
            hand.feel(&keys, &tell, e);
        }
        assert_eq!(presses(&told), [Press::Down, Press::Other, Press::Up, Press::Other]);
        // The other Ctrl key, or Right Ctrl on top of Shift, is something else.
        hand.feel(&keys, &tell, event(Modifiers::CTRL_LEFT, None, true));
        hand.feel(&keys, &tell, event(CTRL | Modifiers::SHIFT_LEFT, None, true));
        assert!(!presses(&told).contains(&Press::Down));
    }

    #[test]
    fn a_function_key_and_its_repeats() {
        let (keys, tell, told) = keys("F8");
        keys.block(false);
        assert_eq!(keys.blocked.lock().unwrap().len(), 1);
        let mut hand = Hand::default();
        for e in [event(NONE, Some(Key::F8), true), event(NONE, Some(Key::F8), true), event(NONE, Some(Key::F8), true), event(NONE, Some(Key::F8), false)] {
            hand.feel(&keys, &tell, e);
        }
        assert_eq!(presses(&told), [Press::Down, Press::Up]);
        // Let go behind the lock screen, and pressed again much later.
        hand.feel(&keys, &tell, event(NONE, Some(Key::F8), true));
        hand.repeated = Instant::now().checked_sub(Duration::from_secs(60));
        hand.feel(&keys, &tell, event(NONE, Some(Key::F8), true));
        assert_eq!(presses(&told), [Press::Down, Press::Escape]);
    }

    #[test]
    fn escape_is_only_taken_during_a_dictation() {
        let (keys, tell, _told) = keys("CtrlRight");
        let taken = |keys: &Keys| keys.blocked.lock().unwrap().iter().any(|h| h.key == Some(Key::Escape));
        let mut hand = Hand::default();
        hand.feel(&keys, &tell, event(CTRL, None, true));
        assert!(taken(&keys));
        keys.dictating.store(true, SeqCst);
        hand.feel(&keys, &tell, event(NONE, None, false));
        assert!(taken(&keys));
        hand.feel(&keys, &tell, event(NONE, Some(Key::Escape), true));
        keys.dictating.store(false, SeqCst);
        hand.settle(&keys);
        assert!(taken(&keys), "its release belongs to the dictation too");
        hand.feel(&keys, &tell, event(NONE, Some(Key::Escape), false));
        assert!(!taken(&keys));
    }

    #[test]
    fn choosing_a_key() {
        let chosen = |events: &[KeyEvent]| {
            let (keys, tell, told) = keys("CtrlRight");
            keys.capture(true);
            let mut hand = Hand::default();
            events.iter().for_each(|e| hand.feel(&keys, &tell, *e));
            told.try_iter().find_map(|e| if let Event::KeyChosen(key) = e { Some(key) } else { None })
        };
        assert_eq!(chosen(&[event(Modifiers::OPT_RIGHT, None, true), event(NONE, None, false)]), Some(Some("OptRight".into())));
        assert_eq!(chosen(&[event(Modifiers::CTRL_LEFT, None, true), event(Modifiers::CTRL_LEFT, Some(Key::Space), true)]), Some(Some("Ctrl+Space".into())));
        assert_eq!(chosen(&[event(NONE, Some(Key::F9), true)]), Some(Some("F9".into())));
        assert_eq!(chosen(&[event(NONE, Some(Key::Escape), true)]), Some(None));
        assert_eq!(chosen(&[event(NONE, Some(Key::A), true)]), None);
        assert_eq!(chosen(&[event(Modifiers::SHIFT_LEFT, None, true), event(Modifiers::SHIFT_LEFT, Some(Key::A), true)]), None, "a capital letter");
        // Switching windows and pasting have to keep working, and letting go of Alt after that is not a choice.
        for (modifier, key) in [(Modifiers::OPT_LEFT, Key::Tab), (Modifiers::CTRL_LEFT, Key::V), (Modifiers::SHIFT_LEFT, Key::Insert)] {
            assert_eq!(chosen(&[event(modifier, None, true), event(modifier, Some(key), true), event(modifier, Some(key), false), event(NONE, None, false)]), None, "{key}");
        }
        assert_eq!(chosen(&[event(NONE, None, false)]), None);
    }

    #[test]
    fn names_on_keycaps() {
        assert_eq!(caps("CtrlRight"), ["Right Ctrl"]);
        assert_eq!(caps("Ctrl+Space"), ["Ctrl", "Space"]);
        assert_eq!(caps("nonsense"), ["Right Ctrl"]);
    }
}
