// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/library/kind.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/libraryFilters.test.ts.

//! What a question across meetings wants, by simple rules:
//! - find: where or what someone said: the best chunks of transcript;
//! - across: something gathered over many meetings (to-dos, decisions, a recap): a part of each matching meeting;
//! - overview: how a meeting went, or what to make of it: a judgement of the whole meeting, so its best moments, not
//!   loose pieces (retrieve treats it as find when nothing narrows the meetings).

use std::sync::LazyLock;

use regex::Regex;

use super::filters::Filters;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Find,
    Across,
    Overview,
}

fn re(s: &str) -> Regex {
    Regex::new(s).unwrap()
}

static GATHER: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b(?:action items?|to-?dos?|tasks|next steps|follow[- ]?ups?|decisions?|takeaways?)\b"));
static ALL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:all|every|each|across|any)\b"));
static MINE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(?:my|our)\s+(?:open\s+)?(?:action items?|to-?dos?|tasks|next steps|follow[- ]?ups?)\b")
});
static DECIDED: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\bwhat\s+(?:did|have|has)\s+(?:we|they|i|the team)\s+(?:decide|decided|agree|agreed)\b"));
static RECAP: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b(?:summari[sz]e|sum up|recap|overview|catch me up|what happened)\b"));
// "what was standup about?": a meeting's subject. One or two words before "about", and not someone's feelings or
// words ("what was Tarun worried about?"), so those and longer ones stay a find. Yogurt's lookahead is checked by hand.
static ABOUT: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\bwhat\s+(?:was|were)\s+(?:(?:the|my|our|today'?s|this|that)\s+)?(?:\p{L}[\p{L}\p{N}'-]*\s+)?(\p{L}[\p{L}\p{N}'-]*)\s+about\b",
    )
});
const FEELING: [&str; 25] = [
    "worried",
    "concerned",
    "upset",
    "unsure",
    "sure",
    "excited",
    "nervous",
    "happy",
    "unhappy",
    "mad",
    "angry",
    "curious",
    "confused",
    "talking",
    "talked",
    "saying",
    "said",
    "asking",
    "asked",
    "complaining",
    "thinking",
    "joking",
    "arguing",
    "mentioning",
    "mentioned",
];
static WENT: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\bhow\s+(?:did|do|does)\b.*\b(?:go|went)\b|\bhow\s+(?:was|were)\b|\bwhat\s+(?:did|do)\s+\p{L}+\s+(?:think|make)\s+of\b|\b(?:vibe|impression|gist)s?\b",
    )
});
static MEETINGS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bmeetings\b"));

fn about(question: &str) -> bool {
    ABOUT.captures_iter(question).any(|c| !FEELING.contains(&c[1].to_lowercase().as_str()))
}

pub fn question_kind(question: &str, f: &Filters) -> Kind {
    let dated = f.from.is_some();
    if MINE.is_match(question) || DECIDED.is_match(question) {
        return Kind::Across;
    }
    if GATHER.is_match(question) && (ALL.is_match(question) || dated) {
        return Kind::Across;
    }
    let judged = RECAP.is_match(question) || WENT.is_match(question) || about(question);
    if judged && (dated || MEETINGS.is_match(question)) {
        return Kind::Across;
    }
    if judged {
        return Kind::Overview;
    }
    Kind::Find
}

#[cfg(test)]
mod tests {
    use super::super::filters::parse_filters;
    use super::*;
    use crate::day::Day;

    fn k(q: &str) -> Kind {
        let names: Vec<String> = ["Tarun Shah", "Bo Park"].iter().map(|s| s.to_string()).collect();
        question_kind(q, &parse_filters(q, Day::from_civil(2026, 11, 4).unwrap(), &names))
    }

    #[test]
    fn finding_what_was_said_is_find() {
        assert_eq!(k("what did Tarun say about pricing?"), Kind::Find);
        assert_eq!(k("when is the launch?"), Kind::Find);
        assert_eq!(k("who mentioned the contractor"), Kind::Find);
    }

    #[test]
    fn gathering_across_meetings_is_across() {
        assert_eq!(k("my to-dos this week"), Kind::Across);
        assert_eq!(k("all my action items this month"), Kind::Across);
        assert_eq!(k("what did we decide last week?"), Kind::Across);
        assert_eq!(k("Summarize my meetings from yesterday"), Kind::Across);
        assert_eq!(k("what are my next steps?"), Kind::Across);
        assert_eq!(k("recap of this week"), Kind::Across);
        // what a meeting was about comes from more than loose lines of transcript
        assert_eq!(k("what was standup about today?"), Kind::Across);
        assert_eq!(k("what was today's standup about"), Kind::Across);
    }

    #[test]
    fn what_one_meeting_was_about_is_overview_and_what_was_said_about_something_stays_find() {
        assert_eq!(k("what was the design review about?"), Kind::Overview);
        assert_eq!(k("What was standup about?"), Kind::Overview);
        assert_eq!(k("what was the price they talked about?"), Kind::Find);
        assert_eq!(k("what was Tarun worried about?"), Kind::Find);
    }

    #[test]
    fn how_a_meeting_went_or_what_to_make_of_it_is_overview() {
        assert_eq!(k("how did the call with Tarun go?"), Kind::Overview);
        assert_eq!(k("how was the call?"), Kind::Overview);
        assert_eq!(k("what happened in the call with Bo?"), Kind::Overview);
        assert_eq!(k("that's the call! how did you think it went?"), Kind::Overview);
        assert_eq!(k("what did you think of it?"), Kind::Overview);
        // a capital May is a person, not the month
        let q = "how did the call with May go?";
        let names = ["May Lin".to_string()];
        assert_eq!(question_kind(q, &parse_filters(q, Day::from_civil(2026, 11, 4).unwrap(), &names)), Kind::Overview);
        // many meetings at once still gather their parts
        assert_eq!(k("how did my meetings go this week?"), Kind::Across);
    }
}
