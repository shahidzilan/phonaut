//! The small strip at the top of the screen that draws the line while you talk.
//!
//! It must never take the focus, or the text would be typed into it instead.

use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const SIZE: (f64, f64) = (440.0, 88.0); // with room for the shadow
const FADE: Duration = Duration::from_millis(260);
const NOTE: Duration = Duration::from_millis(3600);

pub struct Strip {
    app: AppHandle,
    window: WebviewWindow,
    place: Option<Place>, // where it is now, or none while hidden
    busy: bool,           // with a dictation, and then it stays
    hide_at: Option<Instant>,
}

type Place = (PhysicalPosition<i32>, PhysicalSize<u32>);

impl Strip {
    /// None where a program may not place a window above the others.
    pub fn new(app: &AppHandle) -> Option<Strip> {
        if !can_float() {
            return None;
        }
        let window = WebviewWindowBuilder::new(app, "strip", WebviewUrl::App("strip.html".into()))
            .title("Phonaut")
            .additional_browser_args(crate::ui::OFFLINE)
            .inner_size(SIZE.0, SIZE.1)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .focusable(false)
            .focused(false)
            .accept_first_mouse(true)
            .visible(false)
            .build()
            .ok()?;
        #[cfg(target_os = "linux")]
        if let Ok(window) = window.gtk_window() {
            use gtk::prelude::GtkWindowExt;
            window.set_accept_focus(false);
            window.set_type_hint(gtk::gdk::WindowTypeHint::Notification); // desktops never give those the focus
        }
        Some(Strip { app: app.clone(), window, place: None, busy: false, hide_at: None })
    }

    pub fn follow(&mut self, phase: &str, wanted: bool) {
        match phase {
            "listening" | "handsfree" if wanted => {
                if phase == "listening" {
                    self.hide_at = None; // a new dictation takes the place of a note
                }
                self.busy = true;
                // That is when it has buttons. On macOS a click would take the focus, so none there.
                self.show(phase == "handsfree" && !cfg!(target_os = "macos"));
            }
            "idle" | "check" if self.busy => {
                self.busy = false;
                self.hide_at = self.hide_at.max(Some(Instant::now() + FADE)); // a note is read to its end
            }
            _ => {}
        }
    }

    pub fn note(&mut self, text: &str) {
        if !self.busy {
            self.show(false);
        }
        let _ = self.app.emit("note", text);
        self.hide_at = Some(Instant::now() + NOTE);
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.hide_at.filter(|_| !self.busy)
    }

    pub fn catch_up(&mut self, now: Instant) {
        if self.deadline().is_some_and(|at| now >= at) {
            self.hide_at = None;
            self.place = None;
            system::hide(&self.window);
        }
    }

    /// At the top of the screen the pointer is on, because chats have their text field at the
    /// bottom. It stays there until hidden.
    fn show(&mut self, clickable: bool) {
        let place = self.place.or_else(|| {
            let monitor = self.app.cursor_position().and_then(|p| self.app.monitor_from_point(p.x, p.y)).ok().flatten();
            let monitor = monitor.or_else(|| self.app.primary_monitor().ok().flatten())?;
            let (area, scale) = (monitor.work_area(), monitor.scale_factor() * system::text_scale());
            let size = PhysicalSize::new((SIZE.0 * scale) as u32, (SIZE.1 * scale) as u32);
            let left = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
            Some((PhysicalPosition::new(left, area.position.y), size))
        });
        if let Some(place) = place {
            system::show(&self.window, place, clickable);
            self.place = Some(place);
        }
    }
}

/// Wayland places windows itself, so the strip could cover anything or take the focus.
pub fn can_float() -> bool {
    !(cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some())
}

#[cfg(windows)]
mod system {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, HWND_TOPMOST, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };
    use windows::core::w;

    use super::{Place, WebviewWindow};

    /// Tauri would put it below other windows that are always on top, and into Alt+Tab.
    pub fn show(window: &WebviewWindow, (at, size): Place, clickable: bool) {
        let Ok(window) = window.hwnd() else { return };
        let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | if clickable { Default::default() } else { WS_EX_TRANSPARENT | WS_EX_LAYERED };
        unsafe {
            SetWindowLongPtrW(window, GWL_EXSTYLE, style.0 as isize);
            // Arriving on a screen with another scale resizes the window, so the size goes second.
            let _ = SetWindowPos(window, None, at.x, at.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), at.x, at.y, size.width as i32, size.height as i32, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    pub fn hide(window: &WebviewWindow) {
        if let Ok(window) = window.hwnd() {
            let _ = unsafe { ShowWindow(window, SW_HIDE) };
        }
    }

    /// Windows can enlarge all text, and web pages grow with it.
    pub fn text_scale() -> f64 {
        let (mut percent, mut size) = (100u32, size_of::<u32>() as u32);
        let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Accessibility"), w!("TextScaleFactor"), RRF_RT_REG_DWORD, None, Some((&raw mut percent).cast()), Some(&mut size)) };
        if found.is_ok() { f64::from(percent.clamp(100, 225)) / 100.0 } else { 1.0 }
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Place, WebviewWindow};

    pub fn show(window: &WebviewWindow, (at, size): Place, clickable: bool) {
        let _ = window.set_ignore_cursor_events(!clickable);
        let _ = window.set_position(at);
        let _ = window.set_size(size);
        let _ = window.show();
    }

    pub fn hide(window: &WebviewWindow) {
        let _ = window.hide();
    }

    pub fn text_scale() -> f64 {
        1.0
    }
}
