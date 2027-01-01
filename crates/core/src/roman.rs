// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Hindi and Bangla in English letters, as people type them in chats: "lekin kal subah thoda late aaunga", "ami ekhon
//! banglay kotha bolchi". Not a scholarly transliteration (no ā, ś): there's no standard, so the commonest words are
//! spelled as most people spell them, and the rest by rules.
//!
//! The rules drop the vowel a consonant carries where it isn't said, as in speech: at the end of a word (कल is "kal",
//! not "kala"), and between a vowel-consonant and a consonant-vowel (करते is "karte", আমরা is "amra").

use std::collections::HashMap;
use std::sync::OnceLock;

/// `text` with every Devanagari word (if `hindi`) and Bangla word (if `bangla`) in English letters; the rest as it
/// was.
pub fn romanize(text: &str, hindi: bool, bangla: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let mut word_script = None;
    let flush = |word: &mut String, script: Option<Script>, out: &mut String| {
        match script {
            Some(script) => out.push_str(&romanize_word(word, script)),
            None => out.push_str(word),
        }
        word.clear();
    };
    let text = if bangla { taka(text) } else { text.to_string() };
    for c in text.chars() {
        // the joiners only shape the letters, and inside a word don't end it (র‍্যাব)
        if matches!(c, '\u{200C}' | '\u{200D}') && word_script.is_some() {
            continue;
        }
        let script = script_of(c).filter(|s| match s {
            Script::Devanagari => hindi,
            Script::Bangla => bangla,
        });
        // a mark or a letter of the word going: the word goes on
        if script.is_some() && (word.is_empty() || word_script == script) {
            word.push(c);
            word_script = script;
            continue;
        }
        flush(&mut word, word_script, &mut out);
        word_script = None;
        match script {
            Some(_) => {
                word.push(c);
                word_script = script;
            }
            // the joiners only shape the letters
            None if matches!(c, '\u{200C}' | '\u{200D}') => {}
            None => out.push(match c {
                '।' | '॥' => '.',
                _ => c,
            }),
        }
    }
    flush(&mut word, word_script, &mut out);
    out
}

/// The taka sign as it's written in English letters, "Tk", spaced from the amount: "৳৫০০" is "Tk 500".
fn taka(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '৳' {
            out.push(c);
            continue;
        }
        out.push_str("Tk");
        if chars.peek().is_some_and(|next| !next.is_whitespace()) {
            out.push(' ');
        }
    }
    out
}

/// As [`romanize`], as a dictation is read: each sentence starts with a capital, as English letters are written
/// ("Lekin kal subah aaunga. Meeting theek hai"), and so do names already in English letters ("friday" is "Friday"). A
/// word with a capital already stays as it is ("iPhone"), and text with no Hindi or Bangla to change exactly as it was.
pub fn romanize_to_read(text: &str, hindi: bool, bangla: bool) -> String {
    let changes = text.chars().filter_map(script_of).any(|s| match s {
        Script::Devanagari => hindi,
        Script::Bangla => bangla,
    });
    if !changes {
        return romanize(text, hindi, bangla);
    }
    sentences_capitalised(&romanize(&names_capitalised(text), hindi, bangla))
}

/// `text` with each name in small English letters spelled as English writes it.
fn names_capitalised(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        match crate::spelled_english::as_name(word) {
            Some(name) if word.chars().all(|c| c.is_ascii_lowercase()) => out.push_str(name),
            _ => out.push_str(word),
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// `text` with the first word of each sentence, and of each line, starting with a capital.
fn sentences_capitalised(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut starts = true;
    let mut rest = text;
    while !rest.is_empty() {
        let space_len = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        let (space, after) = rest.split_at(space_len);
        if space.contains('\n') {
            starts = true;
        }
        out.push_str(space);
        let word_len = after.find(char::is_whitespace).unwrap_or(after.len());
        let (word, after) = after.split_at(word_len);
        rest = after;
        // marks before it ("(lekin", "\"haan") don't start it
        let Some(at) = word.find(char::is_alphanumeric) else {
            out.push_str(word);
            continue;
        };
        let first = word[at..].chars().next().unwrap_or_default();
        if starts && first.is_ascii_lowercase() && !word.chars().any(char::is_uppercase) {
            out.push_str(&word[..at]);
            out.push(first.to_ascii_uppercase());
            out.push_str(&word[at + 1..]);
        } else {
            out.push_str(word);
        }
        let end = word.trim_end_matches(['"', '\'', '”', '’', ')', ']']);
        starts = end.ends_with(['.', '?', '!']);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Script {
    Devanagari,
    Bangla,
}

pub(crate) fn script_of(c: char) -> Option<Script> {
    match c {
        // not the danda, which ends sentences in both
        '\u{0964}' | '\u{0965}' | '৳' => None,
        '\u{0900}'..='\u{097F}' => Some(Script::Devanagari),
        '\u{0980}'..='\u{09FF}' => Some(Script::Bangla),
        _ => None,
    }
}

/// What follows a consonant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum After {
    /// The vowel it carries: "a" in Hindi, "o" in Bangla, unless dropped.
    Inherent,
    /// A vowel sign.
    Sign(&'static str),
    /// The virama: no vowel, part of a cluster.
    Nothing,
}

#[derive(Clone, Debug)]
pub(crate) struct Unit {
    /// `None` for a vowel written on its own.
    pub(crate) consonant: Option<&'static str>,
    pub(crate) vowel: After,
    /// For a vowel written on its own.
    pub(crate) own_vowel: &'static str,
    pub(crate) nasal: bool,
    /// The visarga.
    pub(crate) breath: bool,
    pub(crate) dropped: bool,
}

fn romanize_word(word: &str, script: Script) -> String {
    if let Some(known) = common(script).get(decomposed(word).as_str()) {
        return (*known).to_string();
    }
    // digits and the odd sign on their own
    let units = units(&decomposed(word), script);
    if units.is_empty() {
        return word.chars().map(|c| digit(c).unwrap_or(c)).collect();
    }
    spell(drop_silent(units, script), script)
}

fn digit(c: char) -> Option<char> {
    match c {
        '\u{0966}'..='\u{096F}' => char::from_digit(c as u32 - 0x0966, 10),
        '\u{09E6}'..='\u{09EF}' => char::from_digit(c as u32 - 0x09E6, 10),
        _ => None,
    }
}

pub(crate) fn units(word: &str, script: Script) -> Vec<Unit> {
    let mut units: Vec<Unit> = Vec::new();
    let chars: Vec<char> = word.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // a dot under the letter makes another sound: ज़ is z, ड़ is r
        let nukta = chars.get(i + 1) == Some(&'\u{093C}') || chars.get(i + 1) == Some(&'\u{09BC}');
        if let Some(sound) = consonant(c, nukta, script) {
            units.push(Unit {
                consonant: Some(sound),
                vowel: After::Inherent,
                own_vowel: "",
                nasal: false,
                breath: false,
                dropped: false,
            });
            i += if nukta { 2 } else { 1 };
            continue;
        }
        if let Some(sound) = vowel(c, script) {
            units.push(Unit {
                consonant: None,
                vowel: After::Inherent,
                own_vowel: sound,
                nasal: false,
                breath: false,
                dropped: false,
            });
        } else if let Some(sound) = sign(c, script) {
            if let Some(last) = units.last_mut().filter(|u| u.consonant.is_some()) {
                last.vowel = After::Sign(sound);
            }
        } else if matches!(c, '\u{094D}' | '\u{09CD}') {
            if let Some(last) = units.last_mut() {
                last.vowel = After::Nothing;
            }
        } else if matches!(c, '\u{0902}' | '\u{0901}' | '\u{0982}' | '\u{0981}') {
            // Bangla's chandrabindu (ঁ) is seldom written in English letters
            if let Some(last) = units.last_mut()
                && c != '\u{0981}'
            {
                last.nasal = true;
            }
        } else if matches!(c, '\u{0903}' | '\u{0983}') {
            if let Some(last) = units.last_mut() {
                last.breath = true;
            }
        } else if let Some(d) = digit(c) {
            // a number inside a word: keep it as a vowel-less unit
            units.push(Unit {
                consonant: None,
                vowel: After::Nothing,
                own_vowel: DIGITS[d as usize - '0' as usize],
                nasal: false,
                breath: false,
                dropped: false,
            });
        }
        i += 1;
    }
    units
}

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// Drops the carried vowel where it isn't said: at the end of a word (not in a word of one letter), and in the middle between a vowel-consonant and a consonant-vowel, looked at from the end.
fn drop_silent(mut units: Vec<Unit>, script: Script) -> Vec<Unit> {
    let carries = |u: &Unit| u.consonant.is_some() && u.vowel == After::Inherent && !u.nasal && !u.breath;
    let n = units.len();
    // after a cluster Bangla says it (জন্য "jonno", শব্দ "shobdo"), Hindi only before r, y, v (मित्र "mitra", but
    // शब्द "shabd")
    let after_cluster = n > 1 && units[n - 2].vowel == After::Nothing;
    let said_after_cluster = script == Script::Bangla || matches!(units[n - 1].consonant, Some("r" | "y" | "v"));
    if n > 1 && carries(&units[n - 1]) && !(after_cluster && said_after_cluster) {
        units[n - 1].dropped = true;
    }
    let sounded = |u: &Unit| u.vowel != After::Nothing && !u.dropped;
    for i in (1..n.saturating_sub(1)).rev() {
        if carries(&units[i]) && sounded(&units[i - 1]) && units[i + 1].consonant.is_some() && sounded(&units[i + 1]) {
            units[i].dropped = true;
        }
    }
    units
}

fn spell(units: Vec<Unit>, script: Script) -> String {
    let mut out = String::new();
    let last = units.len() - 1;
    for (i, unit) in units.iter().enumerate() {
        let first_syllable = units[..i].iter().all(|u| u.consonant.is_some() && u.vowel == After::Nothing);
        if let Some(consonant) = unit.consonant {
            // য and ব after a cluster sign double the consonant before them, as said (জন্য is "jonno"), and aren't
            // said at the start of a word (ব্যর্থ is "bortho")
            let joined = script == Script::Bangla
                && i > 0
                && units[i - 1].vowel == After::Nothing
                && matches!(consonant, "j" | "b")
                && unit.consonant != units[i - 1].consonant;
            if joined && i > 1 {
                let before = units[i - 1].consonant.unwrap_or("");
                out.push_str(before.get(..1).unwrap_or(""));
            } else if !joined {
                out.push_str(consonant);
            }
            match &unit.vowel {
                After::Inherent if !unit.dropped => out.push_str(if script == Script::Devanagari { "a" } else { "o" }),
                After::Sign(sound) => out.push_str(&long_vowel(sound, script, first_syllable, i == last)),
                _ => {}
            }
        } else {
            out.push_str(&long_vowel(unit.own_vowel, script, first_syllable, i == last));
        }
        if unit.nasal {
            let next = units.get(i + 1).and_then(|u| u.consonant).unwrap_or("");
            out.push_str(match script {
                Script::Bangla => "ng",
                Script::Devanagari if matches!(next.chars().next(), Some('p' | 'b' | 'm')) => "m",
                Script::Devanagari => "n",
            });
        }
        if unit.breath {
            out.push('h');
        }
    }
    out
}

/// Hindi's long vowels as people type them: ā is "aa" in a word's first syllable ("aaj", "kaam") and "a" after
/// ("hamara"); ī is "i" at the end ("bhi", "nahi") and "ee" before ("theek"); ū likewise ("tu", "phool").
fn long_vowel(sound: &str, script: Script, first: bool, last: bool) -> String {
    if script == Script::Bangla {
        return sound.to_string();
    }
    match sound {
        "aa" if !first => "a",
        "ee" if last => "i",
        "oo" if last => "u",
        _ => sound,
    }
    .to_string()
}

fn consonant(c: char, nukta: bool, script: Script) -> Option<&'static str> {
    Some(match (script, c, nukta) {
        (Script::Devanagari, 'क', true) => "q",
        (Script::Devanagari, 'ख', true) => "kh",
        (Script::Devanagari, 'ग', true) => "g",
        (Script::Devanagari, 'ज', true) => "z",
        (Script::Devanagari, 'ड', true) => "d",
        (Script::Devanagari, 'ढ', true) => "dh",
        (Script::Devanagari, 'फ', true) => "f",
        (Script::Devanagari, 'क', _) => "k",
        (Script::Devanagari, 'ख', _) => "kh",
        (Script::Devanagari, 'ग', _) => "g",
        (Script::Devanagari, 'घ', _) => "gh",
        (Script::Devanagari, 'ङ', _) => "n",
        (Script::Devanagari, 'च', _) => "ch",
        (Script::Devanagari, 'छ', _) => "chh",
        (Script::Devanagari, 'ज', _) => "j",
        (Script::Devanagari, 'झ', _) => "jh",
        (Script::Devanagari, 'ञ', _) => "n",
        (Script::Devanagari, 'ट', _) => "t",
        (Script::Devanagari, 'ठ', _) => "th",
        (Script::Devanagari, 'ड', _) => "d",
        (Script::Devanagari, 'ढ', _) => "dh",
        (Script::Devanagari, 'ण', _) => "n",
        (Script::Devanagari, 'त', _) => "t",
        (Script::Devanagari, 'थ', _) => "th",
        (Script::Devanagari, 'द', _) => "d",
        (Script::Devanagari, 'ध', _) => "dh",
        (Script::Devanagari, 'न', _) => "n",
        (Script::Devanagari, 'प', _) => "p",
        (Script::Devanagari, 'फ', _) => "ph",
        (Script::Devanagari, 'ब', _) => "b",
        (Script::Devanagari, 'भ', _) => "bh",
        (Script::Devanagari, 'म', _) => "m",
        (Script::Devanagari, 'य', _) => "y",
        (Script::Devanagari, 'र', _) => "r",
        (Script::Devanagari, 'ल', _) => "l",
        (Script::Devanagari, 'व', _) => "v",
        (Script::Devanagari, 'श', _) => "sh",
        (Script::Devanagari, 'ष', _) => "sh",
        (Script::Devanagari, 'स', _) => "s",
        (Script::Devanagari, 'ह', _) => "h",
        (Script::Bangla, 'ড', true) => "r",
        (Script::Bangla, 'ঢ', true) => "rh",
        (Script::Bangla, 'য', true) => "y",
        (Script::Bangla, 'ক', _) => "k",
        (Script::Bangla, 'খ', _) => "kh",
        (Script::Bangla, 'গ', _) => "g",
        (Script::Bangla, 'ঘ', _) => "gh",
        (Script::Bangla, 'ঙ', _) => "ng",
        (Script::Bangla, 'চ', _) => "ch",
        (Script::Bangla, 'ছ', _) => "ch",
        (Script::Bangla, 'জ', _) => "j",
        (Script::Bangla, 'ঝ', _) => "jh",
        (Script::Bangla, 'ঞ', _) => "n",
        (Script::Bangla, 'ট', _) => "t",
        (Script::Bangla, 'ঠ', _) => "th",
        (Script::Bangla, 'ড', _) => "d",
        (Script::Bangla, 'ঢ', _) => "dh",
        (Script::Bangla, 'ণ', _) => "n",
        (Script::Bangla, 'ত', _) => "t",
        (Script::Bangla, 'থ', _) => "th",
        (Script::Bangla, 'দ', _) => "d",
        (Script::Bangla, 'ধ', _) => "dh",
        (Script::Bangla, 'ন', _) => "n",
        (Script::Bangla, 'প', _) => "p",
        (Script::Bangla, 'ফ', _) => "f",
        (Script::Bangla, 'ব', _) => "b",
        (Script::Bangla, 'ভ', _) => "bh",
        (Script::Bangla, 'ম', _) => "m",
        (Script::Bangla, 'য', _) => "j",
        (Script::Bangla, 'র', _) => "r",
        (Script::Bangla, 'ল', _) => "l",
        (Script::Bangla, 'শ', _) => "sh",
        (Script::Bangla, 'ষ', _) => "sh",
        (Script::Bangla, 'স', _) => "s",
        (Script::Bangla, 'হ', _) => "h",
        (Script::Bangla, 'ৎ', _) => "t",
        // Assamese's, sometimes in Bangla text
        (Script::Bangla, 'ৰ', _) => "r",
        (Script::Bangla, 'ৱ', _) => "w",
        _ => return None,
    })
}

/// A vowel written on its own.
fn vowel(c: char, script: Script) -> Option<&'static str> {
    Some(match (script, c) {
        (Script::Devanagari, 'अ') => "a",
        (Script::Devanagari, 'आ') => "aa",
        (Script::Devanagari, 'इ') => "i",
        (Script::Devanagari, 'ई') => "ee",
        (Script::Devanagari, 'उ') => "u",
        (Script::Devanagari, 'ऊ') => "oo",
        (Script::Devanagari, 'ऋ') => "ri",
        (Script::Devanagari, 'ए') => "e",
        (Script::Devanagari, 'ऐ') => "ai",
        (Script::Devanagari, 'ओ' | 'ऑ') => "o",
        (Script::Devanagari, 'ऍ') => "e",
        (Script::Devanagari, 'औ') => "au",
        (Script::Bangla, 'অ') => "o",
        (Script::Bangla, 'আ') => "a",
        (Script::Bangla, 'ই' | 'ঈ') => "i",
        (Script::Bangla, 'উ' | 'ঊ') => "u",
        (Script::Bangla, 'ঋ') => "ri",
        (Script::Bangla, 'এ') => "e",
        (Script::Bangla, 'ঐ') => "oi",
        (Script::Bangla, 'ও') => "o",
        (Script::Bangla, 'ঔ') => "ou",
        _ => return None,
    })
}

/// A vowel sign after a consonant.
fn sign(c: char, script: Script) -> Option<&'static str> {
    Some(match (script, c) {
        (Script::Devanagari, 'ा') => "aa",
        (Script::Devanagari, 'ि') => "i",
        (Script::Devanagari, 'ी') => "ee",
        (Script::Devanagari, 'ु') => "u",
        (Script::Devanagari, 'ू') => "oo",
        (Script::Devanagari, 'ृ') => "ri",
        (Script::Devanagari, 'े') => "e",
        (Script::Devanagari, 'ै') => "ai",
        (Script::Devanagari, 'ो' | 'ॉ') => "o",
        (Script::Devanagari, 'ॅ') => "e",
        (Script::Devanagari, 'ौ') => "au",
        (Script::Bangla, 'া') => "a",
        (Script::Bangla, 'ি' | 'ী') => "i",
        (Script::Bangla, 'ু' | 'ূ') => "u",
        (Script::Bangla, 'ৃ') => "ri",
        (Script::Bangla, 'ে') => "e",
        (Script::Bangla, 'ৈ') => "oi",
        (Script::Bangla, 'ো') => "o",
        (Script::Bangla, 'ৌ') => "ou",
        _ => return None,
    })
}

/// The commonest words, as most people spell them: the rules would give "naheen" and "mem".
fn common(script: Script) -> &'static HashMap<String, &'static str> {
    static HINDI: OnceLock<HashMap<String, &str>> = OnceLock::new();
    static BANGLA: OnceLock<HashMap<String, &str>> = OnceLock::new();
    let (cell, list) = match script {
        Script::Devanagari => (&HINDI, HINDI_WORDS),
        Script::Bangla => (&BANGLA, BANGLA_WORDS),
    };
    cell.get_or_init(|| {
        list.lines().filter_map(|line| line.split_once('\t')).map(|(w, r)| (decomposed(w.trim()), r.trim())).collect()
    })
}

/// The letters with a dot under them as two characters, letter and dot, however they were written: speech models
/// write ड़ both ways.
pub(crate) fn decomposed(word: &str) -> String {
    let mut out = String::with_capacity(word.len() + 4);
    for c in word.chars() {
        let (base, dot) = match c {
            '\u{0958}'..='\u{095E}' => (['क', 'ख', 'ग', 'ज', 'ड', 'ढ', 'फ'][c as usize - 0x0958], '\u{093C}'),
            '\u{09DC}' => ('ড', '\u{09BC}'),
            '\u{09DD}' => ('ঢ', '\u{09BC}'),
            '\u{09DF}' => ('য', '\u{09BC}'),
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push(base);
        out.push(dot);
    }
    out
}

pub(crate) const HINDI_WORDS: &str = include_str!("../words/hi-roman.txt");
pub(crate) const BANGLA_WORDS: &str = include_str!("../words/bn-roman.txt");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_joiner_taka_and_rarer_letters_keep_their_sound() {
        assert_eq!(romanize("র\u{200D}্যাব", false, true), "rab");
        assert_eq!(romanize("৳৫০০ দিলাম", false, true), "Tk 500 dilam");
        assert_eq!(romanize("৳ ৫০০", false, true), "Tk 500");
        assert_eq!(romanize("ৰাম ৱাই", false, true), "ram wai");
        assert_eq!(romanize("ऍप कॅमेरा", true, false), "ep kemera");
    }

    #[test]
    fn hindi_as_people_type_it() {
        let hindi = |s: &str| romanize(s, true, false);
        assert_eq!(hindi("लेकिन कल सुबह थोड़ा लेट आऊंगा।"), "lekin kal subah thoda let aaunga.");
        assert_eq!(hindi("मुझे लगता है कि ये डिज़ाइन ठीक है"), "mujhe lagta hai ki ye dizain theek hai");
        assert_eq!(hindi("सबको हमारा आइडिया बहुत पसंद आया"), "sabko hamara aaidiya bahut pasand aaya");
        assert_eq!(hindi("समझना करते निकल समय"), "samajhna karte nikal samay");
        // English words stay as they were; Bangla too, unless asked
        assert_eq!(hindi("The meeting went well, सबको पसंद আমি"), "The meeting went well, sabko pasand আমি");
        assert_eq!(hindi("कमरा १०"), "kamra 10");
        assert_eq!(hindi("मिनट्स शब्द मित्र"), "minats shabd mitra");
    }

    #[test]
    fn sentences_start_with_a_capital_as_read() {
        let hindi = |s: &str| romanize_to_read(s, true, false);
        assert_eq!(
            hindi("लेकिन कल सुबह थोड़ा लेट आऊंगा। meeting ठीक है?"),
            "Lekin kal subah thoda let aaunga. Meeting theek hai?"
        );
        assert_eq!(hindi("कल meeting को मिलते हैं"), "Kal meeting ko milte hain", "only the start of a sentence");
        assert_eq!(hindi("कल friday को india जाना है"), "Kal Friday ko India jaana hai", "names in English letters");
        assert_eq!(hindi("कल fridays को"), "Kal fridays ko", "a whole name only");
        assert_eq!(hindi("iPhone ले लो। \"हाँ\" ठीक"), "iPhone le lo. \"Haan\" theek");
        assert_eq!(hindi("ठीक है\nकल मिलते हैं"), "Theek hai\nKal milte hain");
        assert_eq!(hindi("2500 रुपये दो"), "2500 rupye do");
        assert_eq!(hindi("3.5 लाख"), "3.5 lakh");
        // nothing to put in English letters: as it was
        for kept in ["so the plan is fine. okay", "we march on friday", "আমি এখন", ""] {
            assert_eq!(hindi(kept), kept);
        }
        assert_eq!(romanize_to_read("আমি এখন। हाँ", false, true), "Ami ekhon. हाँ");
    }

    #[test]
    fn names_days_and_months_have_capitals() {
        let hindi = |s: &str| romanize_to_read(&crate::spelled_english::in_english(s), true, false);
        assert_eq!(hindi("सोमवार को भारत से दिल्ली जाना है"), "Somvar ko Bharat se Delhi jaana hai");
        assert_eq!(hindi("हम फ्राइडे को इंडिया जाएंगे"), "Hum Friday ko India jaaenge");
        assert_eq!(hindi("मई और जून में, हिंदी में"), "May aur June mein, Hindi mein");
        assert_eq!(hindi("दो लाख का गूगल बजट"), "Do lakh ka Google budget");
    }

    #[test]
    fn bangla_as_people_type_it() {
        let bangla = |s: &str| romanize(s, false, true);
        assert_eq!(bangla("আমি এখন বাংলায় কথা বলছি"), "ami ekhon banglay kotha bolchi");
        assert_eq!(bangla("আমরা করতে সকাল মানুষ"), "amra korte shokal manush");
        assert_eq!(bangla("তোমার জন্য, কেমন আছো?"), "tomar jonno, kemon acho?");
        assert_eq!(bangla("কারণ টেস্টিং এখনো শেষ হয়নি।"), "karon testing ekhono shesh hoyni.");
        assert_eq!(bangla("ব্যর্থ দ্বিতীয় বিচ্ছিন্ন \u{200C}অন্য"), "bortho ditiyo bichchinno onno");
    }
}
