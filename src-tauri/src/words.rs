//! Turns what the speech model heard into what should be typed.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

/// A dictionary entry: how to write a word, and what it tends to be heard as.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub write: String,
    #[serde(default)]
    pub hears: Vec<String>,
}

pub fn polish(heard: &str, dictionary: &[Word]) -> String {
    // The model sometimes writes "three thirty p.m." as "3 30 p.m."
    static CLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(1[0-2]|[1-9]) ([0-5]\d)( ?[ap]\.?m\b)").unwrap());
    let mut text = String::with_capacity(heard.len());
    for word in heard.split_whitespace() {
        if !text.is_empty() && !(text.ends_with(spaceless) && word.starts_with(spaceless)) {
            text.push(' ');
        }
        text.push_str(word);
    }
    let text = CLOCK.replace_all(&text, "$1:$2$3");
    line_breaks(&spell(&text, dictionary))
}

/// "New line" and "new paragraph" break the text, but only when they stand alone:
/// "a new line of products" stays as it is.
fn line_breaks(text: &str) -> String {
    static SPOKEN: LazyLock<Regex> = LazyLock::new(|| {
        let line = "new line|newline|nouvelle ligne|à la ligne|neue zeile|nueva línea|nuova riga|a capo|nova linha|nieuwe regel|nowa linia|νέα γραμμή|xuống dòng|换行|改行|줄바꿈|سطر جديد";
        let paragraph = "new paragraph|nouveau paragraphe|neuer absatz|nuevo párrafo|nuovo paragrafo|novo parágrafo|nieuwe alinea|nowy akapit|νέα παράγραφος|đoạn mới|新段落|新しい段落|새 문단|فقرة جديدة";
        let mark = ".!?…,;:。！？，、；：؟،؛";
        Regex::new(&format!(r"(?i)(^|[{mark}\n]) *(?:({line})|{paragraph})(?:[{mark}]+|$) *(\p{{Ll}}?)")).unwrap()
    });
    let mut text = text.to_string();
    // One at a time, because each break can start right where the last one ended.
    while SPOKEN.is_match(&text) {
        text = SPOKEN
            .replace(&text, |c: &Captures| {
                let gap = if c.get(2).is_some() { "\n" } else { "\n\n" };
                format!("{}{gap}{}", &c[1], c[3].to_uppercase())
            })
            .into_owned();
    }
    text
}

/// Puts dictionary words in place of what was heard: the word itself in any casing or
/// spacing, everything it is known to be heard as, and long words that sound the same.
fn spell(text: &str, dictionary: &[Word]) -> String {
    // Names stand in the middle of other words in some scripts, so there it is replaced anywhere.
    let mut text = text.to_string();
    for word in dictionary {
        for heard in word.hears.iter().filter(|h| h.contains(|c| spaceless(c) || is_korean(c))) {
            text = text.replace(heard, &word.write);
        }
    }
    let text = text.as_str();
    struct Known<'a> {
        write: &'a str,
        letters: Vec<char>,
        sound: Vec<char>,
        hears: Vec<Vec<char>>,
    }
    let known: Vec<Known> = dictionary
        .iter()
        .map(|w| {
            let letters = letters(&w.write);
            Known { write: &w.write, sound: sound(&letters), hears: w.hears.iter().map(|h| self::letters(h)).collect(), letters }
        })
        .collect();
    if known.is_empty() {
        return text.to_string();
    }
    let longest = dictionary
        .iter()
        .flat_map(|w| w.hears.iter().chain([&w.write]))
        .map(|s| pieces(s).len())
        .max()
        .unwrap_or(1)
        .max(3)
        + 1;

    let pieces = pieces(text);
    let mut found: Vec<(f32, usize, usize, &str)> = Vec::new(); // score, first and last piece, spelling
    for first in 0..pieces.len() {
        let mut heard = Vec::new();
        for last in first..(first + longest).min(pieces.len()) {
            if last > first && !matches!(&text[pieces[last - 1].1..pieces[last].0], " " | "-") {
                break;
            }
            heard.extend(letters(&text[pieces[last].0..pieces[last].1]));
            let heard_sound = sound(&heard);
            for k in &known {
                let exact = !heard.is_empty() && (k.letters == heard && plain_spelling(k.write) && (first == last || heard.len() > 5 || self::pieces(k.write).len() > 1) || k.hears.contains(&heard));
                let score = if exact { 2.0 } else { alike(&heard_sound, &k.sound) };
                if score > 0.0 {
                    found.push((score, first, last, k.write));
                }
            }
        }
    }
    // Best matches first, longer ones before shorter, and never two over the same words.
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then((b.2 - b.1).cmp(&(a.2 - a.1))));
    let mut chosen: Vec<(usize, usize, &str)> = Vec::new();
    for (_, first, last, write) in found {
        if chosen.iter().all(|c| last < c.0 || first > c.1) {
            chosen.push((first, last, write));
        }
    }
    chosen.sort_by_key(|c| c.0);

    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    for (first, last, write) in chosen {
        out.push_str(&text[at..pieces[first].0]);
        out.push_str(write);
        at = pieces[last].1;
    }
    out + &text[at..]
}

/// Where each word starts and ends. A possessive 's stays outside, so it survives.
fn pieces(text: &str) -> Vec<(usize, usize)> {
    static PIECE: LazyLock<Regex> = LazyLock::new(|| {
        let letter = r"[\p{L}\p{N}\p{M}--\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}]";
        Regex::new(&format!("{letter}+(?:['’]{letter}+)*")).unwrap()
    });
    PIECE
        .find_iter(text)
        .map(|m| {
            let s = m.as_str();
            let cut = ["'s", "’s", "'S", "’S"].iter().find(|p| s.ends_with(**p)).map_or(0, |p| p.len());
            (m.start(), m.end() - cut)
        })
        .collect()
}

/// What separates a text from the next one.
pub fn gap(text: &str) -> &'static str {
    if text.ends_with(|c| c == '\n' || spaceless(c)) { "" } else { " " }
}

/// Chinese and Japanese put no spaces between words or sentences.
fn spaceless(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{312f}' | '\u{31a0}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

/// Korean does, but adds its endings right to the name.
fn is_korean(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7af}')
}

fn letters(s: &str) -> Vec<char> {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).map(unaccent).collect()
}

/// "C++" is just "c" once its signs are gone, and must not take over every "c".
fn plain_spelling(write: &str) -> bool {
    letters(write).len() > 2 || write.chars().all(char::is_alphanumeric)
}

fn unaccent(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' | 'ơ' => 'o',
        'ř' => 'r',
        'ß' | 'ś' | 'š' | 'ş' => 's',
        'ť' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' | 'ư' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// Spells a word by its sounds: alike consonants become one letter, doubled letters
/// become single. "Kubernetes" is "kupernetes" and "cooper netties" is "kopernetis".
fn sound(letters: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    let mut i = 0;
    while i < letters.len() {
        let next = letters.get(i + 1).copied().unwrap_or(' ');
        let own = letters[i].to_string();
        let (code, used) = match (letters[i], next) {
            ('p', 'h') => ("f", 2),
            ('s' | 'c', 'h') => ("j", 2),
            ('t', 'h') => ("t", 2),
            ('c', 'k') => ("k", 2),
            ('i', 'e') => ("i", 2),
            ('c', 'e' | 'i' | 'y') | ('z', _) => ("s", 1),
            ('b', _) => ("p", 1),
            ('v', _) => ("f", 1),
            ('c' | 'g' | 'q', _) => ("k", 1),
            ('x', _) => ("ks", 1),
            ('d', _) => ("t", 1),
            ('y', _) => ("i", 1),
            ('h' | 'w', _) => ("", 1),
            _ => (own.as_str(), 1),
        };
        for c in code.chars() {
            if out.last() != Some(&c) {
                out.push(c);
            }
        }
        i += used;
    }
    out
}

/// How alike two words sound, from 0 (treat as different) to 1. They need the same
/// consonants in the same order. Only longer words count, because short ones that
/// sound the same are usually just other words.
fn alike(heard: &[char], word: &[char]) -> f32 {
    let consonants = |s: &[char]| s.iter().filter(|c| !"aeiou".contains(**c)).collect::<String>();
    if word.len() < 6 || heard.len() < 5 || consonants(word).len() < 3 || consonants(heard) != consonants(word) {
        return 0.0;
    }
    let size = heard.len().max(word.len());
    let off = distance(heard, word);
    if off > if size < 8 { 1 } else { size / 3 } { 0.0 } else { 1.0 - off as f32 / size as f32 }
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (diagonal + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(write: &str, hears: &[&str]) -> Word {
        Word { write: write.into(), hears: hears.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn plain_text_is_left_alone() {
        for text in ["Yes, please.", "We need three things. First, milk.", "It costs $125.", "Send it to anna.smith@example.com.", ""] {
            assert_eq!(polish(text, &[]), text);
        }
        assert_eq!(polish("  Two   spaces \n here ", &[]), "Two spaces here");
    }

    #[test]
    fn spoken_breaks_only_when_they_stand_alone() {
        assert_eq!(polish("Dear Anna. New line. Thanks for the draft. New paragraph. I like it.", &[]), "Dear Anna.\nThanks for the draft.\n\nI like it.");
        assert_eq!(polish("Dear Anna, new line, thanks for the draft.", &[]), "Dear Anna,\nThanks for the draft.");
        assert_eq!(polish("One. New line. New line. Two. New paragraph.", &[]), "One.\n\nTwo.\n\n");
        assert_eq!(polish("New line.", &[]), "\n");
        assert_eq!(polish("Lieber Jan. Neuer Absatz. Danke.", &[]), "Lieber Jan.\n\nDanke.");
        assert_eq!(polish("你好。 换行。 谢谢。", &[]), "你好。\n谢谢。");
        assert_eq!(polish("مرحبا، سطر جديد، شكرا. فقرة جديدة. نعم.", &[]), "مرحبا،\nشكرا.\n\nنعم.");
        for text in ["We are opening a new line of products next year.", "New line of products.", "Start a new paragraph."] {
            assert_eq!(polish(text, &[]), text);
        }
    }

    #[test]
    fn clock_times_get_their_colon() {
        assert_eq!(polish("The meeting is at 3 30 p.m. on 14 March.", &[]), "The meeting is at 3:30 p.m. on 14 March.");
        assert_eq!(polish("At 10 15 am.", &[]), "At 10:15 am.");
        assert_eq!(polish("Channel 4 30 minutes later.", &[]), "Channel 4 30 minutes later.");
    }

    #[test]
    fn dictionary_fixes_casing_spacing_and_known_mishearings() {
        let words = [word("PostgreSQL", &[]), word("Saoirse", &["sir sha", "say iris"]), word("TypeScript", &[]), word("Müller", &[])];
        assert_eq!(polish("Tell say Iris that postgresql is down.", &words), "Tell Saoirse that PostgreSQL is down.");
        assert_eq!(polish("Say Iris's type script and Muller's too", &words), "Saoirse's TypeScript and Müller's too");
        assert_eq!(polish("I say, Iris is here.", &words), "I say, Iris is here."); // a comma keeps words apart
    }

    #[test]
    fn long_words_are_found_by_sound() {
        let words = [word("Kubernetes", &[])];
        for heard in ["Cuba or Nets", "cooper netties", "Kubernettes", "kuber netes"] {
            assert_eq!(polish(&format!("So a {heard} cluster."), &words), "So a Kubernetes cluster.", "{heard}");
        }
    }

    #[test]
    fn other_words_are_not_taken_over() {
        let words = [word("Marie", &[]), word("Anderson", &[]), word("Berlin", &[]), word("C++", &["see plus plus"])];
        for text in ["Marine life, more or less, and Mary too.", "I understand the answer is on.", "The barline is thin.", "Plan C is a B or C."] {
            assert_eq!(polish(text, &words), text);
        }
        // Short names don't swallow two ordinary words.
        let names = [word("Ina", &[]), word("Isa", &[]), word("Ana", &[])];
        assert_eq!(polish("It is in a box. This is a test of ana.", &names), "It is in a box. This is a test of Ana.");
        assert_eq!(polish("I write see plus plus.", &words), "I write C++.");
    }

    #[test]
    fn other_scripts_match_as_written() {
        let words = [word("Ελένη", &["ελενι"])];
        assert_eq!(polish("Η Ελενι ήρθε.", &words), "Η Ελένη ήρθε.");
    }

    #[test]
    fn scripts_without_spaces() {
        // The parts of a long dictation, and what follows it.
        assert_eq!(polish("今天很好。 明天也是。", &[]), "今天很好。明天也是。");
        assert_eq!(polish("今日は 晴れです。 I agree.", &[]), "今日は晴れです。 I agree.");
        assert_eq!(polish("오늘은 좋아요. 내일도요.", &[]), "오늘은 좋아요. 내일도요.");
        assert_eq!(["好。", "です！", "좋아요.", "Yes.", "One.\n"].map(gap), ["", "", " ", " ", ""]);
        // Dictionary words stand in the middle of others there.
        let words = [word("Phonaut", &["フォノート"]), word("王小明", &["王晓明"]), word("지민", &["지문"])];
        assert_eq!(polish("我用phonaut写字，王晓明也用。", &words), "我用Phonaut写字，王小明也用。");
        assert_eq!(polish("これはフォノートです。", &words), "これはPhonautです。");
        assert_eq!(polish("지문이가 왔어요.", &words), "지민이가 왔어요.");
    }
}
