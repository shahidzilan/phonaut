//! Windows: offer the text on the clipboard, press Ctrl+V, and put the old clipboard
//! back once the other program has really taken it.
//!
//! Waiting a fixed time instead would paste the old clipboard into slow programs. So
//! the text is only promised: Windows asks for it at the moment someone reads it,
//! which also tells when nobody did.

use std::cell::RefCell;
use std::mem::size_of;
use std::ptr;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner, GetOpenClipboardWindow, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_LCONTROL,
    VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW,
    WM_RENDERFORMAT, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use super::Landed;

const PATIENCE: Duration = Duration::from_millis(1500); // for someone to take the text
const SETTLE: Duration = Duration::from_millis(300); // after the target took it
const SETTLE_LONGER: Duration = Duration::from_millis(900); // after someone else did, like a clipboard manager
const KEEP_TIME: Duration = Duration::from_millis(400); // for copying the old clipboard
const KEEP_SIZE: usize = 256 << 20;

const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_DIBV5: u32 = 17;

/// The promised text, and when and by which process it was first read.
struct Promise {
    text: Vec<u16>,
    taken: Option<(Instant, u32)>,
}

thread_local! {
    static PROMISE: RefCell<Option<Promise>> = const { RefCell::new(None) };
}

/// With `right`, the keys on that side press paste, because a left one starts a dictation.
pub fn insert(text: &str, right: bool) -> Landed {
    let text: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    hands_off();
    let Some(window) = Window::new() else { return Landed::Nowhere };
    let target = unsafe { GetForegroundWindow() };
    let Some(old) = window.promise(&text) else { return Landed::Nowhere };
    press_paste(target, right);
    let pressed = Instant::now();
    loop {
        window.wait(Duration::from_millis(15));
        match PROMISE.with_borrow(|p| p.as_ref().and_then(|p| p.taken)) {
            Some((at, by)) if at.max(pressed).elapsed() > if by == process(target) { SETTLE } else { SETTLE_LONGER } => {
                window.give_back(&old);
                return Landed::Typed;
            }
            None if pressed.elapsed() > PATIENCE => {
                return if window.leave(&text) { Landed::OnClipboard } else { Landed::Nowhere };
            }
            _ => {}
        }
    }
}

/// Waits until no modifier key is held, or Ctrl+V would become something else.
fn hands_off() {
    let start = Instant::now();
    let held = || [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
    while held() && start.elapsed() < Duration::from_secs(1) {
        sleep(Duration::from_millis(10));
    }
}

fn process(window: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

fn press_paste(target: HWND, right: bool) {
    let mut name = [0u16; 64];
    let size = unsafe { GetClassNameW(target, &mut name) } as usize;
    let class = String::from_utf16_lossy(&name[..size]);
    // In these, Ctrl+V means something else and Shift+Insert pastes.
    let terminal = ["mintty", "PuTTY", "KiTTY", "org.wezfurlong.wezterm", "Emacs", "Vim"].contains(&class.as_str());
    let none = KEYBD_EVENT_FLAGS(0);
    let (modifier, side, key, extended) = match (terminal, right) {
        (true, true) => (VK_RSHIFT, none, VK_INSERT, KEYEVENTF_EXTENDEDKEY),
        (true, false) => (VK_LSHIFT, none, VK_INSERT, KEYEVENTF_EXTENDEDKEY),
        (false, true) => (VK_RCONTROL, KEYEVENTF_EXTENDEDKEY, VK_V, none),
        (false, false) => (VK_LCONTROL, none, VK_V, none),
    };
    let stroke = |key: VIRTUAL_KEY, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) } as u16, dwFlags: flags, ..Default::default() } },
    };
    let strokes = [stroke(modifier, side), stroke(key, extended), stroke(key, extended | KEYEVENTF_KEYUP), stroke(modifier, side | KEYEVENTF_KEYUP)];
    unsafe { SendInput(&strokes, size_of::<INPUT>() as i32) };
}

/// What was on the clipboard: each format with its bytes.
type Clipboard = Vec<(u32, Vec<u8>)>;

/// A hidden window, because only a window can promise clipboard data.
struct Window(HWND);

impl Window {
    fn new() -> Option<Window> {
        let class = WNDCLASSW { lpfnWndProc: Some(answer), lpszClassName: w!("PhonautClipboard"), ..Default::default() };
        unsafe {
            RegisterClassW(&class); // fails after the first time, which is fine
            CreateWindowExW(Default::default(), class.lpszClassName, PCWSTR::null(), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).ok().map(Window)
        }
    }

    /// Runs with the clipboard open. Other programs hold it for a moment now and then.
    fn open<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        for _ in 0..40 {
            if unsafe { OpenClipboard(Some(self.0)) }.is_ok() {
                let result = work();
                let _ = unsafe { CloseClipboard() };
                return Some(result);
            }
            sleep(Duration::from_millis(10));
        }
        None
    }

    /// Replaces the clipboard with a promise of the text and returns what was there.
    fn promise(&self, text: &[u16]) -> Option<Clipboard> {
        PROMISE.set(Some(Promise { text: text.to_vec(), taken: None }));
        self.open(|| {
            let old = read_all();
            unsafe {
                let _ = EmptyClipboard();
                let _ = SetClipboardData(CF_UNICODETEXT, None); // "ask me when someone wants it"
            }
            keep_out_of_history();
            old
        })
    }

    fn give_back(&self, old: &Clipboard) {
        // Someone copied something new in the meantime, and that comes first.
        if unsafe { GetClipboardOwner() }.ok() != Some(self.0) {
            return;
        }
        self.open(|| {
            let _ = unsafe { EmptyClipboard() };
            if !old.is_empty() {
                old.iter().for_each(|(format, bytes)| put(*format, bytes));
                keep_out_of_history(); // it is already in there from when it was copied
            }
        });
    }

    /// Puts the text on the clipboard for good, like a normal copy that stays on this computer.
    fn leave(&self, text: &[u16]) -> bool {
        self.open(|| {
            let _ = unsafe { EmptyClipboard() };
            put(CF_UNICODETEXT, bytes_of(text));
            put(unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) }, &0u32.to_ne_bytes());
        })
        .is_some()
    }

    fn wait(&self, time: Duration) {
        unsafe {
            MsgWaitForMultipleObjects(None, false, time.as_millis() as u32, QS_ALLINPUT);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
        PROMISE.set(None);
    }
}

/// Windows asks here when a program reads the promised text.
unsafe extern "system" fn answer(window: HWND, message: u32, format: WPARAM, more: LPARAM) -> LRESULT {
    if message != WM_RENDERFORMAT {
        return unsafe { DefWindowProcW(window, message, format, more) };
    }
    PROMISE.with_borrow_mut(|promise| {
        if let Some(promise) = promise.as_mut().filter(|_| format.0 as u32 == CF_UNICODETEXT) {
            put(CF_UNICODETEXT, bytes_of(&promise.text));
            let reader = unsafe { GetOpenClipboardWindow() }.map_or(0, process);
            promise.taken.get_or_insert((Instant::now(), reader));
        }
    });
    LRESULT(0)
}

fn bytes_of(text: &[u16]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(text.as_ptr().cast(), size_of_val(text)) }
}

/// Adds data to the open clipboard, which then owns the memory.
fn put(format: u32, bytes: &[u8]) {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else { return };
        let to = GlobalLock(memory);
        if !to.is_null() {
            ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            let _ = SetClipboardData(format, Some(HANDLE(memory.0)));
        }
    }
}

/// Copies everything on the open clipboard that is plain memory. Windows makes the
/// rest, like bitmaps, from what is kept here.
fn read_all() -> Clipboard {
    let tied_to_its_program = [w!("DataObject"), w!("Ole Private Data")].map(|name| unsafe { RegisterClipboardFormatW(name) });
    let (start, mut old, mut size) = (Instant::now(), Clipboard::new(), 0);
    let mut format = 0;
    loop {
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 || start.elapsed() > KEEP_TIME {
            return old;
        }
        let has = |other| old.iter().any(|(f, _)| *f == other);
        let skip = match format {
            CF_TEXT | CF_OEMTEXT => has(CF_UNICODETEXT),
            CF_DIB => has(CF_DIBV5),
            CF_DIBV5 => has(CF_DIB),
            2 | 3 | 9 | 14 | 0x80..=0x8E | 0x200..=0x3FF => true, // not plain memory
            _ => tied_to_its_program.contains(&format),
        };
        if skip {
            continue;
        }
        unsafe {
            let Ok(data) = GetClipboardData(format) else { continue };
            let memory = HGLOBAL(data.0);
            let length = GlobalSize(memory);
            let from = GlobalLock(memory);
            if !from.is_null() {
                if size + length <= KEEP_SIZE {
                    old.push((format, std::slice::from_raw_parts(from.cast::<u8>(), length).to_vec()));
                    size += length;
                }
                let _ = GlobalUnlock(memory);
            }
        }
    }
}

/// Asks Windows and clipboard managers not to record what is on the clipboard now.
fn keep_out_of_history() {
    for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
        put(unsafe { RegisterClipboardFormatW(name) }, &0u32.to_ne_bytes());
    }
}
