//! The speech model, on a thread of its own.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use transcribe_cpp::{CancelToken, Error, Model, RunOptions, Session, SessionOptions, TranscriptStyle};

use crate::conductor::Event;
use crate::voice::RATE;

pub const MODEL_FILE: &str = "cohere-transcribe-2.0-nano-Q4_K_M.gguf";
pub const MODEL_NAME: &str = "Cohere Transcribe 2 Nano";
pub const LANGUAGES: [&str; 14] = ["en", "fr", "de", "it", "es", "pt", "el", "nl", "pl", "zh", "ja", "ko", "vi", "ar"];

const REST: Duration = Duration::from_secs(300); // gives its memory back when unused this long

pub enum Job {
    /// Someone started talking, so be ready by the time they finish.
    Wake,
    /// The text so far, to show it. After a pause it may also be the whole text, which is
    /// then ready when they let go.
    Guess { take: u64, turn: u64, sound: Vec<f32>, language: String, tidy: bool, wanted: CancelToken },
    Hear { take: u64, sound: Vec<f32>, language: String, tidy: bool },
}

/// Dropping it tells the engine that a guess is no longer wanted.
pub struct Guess(pub CancelToken);

impl Drop for Guess {
    fn drop(&mut self) {
        self.0.cancel();
    }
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
    let mut guessed = None;
    loop {
        let job = match inbox.recv_timeout(if session.is_some() { REST } else { Duration::MAX }) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                (session, guessed) = (None, None);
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
        let Some(session) = session.as_mut() else { continue };
        match job {
            Job::Wake => {}
            Job::Guess { wanted, .. } if wanted.is_cancelled() => {}
            Job::Guess { take, turn, sound, language, tidy, wanted } => {
                session.set_cancel_token(&wanted);
                let text = hear(session, &sound, &language, tidy).ok();
                let _ = tell.send(Event::Guessed(take, turn, text.clone()));
                guessed = text.map(|text| ((sound, language, tidy), text));
                session.clear_cancel_token();
            }
            Job::Hear { take, sound, language, tidy } => {
                let asked = (sound, language, tidy);
                let text = match guessed.take() {
                    Some((guess, text)) if guess == asked => Ok(text),
                    _ => hear(session, &asked.0, &asked.1, tidy),
                };
                let _ = tell.send(Event::Text(take, text));
            }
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

    /// Lets go a second after the last word, as people do, and prints how long the text takes.
    #[test]
    #[ignore = "needs the model"]
    fn a_guess_is_the_same_text_sooner() {
        let (tell, told) = channel();
        let jobs = start(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/models")).join(MODEL_FILE), tell);
        let sound = read(Path::new(&std::env::var("PHONAUT_SOUND").expect("PHONAUT_SOUND is a recording")));
        let ask = |take, sound: &[f32]| {
            let asked = std::time::Instant::now();
            jobs.send(Job::Hear { take, sound: sound.to_vec(), language: "en".into(), tidy: true }).unwrap();
            let text = told.iter().find_map(|e| if let Event::Text(_, text) = e { Some(text) } else { None });
            (text.unwrap().unwrap(), asked.elapsed())
        };
        let guess = |sound: &[f32]| {
            let wanted = CancelToken::new();
            jobs.send(Job::Guess { take: 0, turn: 0, sound: sound.to_vec(), language: "en".into(), tidy: true, wanted: wanted.clone() }).unwrap();
            Guess(wanted)
        };
        ask(0, &sound); // loads the model
        let (text, plain) = ask(1, &sound);
        let _wanted = guess(&sound);
        thread::sleep(Duration::from_millis(700));
        let (same, sooner) = ask(2, &sound);
        println!("{} ms without, {} ms with a guess", plain.as_millis(), sooner.as_millis());
        assert_eq!(text, same);
        assert!(sooner < plain / 2);
        // More was said after the pause, so the guess must not be used.
        drop(guess(&sound[..sound.len() / 2]));
        assert_eq!(ask(3, &sound).0, text);
    }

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
