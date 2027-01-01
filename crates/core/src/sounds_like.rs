// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The person's own names and words, heard as something that sounds like them: "Nasrat" is Nusrat, "debba sheesh"
//! Debashish. Only a word that isn't an everyday one is ever changed, so "holder" stays though Holter is on the list.

use crate::{
    Language, common_words,
    lang::is_word_char,
    roman::{BANGLA_WORDS, HINDI_WORDS, romanize},
    words::Word,
};
use std::{collections::HashSet, sync::OnceLock};

/// How unlike two words may sound, as a share of the longer one's sounds. On 600 sentences with names said by two
/// computer voices, and 647 read aloud without any, this put the most names right for few changes that weren't wanted.
const UNLIKE: f32 = 0.18;
/// With more words than this on the list, one of them is like almost anything, so they must sound closer.
const LONG_LIST: usize = 60;
const UNLIKE_LONG: f32 = 0.12;
/// Words at least this common (Zipf: once in a million) are what was said.
const EVERYDAY: f32 = 3.;
/// Heard as more than one word, none of them may be as common as this: "a", "to", "is".
const VERY_COMMON: f32 = 6.2;
/// A name of fewer sounds is like too much else.
const LEAST_SOUNDS: usize = 3;

struct Target<'a> {
    spelling: &'a str,
    sounds: Vec<char>,
    words: usize,
}

/// `text` with words that sound like one of `words`, and aren't everyday ones, spelled as on the list.
pub fn spell_by_sound(text: &str, words: &[Word]) -> String {
    let letters = |s: &str| s.chars().filter(char::is_ascii_alphabetic).collect::<String>().to_ascii_lowercase();
    let targets: Vec<Target> = words
        .iter()
        .filter(|word| !word.spelling.chars().any(|c| c.is_alphabetic() && !c.is_ascii()))
        .map(|word| Target {
            spelling: &word.spelling,
            sounds: sounds(&letters(&word.spelling)),
            words: word.spelling.split_whitespace().count(),
        })
        .filter(|target| target.sounds.len() >= LEAST_SOUNDS)
        .collect();
    if targets.is_empty() {
        return text.to_string();
    }
    let unlike = if targets.len() > LONG_LIST { UNLIKE_LONG } else { UNLIKE };
    let is_theirs = |heard: &str| words.iter().any(|word| letters(&word.spelling) == heard);
    let spans = spans(text);
    let (mut out, mut at, mut i) = (String::with_capacity(text.len()), 0, 0);
    while i < spans.len() {
        let mut best: Option<(f32, usize, &str)> = None;
        for n in [3, 2, 1] {
            let Some(run) = spans.get(i..i + n) else { continue };
            if run.windows(2).any(|pair| !matches!(&text[pair[0].1..pair[1].0], " " | "-")) {
                continue;
            }
            let heard: Vec<String> = run.iter().map(|(from, to)| letters(without_s(&text[*from..*to]))).collect();
            // as it should be already
            if is_theirs(&heard.concat()) {
                best = None;
                break;
            }
            let common: Vec<f32> = heard.iter().map(|word| commonness(word)).collect();
            if common.iter().all(|c| *c >= EVERYDAY) || n > 1 && common.iter().any(|c| *c >= VERY_COMMON) {
                continue;
            }
            let heard = sounds(&heard.concat());
            for target in &targets {
                let longer = heard.len().max(target.sounds.len());
                if n > target.words + 1 || heard.len().abs_diff(target.sounds.len()) > 3 {
                    continue;
                }
                let apart = distance(&heard, &target.sounds) / longer as f32;
                if apart <= unlike && best.is_none_or(|(least, ..)| apart < least) {
                    best = Some((apart, n, target.spelling));
                }
            }
        }
        let Some((_, n, spelling)) = best else {
            i += 1;
            continue;
        };
        let (from, to) = (spans[i].0, spans[i + n - 1].1);
        out.push_str(&text[at..from]);
        out.push_str(spelling);
        out.push_str(&text[from + without_s(&text[from..to]).len()..to]);
        at = to;
        i += n;
    }
    out.push_str(&text[at..]);
    out
}

/// Without the 's of "Nasrat's".
fn without_s(word: &str) -> &str {
    word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")).unwrap_or(word)
}

/// Each run of English letters, with the apostrophes inside it, that isn't part of a word in other letters or a number.
fn spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    let mut inside = false;
    for (at, c) in text.char_indices() {
        let part = is_word_char(c) || inside && matches!(c, '\'' | '’');
        if part {
            if !inside {
                spans.push((at, at, true));
            }
            if let Some(span) = spans.last_mut() {
                span.1 = at + c.len_utf8();
                span.2 &= c.is_ascii_alphabetic() || matches!(c, '\'' | '’');
            }
        }
        inside = part;
    }
    spans.into_iter().filter(|span| span.2).map(|(from, to, _)| (from, to)).collect()
}

/// Everyday Hindi and Bangla in English letters, as the English models write it: "yeh sahi hai" isn't about Sai.
fn is_everyday_roman(word: &str) -> bool {
    /// As common as these, a word is said by everyone.
    const COMMON: f32 = 4.;
    static ROMAN: OnceLock<HashSet<String>> = OnceLock::new();
    let roman = ROMAN.get_or_init(|| {
        let listed = [HINDI_WORDS, BANGLA_WORDS].into_iter().flat_map(str::lines);
        let listed = listed.filter_map(|line| line.split_once('\t')).map(|(_, roman)| roman.trim().to_lowercase());
        let common = [Language::Hindi, Language::Bangla]
            .into_iter()
            .flat_map(|language| common_words::at_least(COMMON, language))
            .map(|word| romanize(word, true, true).to_lowercase());
        listed.chain(common).collect()
    });
    roman.contains(word)
}

fn commonness(word: &str) -> f32 {
    let english = match common_words::zipf(word, Language::English) {
        0. if common_words::is_english_word(word) => common_words::RARE_ENGLISH,
        zipf => zipf,
    };
    // "to" is both: तो, and one of the commonest in English
    if is_everyday_roman(word) { english.max(EVERYDAY) } else { english }
}

/// How a word in lowercase is said, roughly: one letter for each sound, whatever it's spelled with.
fn sounds(word: &str) -> Vec<char> {
    const SPELLED: [(&str, &str); 15] = [
        ("ph", "f"),
        ("gh", "g"),
        ("ck", "k"),
        ("sch", "S"),
        ("sh", "S"),
        ("ch", "C"),
        ("th", "t"),
        ("wh", "w"),
        ("qu", "kw"),
        ("x", "ks"),
        ("kn", "n"),
        ("wr", "r"),
        ("bh", "b"),
        ("dh", "d"),
        ("kh", "k"),
    ];
    let mut word = word.to_string();
    for (spelled, said) in SPELLED {
        word = word.replace(spelled, said);
    }
    let word: Vec<char> = word.replace("jh", "j").chars().collect();
    let mut said: Vec<char> = Vec::new();
    for (n, &c) in word.iter().enumerate() {
        let c = match c {
            'c' if matches!(word.get(n + 1), Some('e' | 'i' | 'y')) => 's',
            'c' | 'q' => 'k',
            'z' => 's',
            'w' => 'v',
            'h' if n > 0 && matches!(word[n - 1], 'a' | 'e' | 'i' | 'o' | 'u') => continue,
            c => c,
        };
        if said.last() != Some(&c) {
            said.push(c);
        }
    }
    if said.len() > 3 && said.last() == Some(&'e') {
        said.pop();
    }
    said
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// Sounds easily taken for each other.
fn alike(a: char, b: char) -> bool {
    const PAIRS: [(char, char); 13] = [
        ('b', 'p'),
        ('d', 't'),
        ('g', 'k'),
        ('s', 'S'),
        ('S', 'C'),
        ('C', 'j'),
        ('m', 'n'),
        ('v', 'f'),
        ('v', 'b'),
        ('r', 'l'),
        ('j', 'g'),
        ('s', 'j'),
        ('t', 'C'),
    ];
    PAIRS.contains(&(a, b)) || PAIRS.contains(&(b, a))
}

/// How many sounds have to change to make one word the other, a vowel counting for less than a consonant.
fn distance(a: &[char], b: &[char]) -> f32 {
    let lost = |c: char| if is_vowel(c) || c == 'h' { 0.5 } else { 0.9 };
    let changed = |x: char, y: char| match () {
        () if x == y => 0.,
        () if is_vowel(x) && is_vowel(y) => 0.35,
        () if alike(x, y) => 0.5,
        () => 1.,
    };
    let mut row: Vec<f32> = vec![0.];
    for &c in b {
        row.push(row[row.len() - 1] + lost(c));
    }
    for &x in a {
        let before = std::mem::take(&mut row);
        row.push(before[0] + lost(x));
        for (j, &y) in b.iter().enumerate() {
            row.push((before[j + 1] + lost(x)).min(row[j] + lost(y)).min(before[j] + changed(x, y)));
        }
    }
    row[row.len() - 1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::parse_words;

    #[track_caller]
    fn check(heard: &str, words: &str, typed: &str) {
        assert_eq!(spell_by_sound(heard, &parse_words(words)), typed);
    }

    #[test]
    fn a_name_heard_as_it_sounds_is_spelled_as_listed() {
        check("Ask Nasrat about it.", "Nusrat", "Ask Nusrat about it.");
        check("Nasrat's notes", "Nusrat", "Nusrat's notes");
        check("I told Shivon.", "Siobhan\nShivaun", "I told Shivaun.");
    }

    #[test]
    fn everyday_words_stay() {
        check("The holder of the card", "Holter", "The holder of the card");
        check("Send it to them on Friday", "Sendit\nFryday", "Send it to them on Friday");
        check("", "Nusrat", "");
        check("Nasrat", "", "Nasrat");
    }

    #[test]
    fn everyday_hindi_and_bangla_in_english_letters_stay() {
        check("yeh sahi hai", "Sai", "yeh sahi hai");
        check("ami bolbo ektu por", "Balbo\nEktaa", "ami bolbo ektu por");
    }

    #[test]
    fn what_isnt_in_english_letters_stays() {
        check("নুসরাত কে বলো, नुसरत", "Nusrat", "নুসরাত কে বলো, नुसरत");
        check("nasrat2 v1", "Nusrat", "nasrat2 v1");
        check("Nasrat", "নুসরাত", "Nasrat");
    }

    #[test]
    fn a_name_thats_right_already_stays() {
        check("Nusrat and Nasrat", "Nusrat", "Nusrat and Nusrat");
        check("Rehan met Rihan", "Rehan\nRihan", "Rehan met Rihan");
    }
}
