// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/dictation/words.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Changed: Rust, matching written out by hand instead of with regular expressions, a "sounds like" list for each word.

//! The person's own words (names, products, acronyms), spelled the way they typed them in settings.
//!
//! The speech model gets them as hints ([`hints`]). What it still hears wrong is put right afterwards: any case, a word
//! heard as two ("post hog", "open-ai"), and for longer words one letter off ("post hoc"), as long as it starts with the
//! same letter.

use crate::{lang::is_word_char, sounds_like::spell_by_sound};
use std::sync::OnceLock;

/// One line of the person's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub spelling: String,
    /// What else it comes out as. All of these are typed as `spelling`.
    pub sounds_like: Vec<String>,
}

impl Word {
    /// The word itself and everything it's heard as.
    fn forms(&self) -> impl Iterator<Item = &String> {
        self.sounds_like.iter().chain([&self.spelling])
    }
}

/// Reads the list: a word on each line, with `: heard as, or as` after it if needed. Lines starting with `#` are notes.
pub fn parse_words(list: &str) -> Vec<Word> {
    let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let lines = list.lines().map(str::trim).filter(|line| !line.starts_with('#'));
    let words = lines.map(|line| {
        let (spelling, heard) = line.split_once(':').unwrap_or((line, ""));
        Word { spelling: tidy(spelling), sounds_like: heard.split(',').map(tidy).filter(|s| !s.is_empty()).collect() }
    });
    words.filter(|word| !word.spelling.is_empty()).collect()
}

/// `list` with what's typed in Settings on it: "Siobhan", or "Siobhan: Shevaun" with what it's also heard as. A word
/// already there gets the new ones too. Everything else stays as it was written. `None`: nothing new in it.
pub fn with_word(list: &str, typed: &str) -> Option<String> {
    let new = parse_words(typed).into_iter().next()?;
    let is = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let written = |word: &Word| match word.sounds_like.as_slice() {
        [] => word.spelling.clone(),
        heard => format!("{}: {}", word.spelling, heard.join(", ")),
    };
    let mut lines: Vec<String> = list.lines().map(String::from).collect();
    let known = lines.iter_mut().find_map(|line| {
        let word = parse_words(line).into_iter().next().filter(|word| is(&word.spelling, &new.spelling))?;
        Some((line, word))
    });
    match known {
        Some((line, before)) => {
            let mut word = Word { spelling: new.spelling, sounds_like: before.sounds_like.clone() };
            for heard in new.sounds_like {
                if !word.sounds_like.iter().any(|known| is(known, &heard)) {
                    word.sounds_like.push(heard);
                }
            }
            if word == before {
                return None;
            }
            *line = written(&word);
        }
        None => lines.push(written(&new)),
    }
    Some(lines.join("\n") + "\n")
}

/// `list` without this word, as it's spelled there. Notes and everything else stay.
pub fn without_word(list: &str, spelling: &str) -> String {
    let is_it = |line: &&str| parse_words(line).first().is_some_and(|word| word.spelling == spelling);
    list.lines().filter(|line| !is_it(line)).map(|line| format!("{line}\n")).collect()
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// How to write `spelling` after `before`: an everyday word ("bhai") still starts a sentence with a capital.
fn fitted(spelling: &str, before: &[char], heard_capital: bool) -> String {
    let last = before.iter().rev().find(|c| !c.is_whitespace());
    let starts_sentence = last.is_none_or(|c| matches!(c, '.' | '!' | '?' | '।'));
    if heard_capital && starts_sentence { capitalised(spelling) } else { spelling.to_string() }
}

/// Shorter words are no use as hints: "Sam" would be heard in every "some".
const HINT_FROM: usize = 4;

/// What to tell the speech model to listen for.
pub fn hints(words: &[Word]) -> Vec<String> {
    let mut hints = Vec::new();
    for form in words.iter().flat_map(Word::forms).filter(|form| form.chars().count() >= HINT_FROM) {
        hints.push(form.clone());
        // to the model "bhai" and "Bhai" are different words
        let capital = capitalised(form);
        if capital != *form {
            hints.push(capital);
        }
    }
    hints
}

/// A letter of Bangla or Devanagari.
fn is_indic(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{097F}' | '\u{0980}'..='\u{09FF}')
}

/// A word this long may be heard one letter off; a shorter one ("Sam", "AI") must match exactly.
const FUZZY_FROM: usize = 6;

fn same_letter(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// How strictly a word must stand on its own to be respelled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    /// The person's own words: one space or hyphen may fall between any two letters ("post hog", "open-ai").
    Loose,
    /// Built-in words: spaces only where the word has them, and not inside paths, flags, addresses or capitals.
    Strict,
}

/// Where `letters` end in `text` if they start at `from`.
fn match_at(text: &[char], from: usize, letters: &[char], how: Match) -> Option<usize> {
    let gap = |c: Option<&char>| match how {
        Match::Loose => matches!(c, Some(' ' | '-')),
        Match::Strict => matches!(c, Some(' ')),
    };
    let joins = how == Match::Loose;
    let mut at = from;
    for (n, &letter) in letters.iter().enumerate() {
        if matches!(letter, ' ' | '-') {
            if !gap(text.get(at)) {
                return None;
            }
        } else {
            if joins && n > 0 && gap(text.get(at)) {
                at += 1;
            }
            if !text.get(at).is_some_and(|&c| same_letter(c, letter)) {
                return None;
            }
        }
        at += 1;
    }
    Some(at)
}

/// Whether a match may end here (or start after `c`): built-in words need a space or sentence punctuation, so
/// `~/.ssh`, `--json` and `me@zsh.org` stay as they are.
fn edge(text: &[char], at: usize, how: Match) -> bool {
    let Some(&c) = text.get(at) else { return true };
    match how {
        Match::Loose => !is_word_char(c),
        Match::Strict => {
            c.is_whitespace()
                || matches!(c, ',' | ';' | '!' | '?' | ')' | '"' | '”' | '’' | '\'')
                || (matches!(c, '.' | ':') && text.get(at + 1).is_none_or(|n| n.is_whitespace()))
        }
    }
}

fn edge_before(text: &[char], at: usize, how: Match) -> bool {
    at == 0
        || match how {
            Match::Loose => !is_word_char(text[at - 1]),
            Match::Strict => text[at - 1].is_whitespace() || matches!(text[at - 1], '(' | '"' | '“' | '‘'),
        }
}

/// Types `spelling` wherever `heard` is.
fn spell_exact(text: &[char], heard: &str, spelling: &str, how: Match) -> Vec<char> {
    let letters: Vec<char> = if how == Match::Loose {
        heard.chars().filter(|c| !c.is_whitespace() && *c != '-').collect()
    } else {
        heard.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect()
    };
    if letters.is_empty() {
        return text.to_vec();
    }
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        // the edges must be whole words, so "AI" never matches inside "said"
        let end = if edge_before(text, at, how) { match_at(text, at, &letters, how) } else { None };
        // a built-in word in capitals is someone's name for something else: ASIF, GREP_OPTIONS
        let shouted = |end: usize| {
            let found = &text[at..end];
            found.len() > 1 && found.iter().all(|c| !c.is_lowercase()) && spelling.chars().any(char::is_lowercase)
        };
        let strict = how == Match::Strict;
        match end.filter(|&e| edge(text, e, how) && !(strict && shouted(e))) {
            Some(end) => {
                out.extend(fitted(spelling, &text[..at], text[at].is_uppercase()).chars());
                at = end;
            }
            None => {
                out.push(text[at]);
                at += 1;
            }
        }
    }
    out
}

fn tail(s: &[char], from: usize) -> &[char] {
    s.get(from..).unwrap_or(&[])
}

/// At most one letter added, dropped or changed.
fn one_off(a: &[char], b: &[char]) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    tail(a, i + 1) == tail(b, i + 1) || tail(a, i + 1) == tail(b, i) || tail(a, i) == tail(b, i + 1)
}

fn plain(chars: &[char]) -> Vec<char> {
    chars.iter().filter(|c| is_word_char(**c)).flat_map(|c| c.to_lowercase()).collect()
}

/// Start and end of every run of word characters.
fn spans(text: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, &c) in text.iter().enumerate() {
        match (is_word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

fn spell_fuzzy(mut text: Vec<char>, words: &[Word]) -> Vec<char> {
    let targets: Vec<(&String, Vec<char>)> = words
        .iter()
        .flat_map(|w| w.forms().map(|form| (&w.spelling, plain(&form.chars().collect::<Vec<_>>()))))
        // In Bangla and Hindi one letter more or less is another form of the word (করবে, করবেন; करेंगे, करेंगी): only
        // an exact match counts there.
        .filter(|(_, p)| p.len() >= FUZZY_FROM && !p.iter().any(|&c| is_indic(c)))
        .collect();
    if targets.is_empty() {
        return text;
    }
    let spans = spans(&text);
    let mut edits = Vec::new();
    let mut i = 0;
    while i < spans.len() {
        let mut taken = 1;
        // two words heard apart, then one, against each long word of the person's
        for n in [2, 1] {
            let Some(&(_, end)) = spans.get(i + n - 1) else { continue };
            if n == 2 && !matches!(&text[spans[i].1..spans[i + 1].0], [' ' | '-']) {
                continue;
            }
            let heard = plain(&text[spans[i].0..end]);
            let hit = targets.iter().find(|(_, p)| heard != *p && heard.first() == p.first() && one_off(&heard, p));
            if let Some((word, _)) = hit {
                edits.push((spans[i].0, end, *word));
                taken = n;
                break;
            }
        }
        i += taken;
    }
    for (start, end, word) in edits.into_iter().rev() {
        let word = fitted(word, &text[..start], text[start].is_uppercase());
        text.splice(start..end, word.chars());
    }
    text
}

/// Names, apps and terms everyone uses, spelled their usual way: the built-in vocabulary, then the person's own words.
pub fn spell_words(text: &str, words: &[Word]) -> String {
    spell_own(&own_name(&spell_known(text, built_in())), words)
}

/// The person's own words. Any spelling counts, and long words may be one letter off.
fn spell_own(text: &str, words: &[Word]) -> String {
    let text: String = spell_fuzzy(spell_listed(text, words), words).into_iter().collect();
    spell_by_sound(&text, words)
}

/// The person's own words in a meeting, only as they listed them. The built-in vocabulary is for what's dictated: in a
/// call "what's up?" isn't WhatsApp. Nor is anything one letter off, as others talk too: a "clause" isn't Claude.
pub fn spell_meeting(text: &str, words: &[Word]) -> String {
    spell_listed(&own_name(text), words).into_iter().collect()
}

/// The app's own name, which the speech model writes as two words.
fn own_name(text: &str) -> String {
    const HEARD: &str = "loud paper";
    // nearly always there's nothing to do
    if !text.to_lowercase().contains(HEARD) {
        return text.to_string();
    }
    spell_exact(&text.chars().collect::<Vec<_>>(), HEARD, "Loudpaper", Match::Strict).into_iter().collect()
}

fn spell_listed(text: &str, words: &[Word]) -> Vec<char> {
    let mut out: Vec<char> = text.chars().collect();
    for word in words {
        for form in word.forms() {
            out = spell_exact(&out, form, &word.spelling, Match::Loose);
        }
    }
    out
}

/// Exactly as listed, never one letter off: with thousands of words, everyday ones would be caught. Nor joined from
/// pieces: "has an" is not Hasan, nor "Mac OS X" macOS. The vocabulary lists the pieces it means ("post hog").
fn spell_known(text: &str, words: &[Word]) -> String {
    let mut out: Vec<char> = text.chars().collect();
    let mut lower: String = text.to_lowercase();
    for word in words {
        for form in word.forms() {
            // most words aren't there at all: a cheap look first
            let start: String =
                form.chars().filter(|c| c.is_alphanumeric()).take(2).flat_map(char::to_lowercase).collect();
            if !lower.contains(&start) {
                continue;
            }
            let changed = spell_exact(&out, form, &word.spelling, Match::Strict);
            if changed != out {
                out = changed;
                lower = out.iter().collect::<String>().to_lowercase();
            }
        }
    }
    out.into_iter().collect()
}

/// The vocabulary that comes with the app: `data/vocabulary.txt`, made by `scripts/vocabulary/build.py`.
pub fn built_in() -> &'static [Word] {
    static WORDS: OnceLock<Vec<Word>> = OnceLock::new();
    WORDS.get_or_init(|| parse_words(include_str!("../data/vocabulary.txt")))
}

/// Everything to tell the speech model to listen for: the person's own words, then the built-in ones it needs.
pub fn all_hints(words: &[Word]) -> Vec<String> {
    let mut all = hints(words);
    all.extend(built_in_hints().iter().cloned());
    all
}

/// Words from the built-in vocabulary that the speech model gets wrong unless told to listen for them.
pub fn built_in_hints() -> &'static [String] {
    static HINTS: OnceLock<Vec<String>> = OnceLock::new();
    HINTS.get_or_init(|| {
        let lines = include_str!("../data/hints.txt").lines().map(str::trim);
        lines.filter(|line| !line.is_empty() && !line.starts_with('#')).map(String::from).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(heard: &str, words: &[&str], typed: &str) {
        assert_eq!(spell_own(heard, &parse_words(&words.join("\n"))), typed);
    }

    #[test]
    fn the_apps_own_name_is_spelled_right() {
        let said = "I tried Loud Paper today, and loud paper worked.";
        assert_eq!(spell_meeting(said, &[]), "I tried Loudpaper today, and Loudpaper worked.");
        assert_eq!(spell_meeting("Loud paper is open", &[]), "Loudpaper is open");
        assert_eq!(spell_meeting("Two loud papers, cloud paper", &[]), "Two loud papers, cloud paper");
    }

    #[test]
    fn words_are_added_and_taken_off_without_touching_the_rest() {
        let list = "# mine\n\nSiobhan: Shevaun\nPostHog";
        let added = with_word(list, "  Northwind ").expect("new");
        assert_eq!(added, "# mine\n\nSiobhan: Shevaun\nPostHog\nNorthwind\n");
        assert_eq!(
            with_word(list, "Siobhan: Chevonne, shevaun").unwrap().lines().nth(2),
            Some("Siobhan: Shevaun, Chevonne")
        );
        assert_eq!(with_word(list, "posthog").unwrap().lines().last(), Some("posthog"), "spelled the new way");
        for same in ["PostHog", "Siobhan", "Siobhan: shevaun", "", "  ", "# a note", ": heard"] {
            assert_eq!(with_word(list, same), None, "{same:?}");
        }
        assert_eq!(with_word("", "Elif: Aleef").as_deref(), Some("Elif: Aleef\n"));
        assert_eq!(without_word(&added, "Siobhan"), "# mine\n\nPostHog\nNorthwind\n");
        assert_eq!(without_word(&added, "siobhan"), added, "only as it's spelled");
    }

    #[test]
    fn spells_a_word_as_the_person_typed_it() {
        check("send it to frigade and yogurt", &["Frigade"], "send it to Frigade and yogurt");
        check("hello there", &[], "hello there");
    }

    #[test]
    fn joins_a_word_heard_as_two() {
        check("ask the post hog team", &["PostHog"], "ask the PostHog team");
        check("the open-ai bill", &["OpenAI"], "the OpenAI bill");
    }

    #[test]
    fn never_changes_part_of_a_longer_word() {
        check("said it again", &["AI"], "said it again");
        check("an ai tool", &["AI"], "an AI tool");
    }

    #[test]
    fn forgives_one_letter_in_long_words_only() {
        check("the post hoc dashboard, with frigate.", &["PostHog", "Frigade"], "the PostHog dashboard, with Frigade.");
        check("ask sal", &["Sam"], "ask sal");
        check("a big brigade", &["Frigade"], "a big brigade");
    }

    #[test]
    fn types_the_word_for_everything_it_sounds_like() {
        let niamh = ["Niamh: Neve, knee of"];
        check("ask neve, then Knee of again", &niamh, "ask Niamh, then Niamh again");
        check("Neve's idea", &niamh, "Niamh's idea");
        check("never ask", &niamh, "never ask");
        check("send it to Shevawn", &["Siobhan: Shevaun"], "send it to Siobhan");
    }

    #[test]
    fn in_a_meeting_only_what_is_listed_is_respelled() {
        let words = parse_words("Siobhan: Shevaun\nClaude\nClaude Code: cloud code");
        let spell = |text: &str| spell_meeting(text, &words);
        assert_eq!(spell("Shevaun opened cloud code, then claude."), "Siobhan opened Claude Code, then Claude.");
        assert_eq!(
            spell("Hello, what's up? That clause is in the cloud."),
            "Hello, what's up? That clause is in the cloud."
        );
    }

    #[test]
    fn reads_the_list() {
        let list = parse_words("# notes: skipped\n\n  PostHog :post  hoc,, post hawk \nAI\n: lost");
        let word = |spelling: &str, heard: &[&str]| Word {
            spelling: spelling.into(),
            sounds_like: heard.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(list, [word("PostHog", &["post hoc", "post hawk"]), word("AI", &[])]);
        assert_eq!(
            hints(&list),
            ["post hoc", "Post hoc", "post hawk", "Post hawk", "PostHog"],
            "nothing as short as AI"
        );
    }

    #[test]
    fn a_bangla_or_hindi_word_is_respelled_only_when_heard_exactly() {
        let words = parse_words("करेंगे\nপারবেন");
        assert_eq!(spell_words("वे कल करेंगी", &words), "वे कल करेंगी");
        assert_eq!(spell_words("সে পারবে না", &words), "সে পারবে না");
    }

    #[test]
    fn hinglish_and_banglish_keep_their_everyday_words_as_written() {
        for said in
            ["yeh sahi hai", "kaam ho gaya, usne diya tha", "kya hua, mai aa raha hoon", "jana hai ke nahi", "ami suno"]
        {
            assert_eq!(spell_words(said, built_in()), said);
        }
    }

    #[test]
    fn an_everyday_word_starts_a_sentence_with_a_capital() {
        check("Bhai, thanks Bhai. Bhai!", &["bhai"], "Bhai, thanks bhai. Bhai!");
        check("Baai, hello", &["bhai: baai"], "Bhai, hello");
        check("iPhone", &["iPhone"], "iPhone");
    }

    #[test]
    fn the_built_in_vocabulary_is_exact() {
        let known = parse_words("PostHog: post hog\nHasan\nNext.js: next js");
        let spell = |text: &str| spell_known(text, &known);
        assert_eq!(spell("ask post hog, then posthog"), "ask PostHog, then PostHog");
        assert_eq!(spell("hasan has an idea"), "Hasan has an idea");
        assert_eq!(spell("the next js app, and the next jsx"), "the Next.js app, and the next jsx");
        assert_eq!(spell("post hoc"), "post hoc", "never one letter off");
        assert_eq!(
            spell("in ~/.posthog and --posthog, POSTHOG_KEY, me@posthog.com"),
            "in ~/.posthog and --posthog, POSTHOG_KEY, me@posthog.com"
        );
        assert_eq!(spell("HASAN said posthog."), "HASAN said PostHog.");
        assert_eq!(spell("the next-js thing"), "the next-js thing");
        assert_eq!(spell("Hasan has an idea, ask has an"), "Hasan has an idea, ask has an");
    }

    #[test]
    fn the_built_in_vocabulary_is_read() {
        assert!(built_in().iter().any(|word| word.spelling == "PostHog"));
        assert!(built_in_hints().iter().all(|hint| !hint.starts_with('#')));
        assert_eq!(spell_words("Hey, what's up? Send it on whats app.", &[]), "Hey, what's up? Send it on WhatsApp.");
    }

    #[test]
    fn works_on_bangla_words() {
        check("আমি ঢাকা য় থাকি", &["ঢাকায়"], "আমি ঢাকায় থাকি");
        // "মা" is a whole word here, and only the start of one in "মাঠ"
        check("মা মাঠ", &["মা"], "মা মাঠ");
    }
}
