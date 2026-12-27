//! The speech model, on a thread of its own.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use transcribe_cpp::{Error, Model, RunOptions, Session, SessionOptions, TranscriptStyle};

use crate::conductor::Event;
use crate::voice::RATE;

pub const MODEL_FILE: &str = "cohere-transcribe-2.0-nano-Q4_K_M.gguf";
pub const MODEL_NAME: &str = "Cohere Transcribe 2 Nano";
pub const LANGUAGES: [&str; 14] = ["en", "fr", "de", "it", "es", "pt", "el", "nl", "pl", "zh", "ja", "ko", "vi", "ar"];

const REST: Duration = Duration::from_secs(300); // gives its memory back when unused this long

pub enum Job {
    /// Someone started talking, so be ready by the time they finish.
    Wake,
    Hear { take: u64, sound: Vec<f32>, language: String, tidy: bool },
}

pub fn start(model: PathBuf, tell: Sender<Event>) -> Sender<Job> {
    let (jobs, inbox) = channel();
    thread::Builder::new().name("engine".into()).spawn(move || run(&model, &inbox, &tell)).expect("a thread for the speech model");
    jobs
}

fn run(model: &Path, inbox: &Receiver<Job>, tell: &Sender<Event>) {
    if let Err(problem) = check(model) {
        let _ = tell.send(Event::EngineFailed(problem));
    }
    let mut session: Option<Session> = None;
    loop {
        let job = match inbox.recv_timeout(if session.is_some() { REST } else { Duration::MAX }) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                session = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if session.is_none() {
            match load(model) {
                Ok(loaded) => session = Some(loaded),
                Err(problem) => {
                    let _ = tell.send(Event::EngineFailed(problem.clone()));
                    if let Job::Hear { take, .. } = job {
                        let _ = tell.send(Event::Text(take, Err(problem)));
                    }
                    continue;
                }
            }
        }
        if let (Job::Hear { take, sound, language, tidy }, Some(session)) = (job, session.as_mut()) {
            let _ = tell.send(Event::Text(take, hear(session, &sound, &language, tidy)));
        }
    }
}

fn check(model: &Path) -> Result<(), String> {
    // The engine is built for these and would crash without them.
    #[cfg(target_arch = "x86_64")]
    if !(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c") && is_x86_feature_detected!("bmi2")) {
        return Err("This computer’s processor can’t run it. It needs one with AVX2, which most made since 2013 have.".into());
    }
    if model.exists() { Ok(()) } else { Err("Its file is missing. Installing Phonaut again brings it back.".into()) }
}

pub fn load(model: &Path) -> Result<Session, String> {
    check(model)?;
    let cores = thread::available_parallelism().map_or(4, |n| n.get());
    let options = SessionOptions { n_threads: (cores / 2).clamp(2, 8) as i32, ..Default::default() };
    let mut session = Model::load(model).and_then(|m| m.session_with(&options)).map_err(|e| e.to_string())?;
    // The first run is the slowest, so spend it on silence.
    let _ = hear(&mut session, &vec![0.0; RATE], "en", true);
    Ok(session)
}

pub fn hear(session: &mut Session, sound: &[f32], language: &str, tidy: bool) -> Result<String, String> {
    let options = RunOptions {
        language: (language != "auto").then(|| language.to_string()),
        transcript_style: if tidy { TranscriptStyle::Clean } else { TranscriptStyle::Verbatim },
        ..Default::default()
    };
    match session.run(sound, &options) {
        Ok(heard) => Ok(heard.text),
        Err(Error::OutputTruncated { partial: Some(heard), .. } | Error::OutputRepetition { partial: Some(heard), .. }) => Ok(heard.text),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::microphone::played::read;
    use crate::voice::{CHUNK, Take};
    use crate::words::polish;

    /// Writes down every recording in a folder exactly as the app would, to compare
    /// models or settings:
    /// PHONAUT_SAMPLES=folder cargo test samples -- --ignored --nocapture
    #[test]
    #[ignore = "needs the model and a folder of recordings"]
    fn samples() {
        let folder = std::env::var("PHONAUT_SAMPLES").expect("PHONAUT_SAMPLES says where they are");
        let language = std::env::var("PHONAUT_LANGUAGE").unwrap_or("en".into());
        let mut session = load(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/models")).join(MODEL_FILE).as_ref()).unwrap();
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "wav")).collect();
        files.sort();
        for file in files {
            let (mut take, mut texts) = (Take::default(), Vec::new());
            let mut write = |part: Option<Vec<f32>>| texts.extend(part.map(|p| hear(&mut session, &p, &language, true).unwrap()));
            for chunk in read(&file).chunks(CHUNK) {
                take.hear(chunk);
                write(take.full_part());
            }
            write(take.last_part());
            println!("{}\t{}", file.file_stem().unwrap().display(), polish(&texts.join(" "), &[]).replace('\n', " / "));
        }
    }
}
