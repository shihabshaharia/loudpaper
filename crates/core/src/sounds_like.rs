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

/// How unlike what was read a listed word may sound when the model, listening for the list, wrote it there. Farther than
/// [`UNLIKE`], as it was heard as well.
const HEARD_UNLIKE: f32 = 0.35;
/// And than one everyday word: in meetings, most of those the model made a name of weren't it.
const HEARD_UNLIKE_EVERYDAY: f32 = 0.2;

/// Whether listening for `words` could change what was read: something in `text` isn't one of them but sounds like it.
pub fn worth_hearing_again(text: &str, words: &[String]) -> bool {
    let (spans, targets) = (spans(text), listed(words));
    let heard: Vec<String> = spans.iter().map(|(from, to)| letters(without_s(&text[*from..*to]))).collect();
    (0..heard.len()).any(|at| {
        targets.iter().any(|target| {
            (1..=target.words + 1).any(|n| heard.get(at..at + n).is_some_and(|run| target.fits(run).is_some()))
        })
    })
}

/// `text`, with the listed `words` that the model wrote in `again`, where it was listening for them. Only those, and only
/// in place of something that sounds like them: listening for names, it bends ordinary words to them too.
pub fn with_words_heard(text: &str, again: &str, words: &[String]) -> String {
    let targets = listed(words);
    let (spans, others) = (spans(text), spans(again));
    let read = |text: &str, spans: &[(usize, usize)]| -> Vec<String> {
        spans.iter().map(|(from, to)| letters(without_s(&text[*from..*to]))).collect()
    };
    let (heard, heard_again) = (read(text, &spans), read(again, &others));
    let listed_already: HashSet<&str> = targets.iter().map(|target| target.letters.as_str()).collect();
    let pairs = in_both(&heard, &heard_again);
    let mut swaps: Vec<(usize, usize, &str)> = Vec::new();
    let mut at = 0;
    while at < heard_again.len() {
        let found = targets.iter().filter_map(|target| {
            let n = (1..=target.words + 1)
                .find(|n| heard_again.get(at..at + n).is_some_and(|run| run.concat() == target.letters))?;
            Some((n, target))
        });
        let Some((n, target)) = found.max_by_key(|(n, _)| *n) else {
            at += 1;
            continue;
        };
        // what was read between the words on both sides that both have
        let from = pairs.iter().rev().find(|(_, b)| *b < at).map_or(0, |(a, _)| a + 1);
        let to = pairs.iter().find(|(_, b)| *b >= at + n).map_or(heard.len(), |(a, _)| *a);
        let from = from.max(swaps.last().map_or(0, |(_, to, _)| *to));
        let there =
            || (from..to).flat_map(|a| (1..=target.words + 1).map(move |n| (a, a + n))).filter(|(_, b)| *b <= to);
        // it may be there already, or be taken for itself
        if !there().any(|(a, b)| heard[a..b].concat() == target.letters) {
            let best = there()
                .filter(|(a, b)| !heard[*a..*b].iter().any(|word| listed_already.contains(word.as_str())))
                .filter_map(|(a, b)| Some((target.fits(&heard[a..b])?, a, b)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, a, b)) = best {
                swaps.push((a, b, target.spelling));
            }
        }
        at += n;
    }
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (a, b, spelling) in swaps {
        let (from, to) = (spans[a].0, spans[b - 1].1);
        out.push_str(&text[done..from]);
        out.push_str(spelling);
        out.push_str(&text[from + without_s(&text[from..to]).len()..to]);
        done = to;
    }
    out.push_str(&text[done..]);
    out
}

/// A listed word, to be found where something that sounds like it was read.
struct Listed<'a> {
    spelling: &'a str,
    letters: String,
    sounds: Vec<char>,
    words: usize,
}

impl Listed<'_> {
    /// How unlike it these words sound, if they're near enough to be it.
    fn fits(&self, run: &[String]) -> Option<f32> {
        let whole = run.concat();
        let there = |n| run.windows(n).any(|part| part.concat() == self.letters);
        if whole.is_empty() || (1..=run.len()).any(there) {
            return None;
        }
        let apart = self.apart(&whole);
        let near = match run {
            [word] if commonness(word) >= EVERYDAY => apart <= HEARD_UNLIKE_EVERYDAY,
            [_] => apart <= HEARD_UNLIKE,
            // it's only all of them if it's less like each alone
            _ => apart <= HEARD_UNLIKE && run.iter().all(|word| apart < self.apart(word)),
        };
        near.then_some(apart)
    }

    /// From 0, the same sounds, to 1, none of them.
    fn apart(&self, heard: &str) -> f32 {
        let heard = sounds(heard);
        distance(&heard, &self.sounds) / heard.len().max(self.sounds.len()) as f32
    }
}

fn listed(words: &[String]) -> Vec<Listed<'_>> {
    let mut seen = HashSet::new();
    let words = words.iter().filter(|word| !word.chars().any(|c| c.is_alphabetic() && !c.is_ascii()));
    words
        .map(|word| (word, letters(word)))
        .filter(|(_, letters)| seen.insert(letters.clone()))
        .map(|(word, letters)| Listed {
            spelling: word,
            sounds: sounds(&letters),
            letters,
            words: word.split_whitespace().count(),
        })
        .filter(|word| word.sounds.len() >= LEAST_SOUNDS)
        .collect()
}

/// The words both have, in the same order, as many as can be: where each is in `a` and in `b`.
fn in_both(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let mut most = vec![vec![0_u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            most[i][j] = if a[i] == b[j] { most[i + 1][j + 1] + 1 } else { most[i + 1][j].max(most[i][j + 1]) };
        }
    }
    let (mut pairs, mut i, mut j) = (Vec::new(), 0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if most[i + 1][j] >= most[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

fn letters(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphabetic).collect::<String>().to_ascii_lowercase()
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

    #[track_caller]
    fn check_again(text: &str, again: &str, words: &[&str], typed: &str) {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        assert_eq!(with_words_heard(text, again, &words), typed);
        assert!(text == typed || worth_hearing_again(text, &words));
    }

    #[test]
    fn a_listed_word_heard_the_second_time_is_taken_where_it_sounds_alike() {
        check_again("Ask knows rat about it.", "Ask Nusrat about it.", &["Nusrat"], "Ask Nusrat about it.");
        check_again(
            "I saw Deb Asheesh's notes, yes.",
            "I saw Debashish's notes, yes.",
            &["Debashish"],
            "I saw Debashish's notes, yes.",
        );
        check_again("Nozrat and Raffy came", "Nusrat and Ravi came", &["Nusrat", "Ravi"], "Nusrat and Ravi came");
    }

    #[test]
    fn nothing_else_from_the_second_time_is_taken() {
        check_again("We ship it on Monday.", "We shipped on a Monday.", &["Nusrat"], "We ship it on Monday.");
        // nothing there sounds like it
        check_again("The meeting is at ten.", "Nusrat is at ten.", &["Nusrat"], "The meeting is at ten.");
        check_again("Yes.", "Yes. Nusrat Nusrat", &["Nusrat"], "Yes.");
        // somewhere else in the sentence
        check_again(
            "Nozrat said the bill is due",
            "Nozrat said the bill is Nusrat",
            &["Nusrat"],
            "Nozrat said the bill is due",
        );
        // an everyday word, and not near enough
        check_again("We need a doctor today", "We need a Victor today", &["Victor"], "We need a doctor today");
        check_again("", "Nusrat", &["Nusrat"], "");
        check_again("Nozrat", "", &["Nusrat"], "Nozrat");
        check_again("Nozrat", "Nusrat", &[], "Nozrat");
    }

    #[test]
    fn another_listed_word_that_was_read_stays() {
        check_again("Rihan came", "Rehan came", &["Rehan", "Rihan"], "Rihan came");
    }

    #[test]
    fn a_word_thats_there_already_isnt_written_twice() {
        check_again("Nusrat asked", "Nusrat asked", &["Nusrat"], "Nusrat asked");
        check_again("nusrat nozrat", "Nusrat", &["Nusrat"], "nusrat nozrat");
    }

    #[test]
    fn listening_again_is_only_worth_it_near_a_listed_word() {
        let words = ["Nusrat".to_string(), "Debashish".to_string()];
        assert!(worth_hearing_again("Ask Nozrat", &words));
        assert!(!worth_hearing_again("Ask Nusrat", &words));
        assert!(!worth_hearing_again("We could go home", &words));
        assert!(!worth_hearing_again("", &words) && !worth_hearing_again("Ask Nozrat", &[]));
    }
}
