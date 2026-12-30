// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Learns from the person's own corrections: they dictate, change a word where it landed, and the app knows it from then
//! on.
//!
//! [`Watch`] compares the text box with what was pasted into it. It knows nothing about how the box is read.

use crate::{
    lang::is_word_char,
    words::{Word, parse_words},
};

/// Looks at the box in a row that a correction must stay the same for: by then they have stopped typing.
const SETTLED: u32 = 6;
/// Enough when the box is emptied or closed, as when a message is sent right after the correction.
const SEEN: u32 = 2;
/// Longer dictations are only followed this far, in words.
const LONGEST: usize = 400;

/// Words the app typed, and what the person made of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub heard: String,
    pub typed: String,
}

/// A text box after a dictation went into it.
#[derive(Debug)]
pub struct Watch {
    /// What was in the box before the dictation. If this changes, the place is lost.
    before: String,
    pasted: Vec<String>,
    /// Corrections in the box now, and how many looks in a row they've been there.
    fixes: Vec<(Fix, u32)>,
}

/// The same text whichever spaces a box uses.
fn plain_spaces(text: &str) -> String {
    text.replace('\u{a0}', " ").replace("\r\n", "\n")
}

/// Words without the punctuation around them, or a possessive 's.
fn words(text: &str) -> Vec<String> {
    let bare = |word: &str| {
        let word = word.trim_matches(|c| !is_word_char(c));
        word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")).unwrap_or(word).to_string()
    };
    text.split_whitespace().map(bare).filter(|word| !word.is_empty()).collect()
}

impl Watch {
    /// `None` when the dictation can't be found in the box.
    pub fn new(text_box: &str, pasted: &str) -> Option<Self> {
        let (text_box, pasted) = (plain_spaces(text_box), plain_spaces(pasted));
        let at = text_box.rfind(pasted.trim())?;
        let mut pasted = words(&pasted);
        pasted.truncate(LONGEST);
        (!pasted.is_empty()).then(|| Self { before: text_box[..at].to_string(), pasted, fixes: Vec::new() })
    }

    /// Looks at the box again. Gives each correction once, when it has settled; `None` when the dictation is gone.
    pub fn look(&mut self, text_box: &str) -> Option<Vec<Fix>> {
        let text_box = plain_spaces(text_box);
        let now = words(text_box.strip_prefix(&self.before)?);
        if now.is_empty() {
            return None;
        }
        let fixes = corrections(&self.pasted, &now[..now.len().min(LONGEST * 2)]);
        let looks = |fix: &Fix| self.fixes.iter().find(|(f, _)| f == fix).map_or(0, |(_, looks)| *looks);
        self.fixes = fixes.into_iter().map(|fix| (looks(&fix) + 1, fix)).map(|(looks, fix)| (fix, looks)).collect();
        Some(self.fixes.iter().filter(|(_, looks)| *looks == SETTLED).map(|(fix, _)| fix.clone()).collect())
    }

    /// The box is gone: what had been corrected and not given yet.
    pub fn finish(self) -> Vec<Fix> {
        self.fixes.into_iter().filter(|(_, looks)| (SEEN..SETTLED).contains(looks)).map(|(fix, _)| fix).collect()
    }
}

/// Where one to three words became one or two, with the words on both sides left alone.
fn corrections(pasted: &[String], now: &[String]) -> Vec<Fix> {
    // longest run of words in common, from the end backwards
    let (rows, columns) = (pasted.len(), now.len());
    let mut common = vec![vec![0u16; columns + 1]; rows + 1];
    for p in (0..rows).rev() {
        for n in (0..columns).rev() {
            common[p][n] =
                if pasted[p] == now[n] { common[p + 1][n + 1] + 1 } else { common[p + 1][n].max(common[p][n + 1]) };
        }
    }
    let mut fixes = Vec::new();
    let (mut p, mut n) = (0, 0);
    loop {
        let (from_p, from_n) = (p, n);
        while p < rows && n < columns && pasted[p] != now[n] {
            if common[p + 1][n] >= common[p][n + 1] { p += 1 } else { n += 1 }
        }
        let at_end = p == rows || n == columns;
        let heard = if at_end { &pasted[from_p..] } else { &pasted[from_p..p] };
        let mut typed = if at_end { &now[from_n..] } else { &now[from_n..n] };
        if at_end && heard.len() == 1 && !typed.is_empty() {
            // the last word was corrected and they typed on
            typed = &typed[..1];
        }
        if (1..=3).contains(&heard.len()) && (1..=2).contains(&typed.len()) {
            fixes.push(Fix { heard: heard.join(" "), typed: typed.join(" ") });
        }
        if at_end {
            return fixes;
        }
        p += 1;
        n += 1;
    }
}

/// What the list should say after this correction. `None` when there is nothing to learn: an everyday word put in place
/// of another is only a choice of words. In place of something that isn't a word at all ("Karash" for "crash", as a
/// Bangla accent can make it sound), it is learned.
///
/// Both questions are about a lowercase word. `everyday`: the model surely knows it. `real`: someone may well say it. What
/// was heard is only replaced for good when it isn't real: "bhai" may be heard as "pie", and "pie" must still work.
pub fn learn(list: &str, fix: &Fix, everyday: impl Fn(&str) -> bool, real: impl Fn(&str) -> bool) -> Option<String> {
    let spellable = |c: char| is_word_char(c) || matches!(c, ' ' | '-' | '\'' | '’');
    let letters = fix.typed.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 3 || !fix.typed.chars().all(spellable) {
        return None;
    }
    let lower = fix.typed.to_lowercase();
    let own_capitals = |word: &str| word.chars().skip(1).any(char::is_uppercase) && word.to_uppercase() != word;
    let words = parse_words(list);
    let heard = fix.heard.to_lowercase();
    let is = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let taken = |word: &Word| is(&word.spelling, &heard) || word.sounds_like.iter().any(|s| is(s, &heard));
    let replace = heard != lower
        && !heard.contains(' ')
        && heard.chars().count() >= 3
        && heard.chars().all(spellable)
        && !real(&heard)
        && !words.iter().any(taken);
    let unusual = fix.typed.split(' ').any(|word| own_capitals(word) || !everyday(&word.to_lowercase()));
    if !unusual && !replace {
        return None;
    }
    // "Crash" typed at the start of a sentence is still "crash"
    let typed = if unusual { fix.typed.clone() } else { lower.clone() };

    if let Some(known) = words.iter().find(|word| is(&word.spelling, &lower)) {
        if !replace {
            return None;
        }
        let mut lines: Vec<String> = list.lines().map(String::from).collect();
        let line = lines.iter_mut().find(|line| parse_words(line).first() == Some(known))?;
        let separator = if known.sounds_like.is_empty() { ":" } else { "," };
        *line = format!("{}{separator} {}", line.trim_end().trim_end_matches([',', ':']), fix.heard);
        return Some(lines.join("\n") + "\n");
    }
    let line = if replace { format!("{typed}: {}", fix.heard) } else { typed };
    let gap = if list.is_empty() || list.ends_with('\n') { "" } else { "\n" };
    Some(format!("{list}{gap}{line}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(heard: &str, typed: &str) -> Fix {
        Fix { heard: heard.into(), typed: typed.into() }
    }

    /// What is learned from a box that stays as `after` once corrected.
    #[track_caller]
    fn check(before: &str, pasted: &str, after: &str, fixes: &[Fix]) {
        let mut watch = Watch::new(&format!("{before}{pasted}"), pasted).expect("the dictation");
        assert_eq!(watch.look(&format!("{before}{pasted}")), Some(vec![]));
        let seen: Vec<Fix> = (0..20).flat_map(|_| watch.look(after).unwrap_or_default()).collect();
        assert_eq!(seen, fixes);
        assert_eq!(watch.finish(), [], "already given");
    }

    #[test]
    fn sees_a_corrected_word() {
        check("", "Thanks Pi, see you.", "Thanks bhai, see you.", &[fix("Pi", "bhai")]);
        check("Hi. ", "Ask shove on now.", "Hi. Ask Siobhan now.", &[fix("shove on", "Siobhan")]);
        check("", "Shevaun's idea", "Siobhan's idea", &[fix("Shevaun", "Siobhan")]);
        check("", "Shevaun", "Siobhan", &[fix("Shevaun", "Siobhan")]);
        check("", "ask post hog", "ask PostHog", &[fix("post hog", "PostHog")]);
    }

    #[test]
    fn sees_past_what_was_typed_afterwards() {
        check("", "Thanks Pi", "Thanks bhai how are you today", &[fix("Pi", "bhai")]);
        check("", "Thanks Pi, see you.", "Thanks bhai, see you. And bring the keys", &[fix("Pi", "bhai")]);
        check("", "All good here.", "All good here. Bring the keys", &[]);
    }

    #[test]
    fn a_rewrite_is_not_a_correction() {
        check("", "can you send me the notes please", "forget it entirely mate thanks", &[]);
        check("", "send me the notes", "send the notes", &[]);
        check("", "send the notes", "send me all the notes", &[]);
    }

    #[test]
    fn waits_until_they_stop_typing() {
        let mut watch = Watch::new("Thanks Pi", "Thanks Pi").expect("the dictation");
        for half_typed in ["Thanks ", "Thanks b", "Thanks bh", "Thanks bha"] {
            assert_eq!(watch.look(half_typed), Some(vec![]));
        }
        watch.look("Thanks bhai");
        watch.look("Thanks bhai");
        assert_eq!(watch.look(""), None, "sent");
        assert_eq!(watch.finish(), [fix("Pi", "bhai")]);
    }

    #[test]
    fn loses_the_place_when_the_text_before_changes() {
        let mut watch = Watch::new("One. Two Pi", "Two Pi").expect("the dictation");
        assert_eq!(watch.look("Two bhai"), None);
        assert!(Watch::new("something else", "Two Pi").is_none());
    }

    fn ordinary(word: &str) -> bool {
        ["pi", "pie", "launch", "lunch", "post", "the", "i've", "been", "out", "dear", "crash"].contains(&word)
    }

    #[track_caller]
    fn learns(list: &str, heard: &str, typed: &str, after: Option<&str>) {
        assert_eq!(learn(list, &fix(heard, typed), ordinary, ordinary).as_deref(), after);
    }

    #[test]
    fn an_ordinary_word_is_never_replaced_for_good() {
        learns("", "Pi", "bhai", Some("bhai\n"));
        learns("", "shove on", "Siobhan", Some("Siobhan\n"));
        learns("", "Shevaun", "Siobhan", Some("Siobhan: Shevaun\n"));
    }

    #[test]
    fn a_choice_of_words_is_not_learned() {
        learns("", "launch", "lunch", None);
        learns("", "Pi", "dear", None);
        learns("", "Lunch", "Launch", None);
    }

    #[test]
    fn an_everyday_word_in_place_of_no_word_is_learned() {
        learns("", "Karash", "crash", Some("crash: Karash\n"));
        learns("", "Karash", "Crash", Some("crash: Karash\n"));
        learns("crash: Karash\n", "Korash", "crash", Some("crash: Karash, Korash\n"));
        learns("", "Pi", "b", None);
        learns("", "Pi", "me@example.com", None);
        learns("", "Pi", "3.14", None);
    }

    #[test]
    fn adds_to_the_list_and_keeps_the_rest() {
        learns("# mine\nSiobhan", "Shevaun", "Siobhan", Some("# mine\nSiobhan: Shevaun\n"));
        learns("Siobhan: Shevaun\nPostHog\n", "Shivorn", "Siobhan", Some("Siobhan: Shevaun, Shivorn\nPostHog\n"));
        learns("# mine", "Pi", "bhai", Some("# mine\nbhai\n"));
        learns("bhai\n", "Pi", "bhai", None);
        learns("Siobhan: Shevaun\n", "shevaun", "Siobhan", None);
        learns("Shevaun\n", "Shevaun", "Siobhan", Some("Shevaun\nSiobhan\n"));
        learns("", "posthog", "PostHog", Some("PostHog\n"));
    }
}
