//! Runs each dictation from key press to typed text. All of its state lives here, on
//! one thread, and everything that happens arrives as an event.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use handy_recorder::ErrorKind;
use tauri::{AppHandle, Emitter};
use transcribe_cpp::CancelToken;

use crate::engine::{Guess, Job};
use crate::microphone::Microphone;
use crate::store::Entry;
use crate::strip::Strip;
use crate::taps::{Act, Press, Taps};
use crate::typist::Landed;
use crate::ui::{Problem, Shared};
use crate::voice::{MARGIN, Meter, Take};
use crate::{ui, words};

pub enum Event {
    Key(Press, Instant),
    KeysReady,
    KeysFailed(String),
    /// While choosing a key: the new one, or none if that was cancelled.
    KeyChosen(Option<String>),
    KeyRefused,
    Finish,
    Discard,
    /// Starts hands-free or finishes, for a second launch with --toggle.
    Toggle,
    /// The microphone check during setup.
    Check(bool),
    Sound(u64, Vec<f32>),
    MicrophoneLost(u64, ErrorKind),
    /// The last of a dictation's sound has arrived.
    Ended(u64),
    Text(u64, Result<String, String>),
    EngineFailed(String),
    Landed(Landed),
}

const TAIL: Duration = Duration::from_millis(180); // people let go while still saying the last syllable
const LONGEST: usize = 30 * 60 * 1000 / 30; // chunks in half an hour, in case hands-free is forgotten
const CHECK: u64 = 0;

struct Dictation {
    id: u64,
    at: u64,
    microphone: Option<Microphone>, // none once it has stopped listening
    take: Take,
    parts: usize, // sent to the engine
    guess: Option<Guess>, // the text so far, being written down during a pause
    texts: Vec<String>,
    failed: bool,
    ended: bool,
}

pub struct Conductor {
    app: AppHandle,
    shared: Arc<Shared>,
    engine: Sender<Job>,
    typist: Sender<String>,
    strip: Option<Strip>,
    taps: Taps,
    dictations: VecDeque<Dictation>, // oldest first, and only the last can be listening
    closing: Option<Instant>,
    check: Option<(Microphone, Meter)>,
    ready: VecDeque<String>, // texts to type once no key is held
    typing: usize,           // texts on their way
    last: u64,
}

impl Conductor {
    pub fn new(app: AppHandle, shared: Arc<Shared>, engine: Sender<Job>, typist: Sender<String>, strip: Option<Strip>) -> Conductor {
        Conductor { app, shared, engine, typist, strip, taps: Taps::Idle, dictations: VecDeque::new(), closing: None, check: None, ready: VecDeque::new(), typing: 0, last: CHECK }
    }

    pub fn run(mut self, inbox: Receiver<Event>) {
        loop {
            let next = [self.taps.deadline(), self.closing, self.strip.as_ref().and_then(Strip::deadline)].into_iter().flatten().min();
            match inbox.recv_timeout(next.map_or(Duration::MAX, |at| at.saturating_duration_since(Instant::now()))) {
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.catch_up(Instant::now());
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Key(Press::Other, _) if self.typing > 0 => {} // the paste shortcut
            Event::Key(press, at) => {
                if let Some(act) = self.taps.press(press, at) {
                    self.act(act);
                }
            }
            Event::Toggle if self.listening() => self.stop(Act::Finish),
            Event::Toggle => {
                self.taps = Taps::HandsFree;
                self.act(Act::Start);
            }
            Event::Finish if self.listening() => self.stop(Act::Finish),
            Event::Discard if self.listening() => self.stop(Act::Discard),
            Event::Finish | Event::Discard => {}
            Event::Check(on) => self.check_microphone(on),
            Event::Sound(CHECK, sound) => {
                if let Some((_, meter)) = &mut self.check {
                    let _ = self.app.emit("level", meter.hear(&sound).0);
                }
            }
            Event::Sound(id, sound) => self.hear(id, &sound),
            Event::MicrophoneLost(id, kind) => {
                self.shared.set_problem(&self.app, |p| p.microphone = Some(Problem::microphone(kind)));
                if self.listening() && self.last == id {
                    self.stop(Act::Finish); // what was said until now still counts
                } else if id == CHECK {
                    self.check = None;
                }
            }
            Event::Ended(id) => {
                if let Some(d) = self.dictations.iter_mut().find(|d| d.id == id) {
                    d.ended = true;
                    let part = d.take.last_part();
                    self.write_down(id, part);
                }
                self.deliver();
            }
            Event::Text(id, text) => {
                if text.is_ok() {
                    self.shared.set_problem(&self.app, |p| p.engine = None); // it may have failed before
                }
                if let Some(d) = self.dictations.iter_mut().find(|d| d.id == id) {
                    d.failed |= text.is_err();
                    d.texts.push(text.unwrap_or_default());
                }
                self.deliver();
            }
            Event::Landed(landed) => {
                self.typing -= 1;
                match landed {
                    Landed::Typed => {}
                    Landed::OnClipboard if cfg!(target_os = "macos") => self.note("Copied. Press ⌘V to paste it"),
                    Landed::OnClipboard => self.note("Copied. Press Ctrl+V to paste it"),
                    Landed::Nowhere if self.shared.store.settings().keep_history => self.note("Couldn’t type that. It’s in your dictations"),
                    Landed::Nowhere => self.note("Couldn’t type that. Please say it again"),
                }
            }
            Event::EngineFailed(why) => self.shared.set_problem(&self.app, |p| p.engine = Some(Problem::engine(&why))),
            Event::KeysReady => self.shared.set_problem(&self.app, |p| p.keys = None),
            Event::KeysFailed(why) => self.shared.set_problem(&self.app, |p| p.keys = Some(Problem::keys(&why))),
            Event::KeyChosen(key) => ui::key_chosen(&self.app, &self.shared, key),
            Event::KeyRefused => drop(self.app.emit("key-refused", ())),
        }
    }

    fn catch_up(&mut self, now: Instant) {
        if let Some(act) = self.taps.wait_over(now) {
            self.act(act);
        }
        if self.closing.is_some_and(|at| now >= at) {
            self.close();
        }
        // A held key would turn the paste shortcut into something else.
        if !self.taps.busy() {
            self.typing += self.ready.len();
            self.ready.drain(..).for_each(|text| drop(self.typist.send(text)));
        }
        if self.closing.is_none() {
            self.show_phase(match self.dictations.back() {
                Some(d) if d.microphone.is_some() && matches!(self.taps, Taps::HandsFree) => "handsfree",
                Some(d) if d.microphone.is_some() => "listening",
                Some(_) => "writing",
                None if self.check.is_some() => "check",
                None => "idle",
            });
        }
        if let Some(strip) = &mut self.strip {
            strip.catch_up(now);
        }
    }

    fn show_phase(&mut self, phase: &'static str) {
        if self.shared.set_phase(phase) {
            let _ = self.app.emit("phase", phase);
            ui::show_live(&self.app, matches!(phase, "listening" | "handsfree" | "check"));
            if let Some(strip) = &mut self.strip {
                strip.follow(phase, self.shared.store.settings().strip);
            }
        }
    }

    fn listening(&self) -> bool {
        self.dictations.back().is_some_and(|d| d.microphone.is_some())
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Start => self.begin(),
            Act::HandsFree => {}
            Act::Finish => {
                let quiet = self.dictations.back().is_some_and(|d| d.take.quiet() >= MARGIN); // so there is no last syllable to wait for
                self.closing = self.listening().then(|| Instant::now() + if quiet { Duration::ZERO } else { TAIL });
            }
            Act::Discard => {
                self.closing = None;
                if self.listening() {
                    self.dictations.pop_back();
                    self.shared.keys.dictating.store(false, SeqCst);
                }
            }
        }
    }

    /// Ends the dictation from somewhere other than its key.
    fn stop(&mut self, act: Act) {
        self.taps = Taps::Idle;
        self.act(act);
    }

    fn begin(&mut self) {
        if self.listening() {
            self.close(); // the previous one was still waiting for its last syllable
            self.show_phase("writing"); // so that the line starts anew
        }
        self.check = None;
        self.last += 1;
        self.shared.keys.dictating.store(true, SeqCst);
        let _ = self.engine.send(Job::Wake);
        self.show_phase("listening"); // a wireless microphone can take a second to open
        match Microphone::open(self.shared.store.settings().microphone, self.last, self.shared.tell.clone()) {
            Ok(microphone) => {
                self.shared.set_problem(&self.app, |p| p.microphone = None);
                let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64);
                self.dictations.push_back(Dictation { id: self.last, at, microphone: Some(microphone), take: Take::default(), parts: 0, guess: None, texts: Vec::new(), failed: false, ended: false });
            }
            Err(kind) => {
                self.taps = Taps::Idle;
                self.shared.keys.dictating.store(false, SeqCst);
                let problem = Problem::microphone(kind);
                self.note(problem.title);
                self.shared.set_problem(&self.app, |p| p.microphone = Some(problem));
            }
        }
    }

    /// Stops listening. The rest of the sound is already on its way here, before `Ended`.
    fn close(&mut self) {
        self.closing = None;
        if let Some(d) = self.dictations.back_mut()
            && let Some(microphone) = d.microphone.take()
        {
            microphone.stop();
            let _ = self.shared.tell.send(Event::Ended(d.id));
            self.shared.keys.dictating.store(false, SeqCst);
        }
    }

    fn hear(&mut self, id: u64, sound: &[f32]) {
        let Some(d) = self.dictations.iter_mut().find(|d| d.id == id) else { return };
        let level = d.take.hear(sound);
        if d.take.quiet() < MARGIN {
            d.guess = None; // they went on talking
        }
        if let Some(sound) = d.take.at_pause() {
            let (settings, wanted) = (self.shared.store.settings(), CancelToken::new());
            d.guess = Some(Guess(wanted.clone()));
            let _ = self.engine.send(Job::Guess { sound, language: settings.language, tidy: settings.tidy, wanted });
        }
        let (listening, long) = (d.microphone.is_some(), d.take.levels.len() >= LONGEST);
        if let Some(part) = d.take.full_part() {
            self.write_down(id, Some(part));
        }
        if listening {
            let _ = self.app.emit("level", level);
            if long && self.closing.is_none() {
                self.stop(Act::Finish);
            }
        }
    }

    fn write_down(&mut self, id: u64, part: Option<Vec<f32>>) {
        if let (Some(sound), Some(d)) = (part, self.dictations.iter_mut().find(|d| d.id == id)) {
            d.parts += 1;
            let settings = self.shared.store.settings();
            let _ = self.engine.send(Job::Hear { take: id, sound, language: settings.language, tidy: settings.tidy });
        }
    }

    /// Hands over every dictation that is completely written down, in the order spoken.
    fn deliver(&mut self) {
        while let Some(d) = self.dictations.pop_front_if(|d| d.ended && d.texts.len() == d.parts) {
            let settings = self.shared.store.settings();
            let text = words::polish(&d.texts.join(" "), &settings.words);
            if text.is_empty() {
                if d.failed {
                    self.note("That didn’t work. Please say it again");
                } else if d.take.levels.len() > 20 {
                    self.note("Didn’t catch any words");
                }
                continue;
            }
            if settings.keep_history {
                let entry = Entry { at: d.at, seconds: d.take.levels.len() as f32 * 0.03, text: text.clone(), trace: d.take.trace() };
                let _ = self.shared.store.change_history(|h| h.insert(0, entry.clone()));
                let _ = self.app.emit("entry", entry);
            }
            let space = if settings.space { words::gap(&text) } else { "" };
            self.ready.push_back(text + space);
        }
    }

    fn check_microphone(&mut self, on: bool) {
        self.check = None;
        if !on || self.listening() {
            return;
        }
        match Microphone::open(self.shared.store.settings().microphone, CHECK, self.shared.tell.clone()) {
            Ok(microphone) => {
                self.shared.set_problem(&self.app, |p| p.microphone = None);
                self.check = Some((microphone, Meter::default()));
            }
            Err(kind) => self.shared.set_problem(&self.app, |p| p.microphone = Some(Problem::microphone(kind))),
        }
    }

    /// Something the person needs to know, even with the strip turned off.
    fn note(&mut self, text: &str) {
        if let Some(strip) = &mut self.strip {
            strip.note(text);
        } else {
            let _ = std::process::Command::new("notify-send").args(["Phonaut", text]).spawn(); // only Wayland has no strip
        }
    }
}
