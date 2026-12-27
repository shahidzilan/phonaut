//! Settings and past dictations, as two JSON files in the user's app folder.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, io};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::words::Word;

pub const KEPT: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub key: String,
    pub microphone: Option<String>,
    pub language: String,
    pub tidy: bool,
    pub space: bool,
    pub strip: bool,
    pub autostart: bool,
    pub keep_history: bool,
    pub theme: String,
    pub setup_done: bool,
    pub words: Vec<Word>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            key: if cfg!(target_os = "macos") { "OptRight" } else { "CtrlRight" }.into(),
            microphone: None,
            language: "auto".into(),
            tidy: true,
            space: true,
            strip: true,
            autostart: false,
            keep_history: true,
            theme: "system".into(),
            setup_done: false,
            words: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub at: u64, // milliseconds since 1970, also used as its id
    pub seconds: f32,
    pub text: String,
    pub trace: String,
}

pub struct Store {
    folder: PathBuf,
    settings: Mutex<Settings>,
    history: Mutex<Vec<Entry>>, // newest first
}

impl Store {
    pub fn open(folder: PathBuf) -> io::Result<Store> {
        let mut private = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700); // Windows and macOS keep such folders private themselves
        private.recursive(true).create(&folder)?;
        Ok(Store { settings: Mutex::new(read(&folder.join("settings.json"))), history: Mutex::new(read(&folder.join("history.json"))), folder })
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn save_settings(&self, new: Settings) -> io::Result<()> {
        write(&self.folder.join("settings.json"), &new)?;
        *self.settings.lock().unwrap() = new;
        Ok(())
    }

    pub fn history(&self) -> Vec<Entry> {
        self.history.lock().unwrap().clone()
    }

    pub fn change_history(&self, change: impl FnOnce(&mut Vec<Entry>)) -> io::Result<Vec<Entry>> {
        let mut history = self.history.lock().unwrap();
        change(&mut history);
        history.sort_by_key(|e| std::cmp::Reverse(e.at));
        history.truncate(KEPT);
        write(&self.folder.join("history.json"), &*history)?;
        Ok(history.clone())
    }
}

/// A missing file gives the defaults. A damaged one does too, but is kept aside.
fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = fs::read(path) else { return T::default() };
    serde_json::from_slice(&text).unwrap_or_else(|_| {
        let _ = fs::rename(path, path.with_extension("damaged.json"));
        T::default()
    })
}

/// Writes beside the old file first, so a crash or power cut never leaves half a file.
fn write<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let fresh = path.with_extension("new");
    let mut file = fs::File::create(&fresh)?;
    io::Write::write_all(&mut file, &serde_json::to_vec(value)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&fresh, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("phonaut-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn entry(at: u64) -> Entry {
        Entry { at, seconds: 1.0, text: format!("Number {at}."), trace: "0".into() }
    }

    #[test]
    fn everything_survives_a_restart() {
        let folder = folder("restart");
        let store = Store::open(folder.clone()).unwrap();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&folder).unwrap().permissions()) & 0o777, 0o700, "for no one else to read");
        assert_eq!(store.settings(), Settings::default());
        let new = Settings { key: "F8".into(), words: vec![Word { write: "Ana".into(), hears: vec![] }], ..Settings::default() };
        store.save_settings(new.clone()).unwrap();
        store.change_history(|h| h.insert(0, entry(5))).unwrap();
        let store = Store::open(folder.clone()).unwrap();
        assert_eq!((store.settings(), store.history()), (new, vec![entry(5)]));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_oldest_make_room_and_undo_goes_back_in_place() {
        let folder = folder("limit");
        let store = Store::open(folder.clone()).unwrap();
        (0..KEPT as u64 + 5).for_each(|at| drop(store.change_history(|h| h.insert(0, entry(at))).unwrap()));
        let history = store.history();
        assert_eq!((history.len(), history[0].at, history[KEPT - 1].at), (KEPT, 204, 5));
        store.change_history(|h| h.retain(|e| e.at != 100)).unwrap();
        assert_eq!(store.change_history(|h| h.push(entry(100))).unwrap(), history);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn older_and_damaged_files_still_open() {
        let folder = folder("damaged");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("settings.json"), r#"{"key":"F9","gone":1}"#).unwrap();
        fs::write(folder.join("history.json"), "[{\"at\":").unwrap();
        let store = Store::open(folder.clone()).unwrap();
        assert_eq!(store.settings(), Settings { key: "F9".into(), ..Settings::default() });
        assert!(store.history().is_empty());
        assert!(folder.join("history.damaged.json").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
