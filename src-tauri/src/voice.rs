//! What can be told from loudness alone: how high to draw the line, whether anyone
//! spoke, and where a long dictation can be cut in two.

pub const RATE: usize = 16_000;
pub const CHUNK: usize = 480; // 30 ms
const PER_SECOND: usize = RATE / CHUNK;

/// Follows the room's noise and the speaker's volume, so that a quiet laptop
/// microphone and a loud headset draw the same line.
#[derive(Default)]
pub struct Meter {
    range: Option<(f32, f32)>, // the room's noise and the loudest voice, in dB
}

impl Meter {
    /// The chunk's level from 0 to 99, and whether it sounds like a voice.
    pub fn hear(&mut self, chunk: &[f32]) -> (u8, bool) {
        if chunk.iter().all(|s| *s == 0.0) {
            return (0, false); // some microphones start with nothing at all, which says nothing about the room
        }
        let power = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len().max(1) as f32;
        let db = (10.0 * (power + 1e-9).log10()).clamp(-80.0, 0.0);
        // The first moment is usually the room, but someone may already be talking.
        let (floor, peak) = self.range.unwrap_or((db.clamp(-60.0, -40.0), db));
        let floor = if db < floor { db } else { (floor + 0.03).min(-30.0) };
        let peak = if db > peak { db } else { peak - 0.02 };
        self.range = Some((floor, peak));
        let above = db - floor;
        let level = ((above - 5.0) / (peak - floor - 5.0).max(20.0)).clamp(0.0, 1.0);
        ((level.powf(1.3) * 99.0).round() as u8, above > 9.0 && db > -60.0)
    }
}

/// One dictation's sound as it comes in.
#[derive(Default)]
pub struct Take {
    meter: Meter,
    sound: Vec<f32>,
    voiced: Vec<bool>, // one for each chunk in `sound`
    pub levels: Vec<u8>,
}

/// Longest stretch the model gets at once. It reads up to 35 s in one go.
const LONGEST: usize = 34 * PER_SECOND;
const SHORTEST: usize = 18 * PER_SECOND;
pub const MARGIN: usize = 10; // chunks of quiet kept around speech
const WORD: usize = 4; // a click or a breath can sound like a voice for fewer chunks than this

impl Take {
    pub fn hear(&mut self, chunk: &[f32]) -> u8 {
        let (level, voiced) = self.meter.hear(chunk);
        self.sound.extend_from_slice(chunk);
        self.voiced.push(voiced);
        self.levels.push(level);
        level
    }

    /// Once enough has come in, everything up to the longest pause, so that long
    /// dictations are written down while the person is still talking.
    pub fn full_part(&mut self) -> Option<Vec<f32>> {
        (self.voiced.len() >= LONGEST).then(|| self.cut(longest_pause(&self.voiced, SHORTEST))).flatten()
    }

    /// Whatever is left when the dictation ends.
    pub fn last_part(&mut self) -> Option<Vec<f32>> {
        self.cut(self.voiced.len())
    }

    /// How many chunks it has been quiet for.
    pub fn quiet(&self) -> usize {
        self.voiced.len() - end(&self.voiced)
    }

    /// At a pause, what `last_part` will return if nothing more is said.
    pub fn at_pause(&self) -> Option<Vec<f32>> {
        (self.quiet() == MARGIN).then(|| spoken(&self.sound, &self.voiced)).flatten()
    }

    pub fn len(&self) -> usize {
        self.voiced.len()
    }

    /// How many chunks since `from` sound like a voice.
    pub fn said(&self, from: usize) -> usize {
        self.voiced[from..].iter().filter(|v| **v).count()
    }

    /// What was said since `from`, perhaps up to the middle of a word.
    pub fn since(&self, from: usize) -> Option<Vec<f32>> {
        spoken(&self.sound[(from * CHUNK).min(self.sound.len())..], &self.voiced[from..])
    }

    /// Takes the first chunks off, without the quiet at either end. None if nobody spoke.
    fn cut(&mut self, chunks: usize) -> Option<Vec<f32>> {
        let sound: Vec<f32> = self.sound.drain(..(chunks * CHUNK).min(self.sound.len())).collect();
        let voiced: Vec<bool> = self.voiced.drain(..chunks).collect();
        spoken(&sound, &voiced)
    }

    /// The levels kept with a dictation: the loudest of every three, as one letter each.
    pub fn trace(&self) -> String {
        self.levels.chunks(3).map(|c| char::from(b'0' + (*c.iter().max().unwrap() as u32 * 63 / 99) as u8)).collect()
    }
}

/// The sound without the quiet at either end. None if nobody spoke.
fn spoken(sound: &[f32], voiced: &[bool]) -> Option<Vec<f32>> {
    if voiced.iter().filter(|v| **v).count() < WORD {
        return None;
    }
    let first = voiced.iter().position(|v| *v)?.saturating_sub(MARGIN);
    let last = end(voiced) + MARGIN;
    let mut part = sound[(first * CHUNK).min(sound.len())..(last * CHUNK).min(sound.len())].to_vec();
    part.resize(part.len().max(RATE), 0.0); // the model wants at least a second
    Some(part)
}

/// Where the last word ends. A click or a breath after a pause isn't one.
fn end(voiced: &[bool]) -> usize {
    let (mut end, mut later) = (0, 0);
    for i in (0..voiced.len()).filter(|i| voiced[*i]) {
        later += 1;
        if i - end < MARGIN || later == WORD {
            (end, later) = (i + 1, 0);
        }
    }
    end
}

/// The middle of the longest quiet stretch after `from`.
fn longest_pause(voiced: &[bool], from: usize) -> usize {
    let (mut best, mut start) = ((0, voiced.len()), from);
    for i in from..=voiced.len() {
        if i == voiced.len() || voiced[i] {
            if i - start > best.0 {
                best = (i - start, start + (i - start) / 2);
            }
            start = i + 1;
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk of sound at a loudness, in dB.
    fn chunk(db: f32) -> Vec<f32> {
        let amplitude = 10f32.powf(db / 20.0) * std::f32::consts::SQRT_2;
        (0..CHUNK).map(|i| amplitude * (i as f32 * 0.35).sin()).collect()
    }

    fn hear(take: &mut Take, db: f32, chunks: usize) {
        (0..chunks).for_each(|_| { take.hear(&chunk(db)); });
    }

    #[test]
    fn quiet_and_loud_microphones_draw_the_same_line() {
        for (room, voice) in [(-70.0, -44.0), (-55.0, -28.0), (-42.0, -14.0)] {
            let mut meter = Meter::default();
            (0..20).for_each(|_| { meter.hear(&chunk(room)); });
            let (level, voiced) = meter.hear(&chunk(voice));
            assert!(voiced && level > 60, "voice at {voice}: {level}");
            let (level, voiced) = meter.hear(&chunk(room));
            assert!(!voiced && level < 10, "room at {room}: {level}");
            // Already talking when the microphone opens.
            assert!(Meter::default().hear(&chunk(voice.max(-30.0))).1);
        }
    }

    #[test]
    fn a_microphone_that_starts_with_nothing() {
        let mut meter = Meter::default();
        (0..5).for_each(|_| { meter.hear(&[0.0; CHUNK]); });
        assert!((0..100).all(|_| !meter.hear(&chunk(-55.0)).1), "that is only the room");
    }

    #[test]
    fn a_long_quiet_start_is_cut_off_without_a_part() {
        let mut take = Take::default();
        hear(&mut take, -60.0, 900);
        hear(&mut take, -20.0, 40);
        hear(&mut take, -60.0, LONGEST - 940);
        let before = take.len();
        assert_eq!(take.full_part(), None);
        assert!(take.len() < before, "so places in it have to be counted anew");
        assert!(take.last_part().is_some());
    }

    #[test]
    fn silence_and_clicks_are_not_speech() {
        for db in [-80.0, -60.0, -45.0] {
            let mut take = Take::default();
            hear(&mut take, db, 100);
            assert_eq!(take.last_part(), None, "{db}");
        }
        let mut take = Take::default();
        hear(&mut take, -60.0, 30);
        hear(&mut take, -20.0, 2);
        hear(&mut take, -60.0, 30);
        assert_eq!(take.last_part(), None);
    }

    #[test]
    fn quiet_ends_are_trimmed_and_short_words_padded() {
        let mut take = Take::default();
        hear(&mut take, -60.0, 100);
        hear(&mut take, -20.0, 60);
        hear(&mut take, -60.0, 100);
        assert_eq!(take.last_part().unwrap().len(), (60 + 2 * MARGIN) * CHUNK);
        let mut take = Take::default();
        hear(&mut take, -60.0, 2);
        hear(&mut take, -20.0, 8);
        assert_eq!(take.last_part().unwrap().len(), RATE);
    }

    #[test]
    fn a_pause_gives_what_the_end_will_give() {
        let mut take = Take::default();
        hear(&mut take, -60.0, 40);
        assert_eq!(take.at_pause(), None, "nobody has spoken");
        hear(&mut take, -20.0, 60);
        hear(&mut take, -60.0, MARGIN - 1);
        assert_eq!(take.at_pause(), None, "too short a pause");
        hear(&mut take, -60.0, 1);
        let early = take.at_pause();
        assert!(early.is_some());
        hear(&mut take, -60.0, 50);
        assert_eq!(take.at_pause(), None, "once for each pause");
        hear(&mut take, -20.0, WORD - 1); // a breath
        assert!(take.quiet() > MARGIN);
        hear(&mut take, -60.0, 20);
        assert_eq!(early, take.last_part());
        // A short word after the pause counts, from its start.
        hear(&mut take, -20.0, 60);
        hear(&mut take, -60.0, 20);
        hear(&mut take, -20.0, WORD);
        assert_eq!(take.quiet(), 0);
        hear(&mut take, -60.0, 20);
        assert_eq!(take.last_part().unwrap().len(), (60 + 20 + WORD + MARGIN) * CHUNK);
    }

    #[test]
    fn the_part_since_a_pause_is_what_was_said_after_it() {
        let mut take = Take::default();
        hear(&mut take, -20.0, 60);
        hear(&mut take, -60.0, MARGIN);
        let from = take.len();
        assert_eq!((take.said(from), take.since(from)), (0, None));
        hear(&mut take, -60.0, 20);
        hear(&mut take, -20.0, 40);
        assert_eq!(take.said(from), 40);
        assert_eq!(take.since(from).unwrap().len(), (MARGIN + 40) * CHUNK);
    }

    #[test]
    fn long_dictations_are_cut_at_the_longest_pause() {
        let mut take = Take::default();
        hear(&mut take, -60.0, 10);
        hear(&mut take, -20.0, 700);
        hear(&mut take, -60.0, 8); // a breath
        hear(&mut take, -20.0, 200);
        hear(&mut take, -60.0, 30); // a pause
        assert_eq!(take.full_part(), None);
        hear(&mut take, -20.0, LONGEST - 948);
        let part = take.full_part().unwrap();
        assert_eq!(part.len() / CHUNK, 10 + 700 + 8 + 200 + MARGIN);
        let rest = take.last_part().unwrap();
        assert_eq!(rest.len() / CHUNK, MARGIN + LONGEST - 948);
        // Someone who never pauses is cut anyway.
        let mut take = Take::default();
        hear(&mut take, -20.0, LONGEST);
        assert!(take.full_part().is_some());
    }

    #[test]
    fn the_trace_is_one_letter_per_90_ms() {
        let take = Take { levels: vec![0, 99, 0, 50, 10, 0, 0], ..Default::default() };
        assert_eq!(take.trace(), "oO0"); // 63, 31 and 0 counted up from '0'
    }
}
