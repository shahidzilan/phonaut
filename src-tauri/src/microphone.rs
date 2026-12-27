//! Listens to a microphone and passes its sound on, 30 ms at a time.

use std::sync::mpsc::Sender;

use handy_recorder::{AudioChunk, ErrorKind, InputDevice, Recorder, RecorderConfig, Sink, list_input_devices};

use crate::conductor::Event;

pub struct Tap {
    take: u64,
    to: Sender<Event>,
}

impl Sink for Tap {
    fn process_chunk(&mut self, chunk: AudioChunk<'_>) {
        let _ = self.to.send(Event::Sound(self.take, chunk.samples[..chunk.valid_frames].to_vec()));
    }
}

/// An open microphone. Dropping it closes it, and whatever it still had is lost.
pub enum Microphone {
    Real(Recorder<Tap>),
    #[cfg(debug_assertions)]
    Played(played::Player),
}

impl Microphone {
    /// Falls back to the system's default when the chosen one is not plugged in.
    pub fn open(chosen: Option<String>, take: u64, to: Sender<Event>) -> Result<Microphone, ErrorKind> {
        #[cfg(debug_assertions)]
        if let Some(file) = std::env::var_os("PHONAUT_SOUND") {
            return Ok(Microphone::Played(played::Player::start(file, Tap { take, to })));
        }
        let listen = |device: Option<String>| {
            let (to, lost) = (to.clone(), to.clone());
            let recorder = Recorder::open_with_failure_handler(RecorderConfig { device, ..RecorderConfig::speech() }, move |e| {
                let _ = lost.send(Event::MicrophoneLost(take, e.kind()));
            })
            .map_err(|e| e.kind())?;
            recorder.start(Tap { take, to }).map_err(|e| e.error.kind())?;
            Ok(Microphone::Real(recorder))
        };
        match listen(chosen.clone()) {
            Err(ErrorKind::DeviceUnavailable) if chosen.is_some() => listen(None),
            other => other,
        }
    }

    /// Returns once all of its sound has been passed on.
    pub fn stop(self) {
        match self {
            Microphone::Real(recorder) => drop(recorder.stop()),
            #[cfg(debug_assertions)]
            Microphone::Played(player) => drop(player),
        }
    }
}

/// For testing without talking: plays a sound file (16 kHz, mono, 16 bit) as if it
/// came from the microphone, and silence after it. Not part of release builds.
#[cfg(debug_assertions)]
pub mod played {
    use super::*;
    use crate::voice::CHUNK;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::time::Duration;

    pub fn read(file: &std::path::Path) -> Vec<f32> {
        let wav = std::fs::read(file).unwrap_or_default();
        wav.get(44..).unwrap_or_default().chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
    }

    pub struct Player(Arc<AtomicBool>, Option<std::thread::JoinHandle<()>>);

    impl Player {
        pub fn start(file: std::ffi::OsString, tap: Tap) -> Player {
            let done = Arc::new(AtomicBool::new(false));
            let stop = done.clone();
            let sound = read(file.as_ref());
            let play = move || {
                let mut chunks = sound.chunks_exact(CHUNK);
                while !stop.load(SeqCst) {
                    let chunk = chunks.next().map_or_else(|| vec![0.0; CHUNK], <[f32]>::to_vec);
                    let _ = tap.to.send(Event::Sound(tap.take, chunk));
                    std::thread::sleep(Duration::from_millis(30));
                }
            };
            Player(done, Some(std::thread::spawn(play)))
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            self.0.store(true, SeqCst);
            let _ = self.1.take().map(std::thread::JoinHandle::join);
        }
    }
}

/// The microphones here, and the name of the one that will be used.
pub fn available(chosen: Option<&str>) -> (Vec<InputDevice>, Option<String>) {
    let devices: Vec<InputDevice> = list_input_devices().unwrap_or_default().into_iter().filter(|d| !d.is_monitor).collect();
    let used = devices.iter().find(|d| Some(d.id.as_str()) == chosen).or_else(|| devices.iter().find(|d| d.is_default)).or(devices.first());
    let name = used.map(|d| d.name.clone());
    (devices, name)
}
