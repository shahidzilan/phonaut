//! Linux: put the text on both clipboards, press Shift+Insert, and put the old ones back.
//!
//! Shift+Insert pastes in normal programs (from the clipboard) and in terminals (from the
//! selection), whatever letters the keyboard has. A virtual keyboard presses it, which
//! works the same on X11 and on Wayland.

use std::cell::RefCell;
use std::io::Result;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use arboard::{ClearExtLinux, Clipboard, GetExtLinux, ImageData, LinuxClipboardKind, SetExtLinux};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};

use super::Landed;

// shortcut: nothing says when the text was read, so a program that takes longer than this
// gets the old clipboard. Serving the clipboard ourselves would say it, see windows.rs.
const SETTLE: Duration = Duration::from_millis(600);
const PLUGGED_IN: Duration = Duration::from_millis(600); // until the desktop listens to a new keyboard

thread_local! {
    static KEYBOARD: RefCell<Option<VirtualDevice>> = const { RefCell::new(None) };
    /// Kept, because what is on the clipboard goes with the program that put it there.
    static CLIPBOARD: RefCell<Option<Clipboard>> = const { RefCell::new(None) };
}

/// With `right`, the right Shift key is pressed, because the left one starts a dictation.
pub fn insert(text: &str, right: bool) -> Landed {
    CLIPBOARD.with_borrow_mut(|clipboard| {
        if clipboard.is_none() {
            *clipboard = Clipboard::new().ok();
        }
        let Some(clipboard) = clipboard else { return Landed::Nowhere };
        let old = [LinuxClipboardKind::Clipboard, LinuxClipboardKind::Primary].map(|kind| (kind, read(clipboard, kind)));
        if clipboard.set().exclude_from_history().text(text).is_err() {
            return Landed::Nowhere;
        }
        let _ = clipboard.set().clipboard(LinuxClipboardKind::Primary).exclude_from_history().text(text); // some desktops have none
        if press_paste(right).is_err() {
            return Landed::OnClipboard;
        }
        sleep(SETTLE);
        // If someone copied something new in the meantime, that comes first.
        if clipboard.get_text().is_ok_and(|now| now == text) {
            old.into_iter().for_each(|(kind, old)| give_back(clipboard, kind, old));
        }
        Landed::Typed
    })
}

/// Done early, so the first dictation doesn't have to wait for it.
pub fn plug_in() {
    KEYBOARD.with_borrow_mut(|keyboard| *keyboard = new_keyboard().ok());
}

fn new_keyboard() -> Result<VirtualDevice> {
    // With only two keys it would not count as a keyboard.
    let keys: AttributeSet<KeyCode> = (1..249).map(KeyCode::new).collect();
    VirtualDevice::builder()?.name("Phonaut").with_keys(&keys)?.build()
}

fn press_paste(right: bool) -> Result<()> {
    KEYBOARD.with_borrow_mut(|keyboard| {
        if keyboard.is_none() {
            *keyboard = Some(new_keyboard()?);
            sleep(PLUGGED_IN);
        }
        let shift = if right { KeyCode::KEY_RIGHTSHIFT } else { KeyCode::KEY_LEFTSHIFT };
        for (key, down) in [(shift, 1), (KeyCode::KEY_INSERT, 1), (KeyCode::KEY_INSERT, 0), (shift, 0)] {
            keyboard.as_mut().unwrap().emit(&[InputEvent::new(EventType::KEY.0, key.0, down)])?;
            sleep(Duration::from_millis(8));
        }
        Ok(())
    })
}

enum Old {
    Files(Vec<PathBuf>),
    Html(String, Option<String>),
    Text(String),
    Image(ImageData<'static>),
    Nothing,
}

fn read(clipboard: &mut Clipboard, kind: LinuxClipboardKind) -> Old {
    let text = clipboard.get().clipboard(kind).text().ok();
    if let Some(files) = clipboard.get().clipboard(kind).file_list().ok().filter(|files| !files.is_empty()) {
        Old::Files(files)
    } else if let Ok(html) = clipboard.get().clipboard(kind).html() {
        Old::Html(html, text)
    } else if let Some(text) = text {
        Old::Text(text)
    } else {
        clipboard.get().clipboard(kind).image().map_or(Old::Nothing, Old::Image)
    }
}

fn give_back(clipboard: &mut Clipboard, kind: LinuxClipboardKind, old: Old) {
    if let Old::Nothing = old {
        let _ = clipboard.clear_with().clipboard(kind);
        return;
    }
    let set = clipboard.set().clipboard(kind).exclude_from_history(); // it is in there from when it was copied
    let _ = match old {
        Old::Files(files) => set.file_list(&files),
        Old::Html(html, text) => set.html(html, text),
        Old::Text(text) => set.text(text),
        Old::Image(image) => set.image(image),
        Old::Nothing => Ok(()),
    };
}
