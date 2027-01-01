// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How common the words of a text are in a language, to tell a short dictation's language from what each language's
//! model wrote: the right one writes everyday words ("Send it.", "ধন্যবাদ", "शुक्रिया"), the others sounds spelled out
//! (সন্দ, आन्डू) or rare words. The lists are the 30,000 most common words of each, from wordfreq (CC BY-SA 4.0), made by
//! scripts/make-word-lists.py.

use crate::lang::{Language, is_word_char};
use std::{collections::HashMap, sync::OnceLock};

const ENGLISH: &str = include_str!("../words/en.txt");
const BANGLA: &str = include_str!("../words/bn.txt");
const HINDI: &str = include_str!("../words/hi.txt");

fn list(language: Language) -> &'static HashMap<&'static str, f32> {
    static LISTS: [OnceLock<HashMap<&str, f32>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let (at, text) = match language {
        Language::English => (0, ENGLISH),
        Language::Bangla => (1, BANGLA),
        Language::Hindi => (2, HINDI),
    };
    LISTS[at].get_or_init(|| {
        text.lines()
            .filter_map(|line| line.split_once('\t'))
            .filter_map(|(word, zipf)| Some((word, zipf.parse().ok()?)))
            .collect()
    })
}

/// The mean of how common each word is (its Zipf value: 7 for "the", 3 for a word seen once per million, 0 for one
/// not among the most common). 0 for no words.
pub fn commonness(text: &str, language: Language) -> f32 {
    let scores = scores(text, language);
    if scores.is_empty() {
        return 0.;
    }
    scores.iter().sum::<f32>() / scores.len() as f32
}

/// How common one word is in `language`: its Zipf value, 0 if it isn't among the most common.
pub fn zipf(word: &str, language: Language) -> f32 {
    list(language).get(word.to_lowercase().as_str()).copied().unwrap_or(0.)
}

/// The words of `language` at least this common.
pub(crate) fn at_least(zipf: f32, language: Language) -> impl Iterator<Item = &'static str> {
    list(language).iter().filter(move |(_, z)| **z >= zipf).map(|(word, _)| *word)
}

/// Each word's Zipf frequency in `language`, 0 for one not on its list.
fn scores(text: &str, language: Language) -> Vec<f32> {
    let list = list(language);
    words(text).map(|w| list.get(w.as_str()).copied().unwrap_or(0.)).collect()
}

/// The words of a text, in lowercase, with a plain apostrophe.
fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !is_word_char(c) && c != '\'' && c != '’')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('’', "'"))
}

/// More English words, rarer than the most common: Webster's Second (1934, public domain) as macOS ships it, those of
/// six letters or more not on the list, sorted one a line. See `words/en-more.LICENSE`.
const MORE_ENGLISH: &str = include_str!("../words/en-more.txt");

/// What a real English word that isn't among the most common counts for ("illiteracy", "telepathically"): less than
/// the least common of those (2.97), as it's rarer, but not 0, as it's a word.
pub const RARE_ENGLISH: f32 = 2.5;

/// Words shorter than this off the list don't count as English: the dictionary has short old words the English model
/// writes for Hindi ("theek").
const RARE_FROM: usize = 6;

/// Whether the English model's `word` is a real English word: on the list, or in the dictionary as it is or with -s,
/// -es, -ed, -ing and the like taken off ("facilities", "jealousies"), the dictionary having few such forms.
pub fn is_english_word(word: &str) -> bool {
    let word = word.to_lowercase().replace('’', "'");
    let word = word.strip_suffix("'s").unwrap_or(&word);
    let listed = |w: &str| list(Language::English).contains_key(w);
    if listed(word) {
        return true;
    }
    if word.len() < RARE_FROM || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    in_more_english(word) || bases(word).iter().any(|base| listed(base) || in_more_english(base))
}

/// How common the words the English model wrote are, as [`commonness`], but a real word not among the most common
/// counts [`RARE_ENGLISH`], not 0: "telepathically" is English, as surely as its sounds in Hindi letters aren't Hindi.
pub fn english_commonness(text: &str) -> f32 {
    let list = list(Language::English);
    let scores: Vec<f32> = words(text)
        .map(|w| match list.get(w.as_str()) {
            Some(zipf) => *zipf,
            None if is_english_word(&w) => RARE_ENGLISH,
            None => 0.,
        })
        .collect();
    if scores.is_empty() { 0. } else { scores.iter().sum::<f32>() / scores.len() as f32 }
}

/// Whether the English model wrote words, all of them real English ones.
pub fn all_english_words(text: &str) -> bool {
    let mut words = words(text).peekable();
    words.peek().is_some() && words.all(|w| is_english_word(&w))
}

/// What `word` may be with an ending taken off: "facilities" facility, "stopped" stop, "baked" bake.
fn bases(word: &str) -> Vec<String> {
    let mut bases = Vec::new();
    for (ending, instead) in
        [("ies", "y"), ("ied", "y"), ("es", ""), ("s", ""), ("ed", ""), ("d", ""), ("ing", ""), ("ing", "e")]
    {
        let Some(stem) = word.strip_suffix(ending) else { continue };
        bases.push(format!("{stem}{instead}"));
        // a doubled last letter: "stopped", "shipping"
        let doubled = stem.len() > 2 && stem.as_bytes()[stem.len() - 1] == stem.as_bytes()[stem.len() - 2];
        if instead.is_empty() && matches!(ending, "ed" | "ing") && doubled {
            bases.push(stem[..stem.len() - 1].to_string());
        }
    }
    bases
}

/// Whether `word` is in [`MORE_ENGLISH`]: looked up by halves in the text itself, so it takes no memory of its own.
fn in_more_english(word: &str) -> bool {
    let text = MORE_ENGLISH.as_bytes();
    let (mut from, mut to) = (0, text.len());
    while from < to {
        let middle = from + (to - from) / 2;
        let start = text[..middle].iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1).max(from);
        let end = text[start..].iter().position(|b| *b == b'\n').map_or(text.len(), |at| start + at);
        match text[start..end].cmp(word.as_bytes()) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => from = end + 1,
            std::cmp::Ordering::Greater => to = start,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyday_words_score_high_and_sounds_spelled_out_low() {
        assert!(commonness("Send it.", Language::English) > 5.5);
        assert!(commonness("ধন্যবাদ", Language::Bangla) > 5.);
        assert!(commonness("क्या हुआ", Language::Hindi) > 6.);
        assert_eq!(commonness("আন্ডু", Language::Bangla), 0.);
        assert_eq!(commonness("", Language::English), 0.);
        assert!(commonness("I'll send it", Language::English) > 5.);
    }

    #[test]
    fn real_english_words_count_though_they_are_rare() {
        // not among the 30,000 most common, but English
        for word in ["telepathically", "Illiteracy", "genetical", "telepathies", "illiteracies", "Telepathic's"] {
            assert!(is_english_word(word), "{word}");
        }
        assert_eq!(english_commonness("Illiteracy."), RARE_ENGLISH);
        assert_eq!(english_commonness("telepathically."), RARE_ENGLISH);
        assert!(all_english_words("Telepathically."));
        // the common ones count as before
        assert_eq!(english_commonness("Send it."), commonness("Send it.", Language::English));
        assert!(english_commonness("peak unemployment") > 4.);
    }

    #[test]
    fn hindi_and_bangla_in_english_letters_are_not_english_words() {
        for word in ["Shupriya", "Cholo", "Gamo", "Jello", "theek", "Nahi", "dhonnobad", "shukriya"] {
            assert!(!is_english_word(word), "{word}");
        }
        assert_eq!(english_commonness("Shupriya."), 0.);
        assert!(!all_english_words("Gamo macho."));
        assert!(!all_english_words(""));
        assert!(!is_english_word("টেলিপ্যাথি"));
    }

    #[test]
    fn every_word_of_the_dictionary_is_found_and_no_other() {
        let all: Vec<&str> = MORE_ENGLISH.lines().collect();
        assert!(all.windows(2).all(|pair| pair[0] < pair[1]), "sorted, each once");
        for word in all.iter().step_by(97).chain([all[0], all[all.len() - 1]].iter()) {
            assert!(in_more_english(word), "{word}");
            assert_eq!(in_more_english(&format!("{word}q")), all.binary_search(&format!("{word}q").as_str()).is_ok());
        }
        assert!(!in_more_english(""));
        assert!(!in_more_english("aaaaa"));
        assert!(!in_more_english("zzzzzzzzzz"));
    }
}
