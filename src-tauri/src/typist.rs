//! Types text into whatever program is in front, by borrowing the clipboard.

use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use crate::conductor::Event;
use crate::keys::Keys;

#[cfg_attr(windows, path = "typist/windows.rs")]
#[cfg_attr(target_os = "macos", path = "typist/macos.rs")]
#[cfg_attr(target_os = "linux", path = "typist/linux.rs")]
mod system;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Landed {
    Typed,
    /// Nothing took the text, so it waits on the clipboard for the person to paste.
    OnClipboard,
    /// Not even the clipboard could be used.
    Nowhere,
}

/// Texts are typed one after another, on their own thread.
pub fn start(keys: Arc<Keys>, tell: Sender<Event>) -> Sender<String> {
    let (texts, inbox) = channel::<String>();
    thread::Builder::new()
        .name("typist".into())
        .spawn(move || {
            #[cfg(target_os = "linux")]
            system::plug_in();
            for text in inbox {
                #[cfg(target_os = "linux")]
                keys.hands_off();
                let _ = tell.send(Event::Landed(system::insert(&text, keys.uses_left())));
            }
        })
        .expect("a thread for typing");
    texts
}
