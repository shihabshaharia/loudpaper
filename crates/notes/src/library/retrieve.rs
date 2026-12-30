// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/library/retrieve.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests follow app/test/libraryRetrieve.test.ts.

//! What to answer from, for a question across meetings: dates and people (and a scope, a folder) narrow the
//! meetings; then the question's words rank the meetings' chunks. A "find" question gets the best chunks; an
//! "across" one a part of each matching meeting; an "overview" one (how a meeting went) the few best meetings, each
//! with its best chunks.
//!
//! Yogurt ranks by words (SQLite's full-text index, BM25) and by meaning (an embedding model), fused. Here it is words
//! alone, BM25 over the chunks with a light stemmer, so no second model is needed; Yogurt answers the same way until
//! its embedding model is in. What the person typed during a meeting is searched as chunks of its own, and so is the
//! meeting's summary; summaries say the gist in few words, so they'd outrank the transcript they come from, and are
//! held back to a few (see [`SUMMARY_CHUNKS`]). Where Yogurt gives a meeting's notes, this gives its best chunks.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::chunks::{Chunk, Part, chunk_summary, chunk_transcript, chunk_typed};
use super::filters::{Filters, has_word, parse_filters};
use super::kind::{Kind, question_kind};
use crate::day::Day;
use crate::meeting::Meeting;

/// chunks given to the model for a "find" question
pub const FIND_CHUNKS: usize = 12;
/// meetings given for an "across" question (newest first when dated, best first otherwise)
pub const ACROSS_MEETINGS: usize = 12;
const UNDATED_MEETINGS: usize = 8;
/// each meeting's chunks for an "across" question, where Yogurt gives its notes
const ACROSS_CHUNKS: usize = 2;
/// meetings given for an "overview" question (how one went), best first, each with its best chunks
pub const OVERVIEW_MEETINGS: usize = 3;
const OVERVIEW_CHUNKS: usize = 4;
/// Summary chunks that keep their place among the best matches, one a meeting at most: the rest wait behind every
/// other match, so summaries never crowd out what was said and typed. A "find" question gives at most this many when
/// there are enough other matches.
pub const SUMMARY_CHUNKS: usize = 3;

/// A part the answer can use and cite: a chunk of a meeting's transcript, at_ms where it starts, or of what the person
/// typed or of the meeting's summary, with no time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub title: String,
    pub day: Option<Day>,
    /// Where it starts in the meeting: only for what was said.
    pub at_ms: Option<u64>,
    pub part: Part,
    pub text: String,
}

#[derive(Debug)]
pub struct Retrieved {
    pub kind: Kind,
    pub filters: Filters,
    pub items: Vec<Item>,
}

/// words that say nothing about what to find
const STOP: &str = "what when where which while who whom whose why how did does doing done the and for about say said \
says tell told was were are is that this these those with from have has had having our ours my mine you your yours \
they them their there here been being will would could should can may might any all some also into just like then \
than out get got its his her hers she him one two from please give show list want need know meeting meetings call \
calls talk talked talking mention mentioned think thought anything something everything really very much many more \
most other others same such only own over under again further once did not yes went going goes gone felt feel";

/// A word cut to its stem, so "decided" finds "decide" and "seats" finds "seat". Yogurt's index matches whole words.
pub fn stem(word: &str) -> String {
    let mut w = word.trim_end_matches("'s").trim_end_matches('\'').to_string();
    for (suffix, min) in [("ing", 6), ("ed", 5), ("es", 5), ("s", 4)] {
        if w.len() >= min && w.ends_with(suffix) && !w.ends_with("ss") {
            w.truncate(w.len() - suffix.len());
            break;
        }
    }
    if w.len() > 3 && w.ends_with('e') {
        w.pop();
    }
    w
}

/// The words of a question worth searching for, as stems, each once.
pub fn words_of(q: &str) -> Vec<String> {
    let stop: HashSet<&str> = STOP.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    for w in q.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if w.chars().count() > 2 && !stop.contains(w) {
            let s = stem(w);
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// Every word of a text as stems, stop words too (a question never asks for those).
fn terms(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(stem).collect()
}

/// The meetings' chunks, each with its words counted, for BM25.
pub struct Index {
    /// (meeting, chunk, its words and how often, its length in words)
    chunks: Vec<(usize, Chunk, HashMap<String, usize>, usize)>,
    /// chunks holding each word
    df: HashMap<String, usize>,
    average: f64,
}

impl Index {
    pub fn new(meetings: &[Meeting]) -> Self {
        let mut chunks = Vec::new();
        let mut df: HashMap<String, usize> = HashMap::new();
        for (m, meeting) in meetings.iter().enumerate() {
            // what they typed first: with nothing better to go by, it's what they found worth keeping; then the gist
            let summary = meeting.summary.as_deref().map(chunk_summary).unwrap_or_default();
            let parts = chunk_typed(&meeting.typed).into_iter().chain(summary).chain(chunk_transcript(&meeting.lines));
            for chunk in parts {
                let words = terms(&chunk.text);
                let mut tf: HashMap<String, usize> = HashMap::new();
                for w in &words {
                    *tf.entry(w.clone()).or_default() += 1;
                }
                for w in tf.keys() {
                    *df.entry(w.clone()).or_default() += 1;
                }
                chunks.push((m, chunk, tf, words.len()));
            }
        }
        let average = chunks.iter().map(|c| c.3 as f64).sum::<f64>() / chunks.len().max(1) as f64;
        Self { chunks, df, average }
    }

    /// Chunks holding any of the words, best match first (BM25), only in the meetings `within` when given.
    pub fn hits(&self, words: &[String], within: Option<&HashSet<usize>>) -> Vec<usize> {
        let n = self.chunks.len() as f64;
        let (k1, b) = (1.2, 0.75);
        let mut scored: Vec<(usize, f64)> = self
            .chunks
            .iter()
            .enumerate()
            .filter(|(_, c)| within.is_none_or(|w| w.contains(&c.0)))
            .filter_map(|(i, (_, _, tf, len))| {
                let score: f64 = words
                    .iter()
                    .filter_map(|w| {
                        let f = *tf.get(w)? as f64;
                        let df = self.df[w] as f64;
                        let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
                        Some(idf * f * (k1 + 1.0) / (f + k1 * (1.0 - b + b * *len as f64 / self.average)))
                    })
                    .sum();
                (score > 0.0).then_some((i, score))
            })
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        scored.into_iter().map(|(i, _)| i).collect()
    }

    /// A meeting's chunks in order, with only the first of its summary's.
    fn chunks_of(&self, meeting: usize) -> impl Iterator<Item = usize> + '_ {
        let mut summary = false;
        self.chunks
            .iter()
            .enumerate()
            .filter(move |c| {
                c.1.0 == meeting && (c.1.1.part != Part::Summary || !std::mem::replace(&mut summary, true))
            })
            .map(|c| c.0)
    }

    /// The matches in the same order, but summary chunks past [`SUMMARY_CHUNKS`], or past one a meeting, after all
    /// the others.
    fn summaries_held_back(&self, ranked: Vec<usize>) -> Vec<usize> {
        let (mut kept, mut later, mut meetings) = (Vec::new(), Vec::new(), HashSet::new());
        for c in ranked {
            let (m, chunk, _, _) = &self.chunks[c];
            if chunk.part != Part::Summary || (meetings.len() < SUMMARY_CHUNKS && meetings.insert(*m)) {
                kept.push(c);
            } else {
                later.push(c);
            }
        }
        kept.extend(later);
        kept
    }
}

/// A name in the question narrows the search only when every other word asked about that the meetings hold is in
/// the narrowed meetings too: read wrongly, it then can't hide the meeting with the answer. said: the names that
/// matched, whose own words don't count.
pub fn narrows(index: &Index, said: &[String], rest: &str, within: &HashSet<usize>) -> bool {
    let own: HashSet<String> = said.iter().flat_map(|s| words_of(s)).collect();
    words_of(rest).into_iter().filter(|w| !own.contains(w)).all(|w| {
        let word = [w];
        index.hits(&word, None).is_empty() || !index.hits(&word, Some(within)).is_empty()
    })
}

/// Labels the app gives voices, which are not anyone's name.
fn is_label(who: &str) -> bool {
    matches!(who, "You" | "Them" | "Audio")
        || who.strip_prefix("Speaker ").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
}

/// meetings: the ones to search, newest first. scoped: they are a folder the person chose, not all of them.
pub fn retrieve(all: &[Meeting], question: &str, today: Day, scoped: bool) -> Retrieved {
    let index = Index::new(all);
    let mut meetings: Vec<usize> = (0..all.len()).collect();
    let names: Vec<String> = {
        let mut names: Vec<String> = Vec::new();
        for m in all {
            for who in m.speakers() {
                if !is_label(who) && !names.iter().any(|n| n == who) {
                    names.push(who.to_string());
                }
            }
        }
        names
    };
    let mut filters = parse_filters(question, today, &names);
    if let (Some(from), Some(to)) = (filters.from, filters.to) {
        meetings.retain(|&m| all[m].day.is_some_and(|d| from <= d && d < to));
    }
    if !filters.people.is_empty() {
        let has = |m: usize, p: &String| all[m].speakers().contains(&p.as_str()) || has_word(&all[m].title, p, true);
        // all the people named; any of them when no meeting has them all
        let every: Vec<usize> =
            meetings.iter().copied().filter(|&m| filters.people.iter().all(|p| has(m, p))).collect();
        let theirs = if every.is_empty() {
            meetings.iter().copied().filter(|&m| filters.people.iter().any(|p| has(m, p))).collect()
        } else {
            every
        };
        if narrows(&index, &filters.people, &filters.rest, &theirs.iter().copied().collect()) {
            meetings = theirs;
        } else {
            filters.people.clear();
        }
    }
    let narrowed = scoped || filters.from.is_some() || !filters.people.is_empty();
    let mut kind = question_kind(question, &filters);
    // how "it" went needs to know which meeting: with nothing narrowing them, search like any question
    if kind == Kind::Overview && !narrowed {
        kind = Kind::Find;
    }
    if meetings.is_empty() {
        return Retrieved { kind, filters, items: Vec::new() };
    }

    let within: HashSet<usize> = meetings.iter().copied().collect();
    let words = words_of(&filters.rest);
    let found = index.hits(&words, Some(&within));
    let mut ranked = found.clone();
    // questions about a speaker: their own words first
    if !filters.people.is_empty() {
        let theirs = |&c: &usize| index.chunks[c].1.speakers.iter().any(|s| filters.people.contains(s));
        let (mine, rest): (Vec<usize>, Vec<usize>) = ranked.into_iter().partition(theirs);
        ranked = mine.into_iter().chain(rest).collect();
    }
    ranked = index.summaries_held_back(ranked);
    // narrowed to a few meetings and nothing matched the words: what was said in them
    if ranked.is_empty() && narrowed {
        ranked = meetings.iter().take(FIND_CHUNKS).flat_map(|&m| index.chunks_of(m)).take(FIND_CHUNKS).collect();
    }

    let item = |c: usize| {
        let (m, chunk, _, _) = &index.chunks[c];
        let meeting = &all[*m];
        Item {
            path: meeting.path.clone(),
            title: meeting.title.clone(),
            day: meeting.day,
            at_ms: (chunk.part == Part::Said).then_some(chunk.start_ms),
            part: chunk.part,
            text: chunk.text.clone(),
        }
    };
    let best_of = |m: usize, n: usize| -> Vec<usize> {
        let best: Vec<usize> = ranked.iter().copied().filter(|&c| index.chunks[c].0 == m).collect();
        best.iter().copied().chain(index.chunks_of(m).filter(|c| !best.contains(c))).take(n).collect()
    };
    let unique = |order: Vec<usize>| -> Vec<usize> {
        let mut seen = HashSet::new();
        order.into_iter().filter(|m| seen.insert(*m)).collect()
    };
    let items = match kind {
        Kind::Find => ranked.iter().take(FIND_CHUNKS).map(|&c| item(c)).collect(),
        Kind::Overview => {
            // a judgement of the whole meeting: its best moments, and how the rest of it went
            let order = unique(ranked.iter().map(|&c| index.chunks[c].0).chain(meetings.iter().copied()).collect());
            order.into_iter().take(OVERVIEW_MEETINGS).flat_map(|m| best_of(m, OVERVIEW_CHUNKS)).map(item).collect()
        }
        Kind::Across => {
            // dated or narrowed, every matching meeting newest first; otherwise the best matches, or the latest
            let order: Vec<usize> = if narrowed {
                meetings.iter().copied().take(ACROSS_MEETINGS).collect()
            } else if found.is_empty() {
                meetings.iter().copied().take(UNDATED_MEETINGS).collect()
            } else {
                let order = ranked.iter().map(|&c| index.chunks[c].0).chain(meetings.iter().copied()).collect();
                unique(order).into_iter().take(UNDATED_MEETINGS).collect()
            };
            order.into_iter().flat_map(|m| best_of(m, ACROSS_CHUNKS)).map(item).collect()
        }
    };
    Retrieved { kind, filters, items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::Said;

    fn today() -> Day {
        Day::from_civil(2026, 11, 4).unwrap()
    }
    fn meeting(name: &str, days_ago: i64, lines: &[(&str, &str)]) -> Meeting {
        let lines = lines
            .iter()
            .enumerate()
            .map(|(i, (who, text))| Said { who: who.to_string(), at_ms: i as u64 * 60_000, text: text.to_string() })
            .collect();
        Meeting {
            path: PathBuf::from(format!("{name}.md")),
            title: name.into(),
            day: Some(today().plus(-days_ago)),
            minute: None,
            lines,
            typed: vec![],
            summary: None,
            one_side: false,
            invited: Vec::new(),
            call: Default::default(),
        }
    }
    fn library() -> Vec<Meeting> {
        vec![
            meeting("standup", 0, &[("You", "Morning all."), ("Speaker 2", "The deploy failed twice yesterday.")]),
            meeting(
                "pricing",
                1,
                &[("You", "Let's talk money."), ("Tarun Shah", "We decided on twenty dollars a seat for Zentrik.")],
            ),
            meeting("launch", 9, &[("You", "When do we ship?"), ("Ann Lee", "The launch is on Tuesday the 14th.")]),
            meeting("old pricing", 40, &[("Tarun Shah", "Pricing stays at eighteen dollars until spring.")]),
        ]
    }
    fn paths(r: &Retrieved) -> Vec<String> {
        r.items.iter().map(|i| i.path.display().to_string()).collect()
    }

    #[test]
    fn by_words_names_numbers_and_exact_terms_find_the_line_with_where_it_was_said() {
        let r = retrieve(&library(), "What price did we decide for Zentrik?", today(), false);
        assert_eq!(r.kind, Kind::Find);
        assert_eq!(paths(&r)[0], "pricing.md");
        assert_eq!(r.items[0].at_ms, Some(0));
        assert!(r.items[0].text.contains("Tarun Shah: We decided on twenty dollars a seat for Zentrik."));
        // a stem finds the word in another form
        assert_eq!(paths(&retrieve(&library(), "deploys failing", today(), false))[0], "standup.md");
    }

    #[test]
    fn what_the_person_typed_is_found_too_and_has_no_time() {
        let mut all = library();
        all[2].typed = vec!["invoice goes to Noor".into(), "ask about the logo".into()];
        let r = retrieve(&all, "Who gets the invoice?", today(), false);
        assert_eq!((paths(&r), r.items[0].at_ms), (vec!["launch.md".to_string()], None));
        assert_eq!(r.items[0].text, "- invoice goes to Noor\n- ask about the logo");
    }

    #[test]
    fn dates_and_people_narrow_the_meetings_first() {
        let r = retrieve(&library(), "what did Tarun say about Zentrik yesterday?", today(), false);
        assert_eq!(r.filters.people, ["Tarun Shah"]);
        assert_eq!(paths(&r), ["pricing.md"]);
        let r = retrieve(&library(), "pricing in the past 3 days", today(), false);
        assert!(paths(&r).iter().all(|p| p != "old pricing.md"));
    }

    #[test]
    fn a_name_only_narrows_when_what_else_was_asked_is_said_in_that_persons_meetings() {
        // the launch is only in Ann's meeting, not Tarun's: Tarun is not taken to narrow it
        let r = retrieve(&library(), "Tarun, when is the launch?", today(), false);
        assert!(r.filters.people.is_empty());
        assert_eq!(paths(&r)[0], "launch.md");
    }

    #[test]
    fn within_the_meetings_given_never_outside_them() {
        let folder: Vec<Meeting> = library().into_iter().filter(|m| m.title != "pricing").collect();
        let r = retrieve(&folder, "What price for Zentrik?", today(), true);
        assert!(paths(&r).iter().all(|p| p != "pricing.md"));
        // nothing said there matches: what was said in them, rather than nothing
        assert!(!retrieve(&folder, "Zentrik", today(), true).items.is_empty());
    }

    #[test]
    fn with_nothing_matched_and_nothing_narrowing_it_there_is_nothing_to_answer_from() {
        assert!(retrieve(&library(), "What about the Lisbon office move?", today(), false).items.is_empty());
    }

    #[test]
    fn across_meetings_with_a_date_gives_each_matching_meeting_newest_first() {
        let r = retrieve(&library(), "what did we decide this week?", today(), false);
        assert_eq!(r.kind, Kind::Across);
        let mut seen = paths(&r);
        seen.dedup();
        assert_eq!(seen, ["standup.md", "pricing.md"]);
    }

    #[test]
    fn how_a_meeting_named_by_who_was_on_it_went_gives_a_few_meetings_at_most_best_first() {
        let r = retrieve(&library(), "how did the call with Ann go?", today(), false);
        assert_eq!(r.kind, Kind::Overview);
        assert_eq!(paths(&r), ["launch.md"]);
        // with nothing to narrow it, it is a search like any other
        assert_eq!(retrieve(&library(), "how did the pricing go?", today(), false).kind, Kind::Find);
    }

    #[test]
    fn a_library_of_a_thousand_meetings_is_searched_quickly() {
        let words = ["budget", "hiring", "roadmap", "pricing", "launch", "support", "design", "sales"];
        let many: Vec<Meeting> = (0..1_000)
            .map(|i| {
                let lines: Vec<(String, String)> = (0..40)
                    .map(|j| {
                        ("You".to_string(), format!("{} item {i} {j} and some more ordinary words", words[(i + j) % 8]))
                    })
                    .collect();
                let lines: Vec<(&str, &str)> = lines.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                meeting(&format!("m{i}"), i as i64 % 60, &lines)
            })
            .collect();
        let t = std::time::Instant::now();
        let r = retrieve(&many, "what about the hiring budget?", today(), false);
        assert!(!r.items.is_empty());
        assert!(t.elapsed().as_millis() < 2_000, "{:?}", t.elapsed());
    }

    fn summarised(mut m: Meeting, summary: &str) -> Meeting {
        m.summary = Some(summary.into());
        m
    }

    #[test]
    fn an_answer_only_in_a_summary_finds_that_meeting_as_its_summary() {
        let mut all = library();
        all.push(summarised(
            meeting("design review", 2, &[("Mira", "Let's look at the form."), ("Ravi", "Sure.")]),
            "## Booking page\n- Ravi owns the checkout redesign\n## Next steps\n- **Mira:** send the mockups",
        ));
        let r = retrieve(&all, "Who owns the checkout redesign?", today(), false);
        assert_eq!(paths(&r), ["design review.md"]);
        assert_eq!((r.items[0].part, r.items[0].at_ms), (Part::Summary, None));
        assert!(r.items[0].text.starts_with("## Booking page\n- Ravi owns the checkout redesign"));
    }

    #[test]
    fn summaries_never_crowd_out_what_was_said() {
        // every meeting says "booking page" in its summary and its transcript: the summaries would win on words alone
        let all: Vec<Meeting> = (0..12)
            .map(|i| {
                let said = format!("The booking page needs work, item {i}, and some ordinary words besides.");
                let m = meeting(&format!("m{i}"), i, &[("Mira", &said), ("Ravi", "Agreed, later.")]);
                summarised(m, &format!("## Booking page\n- Booking page {i}"))
            })
            .collect();
        let r = retrieve(&all, "booking page", today(), false);
        assert_eq!(r.kind, Kind::Find);
        assert_eq!(r.items.len(), FIND_CHUNKS);
        let summaries = r.items.iter().filter(|i| i.part == Part::Summary).count();
        assert_eq!(summaries, SUMMARY_CHUNKS);
        assert_eq!(r.items.iter().filter(|i| i.part == Part::Said).count(), FIND_CHUNKS - SUMMARY_CHUNKS);
        // with few other matches, held-back summaries still fill the room
        let r = retrieve(&all[..2], "booking page", today(), false);
        assert_eq!(r.items.iter().filter(|i| i.part == Part::Summary).count(), 2);
    }

    #[test]
    fn across_meetings_a_summary_is_at_most_one_of_each_meetings_parts() {
        let long: String = (0..400).map(|i| format!("pricing{i} ")).collect();
        let mut all = library();
        all[1] = summarised(all[1].clone(), &format!("## Pricing\n- {long}\n## Seats\n- {long}"));
        let r = retrieve(&all, "what did we decide this week?", today(), false);
        assert_eq!(r.kind, Kind::Across);
        let of = |p: Part| r.items.iter().filter(|i| i.path == all[1].path && i.part == p).count();
        assert_eq!((of(Part::Summary), of(Part::Said)), (1, 1));
        // what the person typed comes before the summary when there's room for one more
        all[1].typed = vec!["seats to Ravi".into()];
        let r = retrieve(&all, "what did we decide this week?", today(), false);
        let of = |p: Part| r.items.iter().filter(|i| i.path == all[1].path && i.part == p).count();
        assert_eq!((of(Part::Summary), of(Part::Said), of(Part::Typed)), (0, 1, 1));
    }
}
