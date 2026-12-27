//! Tells holding, tapping and double-tapping apart.
//!
//! Hold to talk and let go to finish. Two quick taps keep listening hands-free until
//! the next tap. Recording starts on the first press either way, so no word is lost
//! while it is still unclear which one it will be.

use std::time::{Duration, Instant};

const TAP: Duration = Duration::from_millis(300); // shorter than this is a tap, not a hold
const GAP: Duration = Duration::from_millis(350); // longest wait for the second tap
const SHORTCUT: Duration = Duration::from_millis(1000); // another key this early means Ctrl+C and the like

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Down,
    Up,
    Escape,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Start,
    HandsFree,
    Finish,
    Discard,
}

#[derive(Default)]
pub enum Taps {
    #[default]
    Idle,
    Held(Instant),
    Tapped(Instant),
    HandsFree,
}

impl Taps {
    pub fn press(&mut self, press: Press, at: Instant) -> Option<Act> {
        let (next, act) = match (&*self, press) {
            (Taps::Idle, Press::Down) => (Taps::Held(at), Act::Start),
            (Taps::Held(since), Press::Up) if at.duration_since(*since) < TAP => {
                *self = Taps::Tapped(at);
                return None;
            }
            (Taps::Held(_), Press::Up) => (Taps::Idle, Act::Finish),
            (Taps::Held(since), Press::Other) if at.duration_since(*since) < SHORTCUT => (Taps::Idle, Act::Discard),
            (Taps::Tapped(_), Press::Down) => (Taps::HandsFree, Act::HandsFree),
            (Taps::Tapped(_), Press::Other) => (Taps::Idle, Act::Discard),
            (Taps::HandsFree, Press::Down) => (Taps::Idle, Act::Finish),
            (Taps::Held(_) | Taps::Tapped(_) | Taps::HandsFree, Press::Escape) => (Taps::Idle, Act::Discard),
            _ => return None,
        };
        *self = next;
        Some(act)
    }

    /// When `wait_over` needs to be asked again.
    pub fn deadline(&self) -> Option<Instant> {
        match self {
            Taps::Tapped(at) => Some(*at + GAP),
            _ => None,
        }
    }

    /// A single tap that no second one followed.
    pub fn wait_over(&mut self, now: Instant) -> Option<Act> {
        if self.deadline().is_some_and(|d| now >= d) {
            *self = Taps::Idle;
            return Some(Act::Discard);
        }
        None
    }

    /// The key may still be down, so nothing should be typed right now.
    pub fn busy(&self) -> bool {
        matches!(self, Taps::Held(_) | Taps::Tapped(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays (milliseconds, press) pairs and returns what happened when.
    fn play(presses: &[(u64, Press)], until: u64) -> Vec<(u64, Act)> {
        let start = Instant::now();
        let (mut taps, mut acts) = (Taps::default(), Vec::new());
        let mut presses = presses.iter().peekable();
        for ms in 0..=until {
            let now = start + Duration::from_millis(ms);
            acts.extend(taps.wait_over(now).map(|a| (ms, a)));
            while let Some((_, press)) = presses.next_if(|(at, _)| *at == ms) {
                acts.extend(taps.press(*press, now).map(|a| (ms, a)));
            }
        }
        acts
    }

    #[test]
    fn hold_and_let_go() {
        assert_eq!(play(&[(0, Press::Down), (2000, Press::Up)], 3000), [(0, Act::Start), (2000, Act::Finish)]);
    }

    #[test]
    fn a_lone_tap_is_dropped() {
        assert_eq!(play(&[(0, Press::Down), (100, Press::Up)], 1000), [(0, Act::Start), (450, Act::Discard)]);
    }

    #[test]
    fn two_taps_go_hands_free_until_the_next() {
        let taps = [(0, Press::Down), (90, Press::Up), (220, Press::Down), (300, Press::Up), (9000, Press::Down), (9080, Press::Up)];
        assert_eq!(play(&taps, 9900), [(0, Act::Start), (220, Act::HandsFree), (9000, Act::Finish)]);
    }

    #[test]
    fn escape_discards_and_the_release_is_ignored() {
        assert_eq!(play(&[(0, Press::Down), (900, Press::Escape), (1500, Press::Up)], 2000), [(0, Act::Start), (900, Act::Discard)]);
        assert_eq!(play(&[(0, Press::Escape)], 10), []);
    }

    #[test]
    fn a_shortcut_with_the_same_key_is_not_a_dictation() {
        assert_eq!(play(&[(0, Press::Down), (120, Press::Other), (260, Press::Up)], 1000), [(0, Act::Start), (120, Act::Discard)]);
        // But brushing a key in the middle of a sentence must not lose it.
        assert_eq!(play(&[(0, Press::Down), (4000, Press::Other), (5000, Press::Up)], 6000), [(0, Act::Start), (5000, Act::Finish)]);
        // Typing is fine while hands-free.
        assert_eq!(play(&[(0, Press::Down), (90, Press::Up), (200, Press::Down), (280, Press::Up), (400, Press::Other)], 900), [(0, Act::Start), (200, Act::HandsFree)]);
    }
}
