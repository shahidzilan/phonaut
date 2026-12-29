//! The window, the tray icon, and everything the pages can ask for.

use std::path::Path;
use std::process::Command;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

use handy_recorder::ErrorKind;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::path::BaseDirectory;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, include_image};
use tauri_plugin_autostart::ManagerExt;

use crate::conductor::Event;
use crate::engine;
use crate::keys::{self, Keys};
use crate::microphone;
use crate::store::{Entry, Settings, Store};
use crate::strip;

/// What the pages and the conductor both use.
pub struct Shared {
    pub store: Store,
    pub keys: Arc<Keys>,
    pub tell: Sender<Event>,
    phase: Mutex<&'static str>,
    problems: Mutex<Problems>,
    clipboard: Mutex<Option<arboard::Clipboard>>, // kept, because on Linux what it copied goes with it
}

#[derive(Clone, Default)]
pub struct Problems {
    pub engine: Option<Problem>,
    pub keys: Option<Problem>,
    pub microphone: Option<Problem>,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Problem {
    pub title: &'static str,
    text: String,
    action: Option<&'static str>,
    open: Option<&'static str>, // what the action opens
}

impl Problems {
    /// The one to solve first.
    fn first(&self) -> Option<&Problem> {
        self.engine.as_ref().or(self.keys.as_ref()).or(self.microphone.as_ref())
    }
}

impl Problem {
    pub fn microphone(kind: ErrorKind) -> Problem {
        let (settings, privacy) = if cfg!(target_os = "linux") { (None, None) } else { (Some("Open sound settings"), Some("Open privacy settings")) };
        match kind {
            ErrorKind::PermissionDenied => Problem { title: "Phonaut can’t use the microphone", text: "Your privacy settings don’t allow it yet. Turn it on there and try again.".into(), action: privacy, open: Some("microphone") },
            ErrorKind::DeviceUnavailable => Problem { title: "No microphone found", text: "Plug one in, or turn one on in your sound settings.".into(), action: settings, open: Some("sound") },
            ErrorKind::DeviceBusy => Problem { title: "Another program is using the microphone", text: "Close that program, or choose another microphone in Settings.".into(), action: None, open: None },
            _ => Problem { title: "The microphone stopped", text: "Check that it’s plugged in, or choose another one in Settings.".into(), action: settings, open: Some("sound") },
        }
    }

    pub fn keys(why: &str) -> Problem {
        let title = "Phonaut can’t see the keyboard yet";
        if cfg!(target_os = "macos") {
            Problem { title, text: "macOS asks you to allow this once. Turn on Phonaut under Accessibility, and the key starts working right away.".into(), action: Some("Open privacy settings"), open: Some("keys") }
        } else if cfg!(target_os = "linux") {
            Problem { title, text: "Your account needs access to the keyboard, which the .deb and .rpm packages set up. Sign out and in again if you just installed one.".into(), action: None, open: None }
        } else {
            Problem { title, text: why.into(), action: None, open: None }
        }
    }

    pub fn engine(why: &str) -> Problem {
        Problem { title: "The speech model didn’t start", text: why.into(), action: None, open: None }
    }
}

impl Shared {
    pub fn new(store: Store, keys: Arc<Keys>, tell: Sender<Event>) -> Shared {
        Shared { store, keys, tell, phase: Mutex::new("idle"), problems: Mutex::default(), clipboard: Mutex::default() }
    }

    /// Whether that is a new phase.
    pub fn set_phase(&self, phase: &'static str) -> bool {
        std::mem::replace(&mut *self.phase.lock().unwrap(), phase) != phase
    }

    pub fn set_problem(&self, app: &AppHandle, change: impl FnOnce(&mut Problems)) {
        let mut problems = self.problems.lock().unwrap();
        let before = problems.first().cloned();
        change(&mut problems);
        if problems.first() != before.as_ref() {
            let _ = app.emit("state", json!({ "problem": problems.first() }));
        }
    }

    fn copy(&self, text: &str) -> Result<(), arboard::Error> {
        let mut clipboard = self.clipboard.lock().unwrap();
        if clipboard.is_none() {
            *clipboard = Some(arboard::Clipboard::new()?);
        }
        let copy = clipboard.as_mut().unwrap().set();
        #[cfg(windows)]
        let copy = arboard::SetExtWindows::exclude_from_cloud(copy); // Windows can share the clipboard between devices
        copy.text(text)
    }
}

/* The window */

/// On Windows the web view would look for updates and download extras by itself. With
/// these it can't find any address, so it stays as offline as the rest. Only its library
/// for Microsoft accounts looks up addresses on its own, and without the four names with
/// OneAuth it isn't loaded.
pub const OFFLINE: &str = "--disable-features=msOneAuthWAM,msForceOneAuthWAM,msLazyLoadOneAuthInWebView,msLoadOneAuthInBackground,msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-background-networking --disable-component-update --no-proxy-server --host-resolver-rules=\"MAP * ~NOTFOUND\"";

/// Has Windows hold back whatever this program and its web view try to send, because the
/// web view updates itself and may learn new ways to call home. One byte a second is the
/// lowest limit there is, and too little for any connection.
#[cfg(windows)]
pub fn hold_back() {
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_NET_RATE_CONTROL_ENABLE, JOB_OBJECT_NET_RATE_CONTROL_MAX_BANDWIDTH, JOBOBJECT_NET_RATE_CONTROL_INFORMATION, JobObjectNetRateControlInformation, SetInformationJobObject,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let limit = JOBOBJECT_NET_RATE_CONTROL_INFORMATION { MaxBandwidth: 1, ControlFlags: JOB_OBJECT_NET_RATE_CONTROL_ENABLE | JOB_OBJECT_NET_RATE_CONTROL_MAX_BANDWIDTH, DscpTag: 0 };
    unsafe {
        // The job lasts as long as its handle, which is never closed.
        if let Ok(job) = CreateJobObjectW(None, windows::core::PCWSTR::null()) {
            let _ = SetInformationJobObject(job, JobObjectNetRateControlInformation, (&raw const limit).cast(), size_of_val(&limit) as u32);
            let _ = AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}

pub fn open_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize().and_then(|()| window.show()).and_then(|()| window.set_focus());
        return;
    }
    let app = app.clone();
    // On Windows, a window cannot be made while an event is being handled.
    thread::spawn(move || {
        let builder = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("index.html".into()))
            .title("Phonaut")
            .additional_browser_args(OFFLINE)
            .inner_size(920.0, 660.0)
            .min_inner_size(720.0, 520.0)
            .center()
            .background_color(Color(15, 15, 14, 255))
            .visible(false); // until the page is drawn, see `ready`
        #[cfg(windows)]
        let builder = builder.decorations(false).shadow(true);
        #[cfg(target_os = "macos")]
        let builder = {
            let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
            builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true)
        };
        let Ok(window) = builder.build() else { return };
        window.on_window_event(move |event| {
            if let WindowEvent::Destroyed = event {
                let shared = app.state::<Arc<Shared>>();
                shared.keys.capture(false);
                let _ = shared.tell.send(Event::Check(false));
                #[cfg(target_os = "macos")]
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
        });
    });
}

/* The tray icon */

// The menu bar colors the resting one itself, so on macOS that is only a shape.
#[cfg(not(target_os = "macos"))]
const ICONS: [Image<'_>; 2] = [include_image!("icons/tray.png"), include_image!("icons/tray-live.png")];
#[cfg(target_os = "macos")]
const ICONS: [Image<'_>; 2] = [include_image!("icons/tray-mac.png"), include_image!("icons/tray-mac-live.png")];

pub fn make_tray(app: &AppHandle) -> tauri::Result<()> {
    let item = |id, text| MenuItemBuilder::with_id(id, text).build(app);
    let menu = MenuBuilder::new(app).items(&[&item("open", "Open Phonaut")?, &item("copy", "Copy last dictation")?]).separator().item(&item("quit", "Quit Phonaut")?).build()?;
    TrayIconBuilder::with_id("tray")
        .icon(ICONS[0].clone())
        .icon_as_template(true)
        .tooltip("Phonaut")
        .menu(&menu)
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open_window(app),
            "copy" => {
                let shared = app.state::<Arc<Shared>>();
                if let Some(entry) = shared.store.history().first() {
                    let _ = shared.copy(&entry.text);
                }
            }
            _ => app.exit(0),
        })
        .on_tray_icon_event(|tray, event| {
            if let (TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }, false) = (event, cfg!(target_os = "macos")) {
                open_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// Amber while the microphone is on.
pub fn show_live(app: &AppHandle, live: bool) {
    if let Some(tray) = app.tray_by_id("tray") {
        let _ = tray.set_icon_with_as_template(Some(ICONS[usize::from(live)].clone()), !live);
    }
}

/* What the pages ask for */

type App<'a> = State<'a, Arc<Shared>>;

#[tauri::command(async)]
pub fn load(app: AppHandle, shared: App) -> Value {
    let settings = shared.store.settings();
    let mut state = devices(&settings);
    let nothing = state["devices"].as_array().is_none_or(Vec::is_empty);
    let missing = Problem::microphone(ErrorKind::DeviceUnavailable);
    shared.set_problem(&app, |p| {
        if nothing {
            p.microphone = Some(missing);
        } else if p.microphone.as_ref() == Some(&missing) {
            p.microphone = None;
        }
    });
    let more = json!({
        "platform": std::env::consts::OS,
        "keyCaps": keys::caps(&settings.key),
        "settings": settings,
        "history": shared.store.history(),
        "phase": *shared.phase.lock().unwrap(),
        "problem": shared.problems.lock().unwrap().first(),
        "languages": engine::LANGUAGES,
        "canFloat": strip::can_float(),
        "version": app.package_info().version.to_string(),
        "model": engine::MODEL_NAME,
    });
    state.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    state
}

fn devices(settings: &Settings) -> Value {
    let (devices, name) = microphone::available(settings.microphone.as_deref());
    let devices: Vec<Value> = devices.into_iter().map(|d| json!({ "id": d.id, "name": d.name })).collect();
    json!({ "devices": devices, "microphone": name })
}

#[tauri::command(async)]
pub fn save(app: AppHandle, shared: App, settings: Settings) -> Result<Value, String> {
    let before = shared.store.settings();
    if settings.autostart != before.autostart {
        start_with_computer(&app, settings.autostart).map_err(|e| format!("That can’t be changed here: {e}"))?;
    }
    shared.store.save_settings(settings.clone()).map_err(cannot_save)?;
    let mut state = devices(&settings);
    if settings.microphone != before.microphone && *shared.phase.lock().unwrap() == "check" {
        let _ = shared.tell.send(Event::Check(true));
    }
    state["settings"] = json!(settings);
    Ok(state)
}

fn cannot_save(e: std::io::Error) -> String {
    format!("That couldn’t be saved: {e}")
}

fn start_with_computer(app: &AppHandle, on: bool) -> Result<(), String> {
    let start = app.autolaunch();
    if !on {
        return if start.is_enabled().unwrap_or(false) { start.disable().map_err(|e| e.to_string()) } else { Ok(()) };
    }
    start.enable().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    write_run_line(app)?; // the plugin leaves out the quotes, which folders with a space in their name need
    Ok(())
}

#[cfg(windows)]
fn write_run_line(app: &AppHandle) -> Result<(), String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    use windows::core::{HSTRING, w};
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let line: Vec<u16> = format!("\"{}\" --hidden\0", program.display()).encode_utf16().collect();
    let name = HSTRING::from(app.package_info().name.as_str());
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), &name, REG_SZ.0, Some(line.as_ptr().cast()), size_of_val(&line[..]) as u32) }.ok().map_err(|e| e.message())
}

/// It starts with the computer from the first run on, until that is turned off in the setup
/// or in Settings. Later runs only renew what an update or a move took away.
pub fn keep_starting(app: &AppHandle, shared: &Shared, first_run: bool) {
    if tauri::is_dev() {
        return;
    }
    let mut settings = shared.store.settings();
    if first_run {
        settings.autostart = start_with_computer(app, true).is_ok();
        let _ = shared.store.save_settings(settings);
    } else if settings.autostart {
        // Not through the plugin, which would undo it being turned off in the Task Manager.
        #[cfg(windows)]
        let _ = write_run_line(app);
        // The first run may have been from the disk image.
        #[cfg(target_os = "macos")]
        let _ = app.autolaunch().enable();
    }
}

/// Has macOS ask for the right to see the keyboard, which also puts Phonaut on the list there.
#[cfg(target_os = "macos")]
pub fn ask_for_keys() {
    use objc2_foundation::{NSDictionary, NSNumber, NSString};
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrustedWithOptions(options: *const std::ffi::c_void) -> bool;
    }
    let options = NSDictionary::from_slices(&[&*NSString::from_str("AXTrustedCheckOptionPrompt")], &[&*NSNumber::numberWithBool(true)]);
    unsafe { AXIsProcessTrustedWithOptions((&raw const *options).cast()) };
}

/// The keyboard thread reports the key that was pressed for this.
pub fn key_chosen(app: &AppHandle, shared: &Shared, key: Option<String>) {
    if let Some(key) = key {
        let settings = Settings { key: key.clone(), ..shared.store.settings() };
        if shared.store.save_settings(settings).is_ok() {
            shared.keys.choose(&key);
        }
    }
    let settings = shared.store.settings();
    let _ = app.emit("key", json!({ "keyCaps": keys::caps(&settings.key), "settings": settings }));
}

#[tauri::command]
pub fn capture_key(shared: App, on: bool) {
    shared.keys.capture(on);
}

#[tauri::command]
pub fn check_microphone(shared: App, on: bool) {
    let _ = shared.tell.send(Event::Check(on));
}

#[tauri::command]
pub fn finish(shared: App) {
    let _ = shared.tell.send(Event::Finish);
}

#[tauri::command]
pub fn discard(shared: App) {
    let _ = shared.tell.send(Event::Discard);
}

#[tauri::command(async)]
pub fn copy(shared: App, text: String) -> Result<(), String> {
    shared.copy(&text).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn remove(shared: App, at: u64) -> Result<Vec<Entry>, String> {
    shared.store.change_history(|h| h.retain(|e| e.at != at)).map_err(cannot_save)
}

#[tauri::command(async)]
pub fn restore(shared: App, entry: Entry) -> Result<Vec<Entry>, String> {
    shared.store.change_history(|h| if h.iter().all(|e| e.at != entry.at) { h.push(entry) }).map_err(cannot_save)
}

#[tauri::command(async)]
pub fn clear(shared: App) -> Result<Vec<Entry>, String> {
    shared.store.clear_history().map_err(cannot_save)
}

#[tauri::command(async)]
pub fn open_help(app: AppHandle, what: &str) -> Result<(), String> {
    let place = match (what, cfg!(windows)) {
        ("updates", _) => "https://github.com/shahidzilan/phonaut/releases/latest", // in the browser, since Phonaut itself can't go online
        ("sound", true) => "ms-settings:sound",
        ("sound", false) => "x-apple.systempreferences:com.apple.preference.sound?input",
        ("microphone", true) => "ms-settings:privacy-microphone",
        ("microphone", false) => "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        ("keys", false) => "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        _ => return app.path().resolve("licenses.txt", BaseDirectory::Resource).map_err(|e| e.to_string()).and_then(|file| open(&file)),
    };
    open(Path::new(place))
}

/// Opens a file, a settings page or a website the way a double-click would. On Windows that
/// has to go through Explorer, or `hold_back` would hold back the browser too.
fn open(what: &Path) -> Result<(), String> {
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(opener).arg(what).spawn().map(drop).map_err(|e| e.to_string())
}

/// The page has been drawn, so its window can appear.
#[tauri::command]
pub fn ready(window: WebviewWindow) {
    let _ = window.show().and_then(|()| window.set_focus());
}

#[cfg(all(test, windows))]
mod tests {
    use windows::Win32::System::JobObjects::{JOBOBJECT_NET_RATE_CONTROL_INFORMATION, JobObjectNetRateControlInformation, QueryInformationJobObject};

    #[test]
    fn nothing_gets_out() {
        super::hold_back();
        let mut limit = JOBOBJECT_NET_RATE_CONTROL_INFORMATION::default();
        let asked = unsafe { QueryInformationJobObject(None, JobObjectNetRateControlInformation, (&raw mut limit).cast(), size_of_val(&limit) as u32, None) };
        assert!(asked.is_ok() && limit.MaxBandwidth == 1, "{asked:?}, {} bytes a second", limit.MaxBandwidth);
    }
}
