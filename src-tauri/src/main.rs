#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod conductor;
mod engine;
mod keys;
mod microphone;
mod store;
mod strip;
mod taps;
mod typist;
mod ui;
mod voice;
mod words;

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::thread;

use tauri::path::BaseDirectory;
use tauri::{Manager, RunEvent};

use conductor::{Conductor, Event};
use ui::Shared;

fn main() {
    transcribe_cpp::disable_logging();
    #[cfg(windows)]
    ui::hold_back(); // before the web view starts, so that it's held back too
    let app = tauri::Builder::default()
        // Starting it again shows the window, or with --toggle starts and ends a dictation.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if args.iter().any(|a| a == "--toggle") {
                let _ = app.state::<Arc<Shared>>().tell.send(Event::Toggle);
            } else if !args.iter().any(|a| a == "--hidden") {
                ui::open_window(app);
            }
        }))
        .plugin(tauri_plugin_autostart::Builder::new().arg("--hidden").build())
        // Otherwise the window takes the keyboard for itself and the key does nothing in it.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .invoke_handler(tauri::generate_handler![ui::load, ui::save, ui::capture_key, ui::check_microphone, ui::finish, ui::discard, ui::copy, ui::remove, ui::restore, ui::clear, ui::open_help, ui::ready])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let app = app.handle();
            let (tell, inbox) = channel();
            let folder = app.path().app_data_dir()?;
            let first_run = !folder.join("settings.json").exists();
            let store = store::Store::open(folder)?;
            let keys = keys::Keys::start(&store.settings().key, tell.clone());
            let models = if cfg!(debug_assertions) { concat!(env!("CARGO_MANIFEST_DIR"), "/models").into() } else { app.path().resolve("models", BaseDirectory::Resource)? };
            let engine = engine::start(models.join(engine::MODEL_FILE), tell.clone());
            let typist = typist::start(keys.clone(), tell.clone());
            let shared = Arc::new(Shared::new(store, keys, tell));
            app.manage(shared.clone());
            ui::keep_starting(app, &shared, first_run);
            ui::make_tray(app)?;
            let conductor = Conductor::new(app.clone(), shared, engine, typist, strip::Strip::new(app));
            thread::Builder::new().name("conductor".into()).spawn(move || conductor.run(inbox))?;
            if !std::env::args().any(|a| a == "--hidden") {
                ui::open_window(app);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Phonaut could not start");
    app.run(|_app, event| match event {
        // Closing the window leaves it running in the tray.
        RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => ui::open_window(_app),
        _ => {}
    });
}
