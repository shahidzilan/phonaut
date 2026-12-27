//! macOS: put the text on the clipboard, press Cmd+V, and put the old clipboard back.

use std::thread::sleep;
use std::time::Duration;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation};
use objc2_foundation::{NSArray, NSString};

use super::Landed;

// shortcut: macOS doesn't say when the text was read, so a program that takes longer than
// this gets the old clipboard. A pasteboard data provider would say it, see windows.rs.
const SETTLE: Duration = Duration::from_millis(500);
// shortcut: the key where V is on most keyboards, which is another letter on Dvorak.
const V: u16 = 9;

pub fn insert(text: &str, _right: bool) -> Landed {
    autoreleasepool(|_| {
        let clipboard = NSPasteboard::generalPasteboard();
        let old = read_all(&clipboard);
        clipboard.clearContents();
        if !clipboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
            return Landed::Nowhere;
        }
        keep_out_of_history(&clipboard);
        let ours = clipboard.changeCount();
        if press_paste().is_none() {
            return Landed::OnClipboard;
        }
        sleep(SETTLE);
        // If someone copied something new in the meantime, that comes first.
        if clipboard.changeCount() == ours {
            clipboard.clearContents();
            if !old.is_empty() {
                clipboard.writeObjects(&NSArray::from_retained_slice(&old));
                keep_out_of_history(&clipboard); // it is already in there from when it was copied
            }
        }
        Landed::Typed
    })
}

/// Everything on the clipboard in all its formats. The items themselves can't be put back.
fn read_all(clipboard: &NSPasteboard) -> Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> {
    let copy = |item: Retained<NSPasteboardItem>| {
        let copy = NSPasteboardItem::new();
        for format in item.types() {
            if let Some(data) = item.dataForType(&format) {
                copy.setData_forType(&data, &format);
            }
        }
        ProtocolObject::from_retained(copy)
    };
    clipboard.pasteboardItems().map(|items| items.iter().map(copy).collect()).unwrap_or_default()
}

/// The marks that clipboard managers agreed on, see nspasteboard.org.
fn keep_out_of_history(clipboard: &NSPasteboard) {
    for mark in ["org.nspasteboard.TransientType", "org.nspasteboard.ConcealedType"] {
        clipboard.setString_forType(&NSString::new(), &NSString::from_str(mark));
    }
}

fn press_paste() -> Option<()> {
    // Private: keys that are held at this moment don't mix in.
    let source = CGEventSource::new(CGEventSourceStateID::Private)?;
    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(Some(&source), V, down)?;
        CGEvent::set_flags(Some(&event), CGEventFlags::MaskCommand);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        sleep(Duration::from_millis(10));
    }
    Some(())
}
