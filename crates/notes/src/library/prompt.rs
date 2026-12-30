// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/library/prompt.ts, app/src/main/askAbout.ts and the citation tidying in
// app/src/shared/citations.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt). Its tests are ported from
// app/test/libraryPrompt.test.ts and askAbout.test.ts.

//! The prompt for a question across meetings, and the numbered parts its answer cites. It starts with the same
//! instructions every time, byte for byte, so the model keeps them read from one question to the next and only reads
//! the parts and question that follow. Prompts go to the model and are never translated.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::chunks::Part;
use super::retrieve::Item;
use crate::day::Day;
use crate::summary::people_rule;

/// Who Ask is, for both Asks (one meeting, many). Without it "what can you do" got "the transcript does not say".
pub const ABOUT_ASK: &str = "About you: you are Ask, in Loudpaper, a private dictation and meeting notes app that runs \
entirely on this computer. You answer questions about the person's meetings (transcripts, notes, summaries) and cite \
them. You can't join calls, browse the web or change settings. Asked about yourself or what you can do, answer briefly \
from this, not from the meetings.";

pub static LIBRARY_HEAD: LazyLock<String> = LazyLock::new(|| {
    [
        ABOUT_ASK.to_string(),
        String::new(),
        "You answer questions about the person's own meetings. After these instructions come parts of their meetings \
         that were found for the question, grouped by meeting, each part numbered like [1]: pieces of transcripts, \
         a meeting's summary (written from its transcript earlier), or what the person typed during a meeting \
         themselves. A summary can be cited like any other part; when a transcript part says more, prefer it. In a \
         transcript each line starts with who said it: \"You\" is the person \
         asking, a name is someone on the call, and \"Them\" is the other side of the call when no name is known."
            .into(),
        String::new(),
        "How to answer:".into(),
        "- Answer in the language the question is written in.".into(),
        "- Use only what is in these parts of their meetings. Never make anything up.".into(),
        "- Talk about them the way a colleague would: \"your notes\", or a meeting by its name. Never \"the provided\" \
         anything."
            .into(),
        "- Asked how something went or what someone thought, give your judgement from what was said: the tone, the \
         outcome, what was agreed, any concerns. Cite what it rests on."
            .into(),
        "- Only when nothing in them is about the question, say so in one sentence that names what you looked for, \
         with no numbers, like \"I couldn't find anything about the venue booking in your meetings.\""
            .into(),
        "- After each fact, put the number of the part it came from in square brackets, like [2]. Use only the \
         numbers given."
            .into(),
        "- Be brief and direct: a sentence or two, or short \"- \" bullets for a list. **Bold** only the key facts. \
         No headings, no introduction, no closing line."
            .into(),
        people_rule().replace("the person these notes are for", "the person asking"),
        "- When asked to write something (an email, a message, a summary), write it in full, ready to use.".into(),
        String::new(),
        "<meetings>".into(),
        String::new(),
    ]
    .join("\n")
});

pub fn meeting_label(i: &Item) -> String {
    let title = if i.title.is_empty() { "Untitled" } else { &i.title };
    match i.day {
        Some(day) => format!("Meeting: {title} · {day}"),
        None => format!("Meeting: {title}"),
    }
}

pub fn source_label(i: &Item, n: usize) -> String {
    match (i.part, i.at_ms) {
        (Part::Summary, _) => format!("[{n}] the meeting's summary"),
        (Part::Said, Some(ms)) => format!("[{n}] {} into the meeting", clock(ms)),
        _ => format!("[{n}] what \"You\" typed during the meeting"),
    }
}

/// Meeting time as m:ss, or h:mm:ss past the first hour.
fn clock(ms: u64) -> String {
    let s = ms / 1_000;
    let (h, m, s) = (s / 3_600, s % 3_600 / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The parts meeting by meeting (best meeting first; its summary, what was typed, then what was said in the order it
/// was said), so the model sees meetings, not loose pieces: five parts of one call are one call when it counts or
/// cites them.
pub fn by_meeting(items: Vec<Item>) -> Vec<Item> {
    let mut groups: Vec<Vec<Item>> = Vec::new();
    for it in items {
        match groups.iter_mut().find(|g| g[0].path == it.path) {
            Some(g) => g.push(it),
            None => groups.push(vec![it]),
        }
    }
    for g in &mut groups {
        g.sort_by_key(|i| match (i.part, i.at_ms) {
            (Part::Summary, _) => -2,
            (Part::Said, Some(ms)) => ms as i64,
            _ => -1,
        });
    }
    groups.into_iter().flatten().collect()
}

/// each meeting's heading, then its numbered parts
fn sources_text(items: &[Item]) -> String {
    let meetings = items.iter().map(|i| &i.path).collect::<HashSet<_>>().len();
    let parts: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(k, it)| {
            let head =
                if k == 0 || items[k - 1].path != it.path { format!("{}\n", meeting_label(it)) } else { String::new() };
            format!("{head}{}\n{}", source_label(it, k + 1), it.text)
        })
        .collect();
    format!(
        "These come from {meetings} {}.\n\n{}",
        if meetings == 1 { "meeting" } else { "meetings" },
        parts.join("\n\n")
    )
}

/// One [1] or [1, 2].
static CITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d+(?:\s*,\s*\d+)*)\]").unwrap());
/// Citations side by side ("[1][2] [3]"), or listed ("[1], [2] and [3]"): read as one.
static RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\d+(?:\s*,\s*\d+)*\](?:\s*(?:,|;|&|and)?\s*\[\d+(?:\s*,\s*\d+)*\])*").unwrap());
static SPACE_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" +([.,;:!?])").unwrap());
static TRAILING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m) +$").unwrap());
static DOUBLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" {2,}").unwrap());
/// With this many meetings or more found, a citation naming most of them is a pile, not a source.
const PILE_FROM: usize = 4;

fn numbers(run: &str) -> Vec<usize> {
    CITE.captures_iter(run)
        .flat_map(|c| c[1].split(',').filter_map(|x| x.trim().parse().ok()).collect::<Vec<_>>())
        .collect()
}

/// The part numbers an answer cites, in order, each once.
pub fn cited_in(answer: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for n in numbers(answer) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// The answer with each run of citations as one: numbers never given out dropped (a small model sometimes makes one
/// up), a meeting cited once however many of its parts were, and a pile naming most of the meetings dropped (a small
/// model cites everything it was given, even when it says nothing there answers).
pub fn tidy_citations(answer: &str, items: &[Item]) -> String {
    let meetings = items.iter().map(|i| &i.path).collect::<HashSet<_>>().len();
    let out = RUN.replace_all(answer, |c: &regex::Captures| {
        let mut seen = HashSet::new();
        let kept: Vec<String> = numbers(&c[0])
            .into_iter()
            .filter(|n| n.checked_sub(1).and_then(|i| items.get(i)).is_some_and(|it| seen.insert(&it.path)))
            .map(|n| n.to_string())
            .collect();
        if meetings >= PILE_FROM && seen.len() * 2 > meetings {
            return String::new();
        }
        if kept.is_empty() { String::new() } else { format!("[{}]", kept.join(", ")) }
    });
    let out = SPACE_MARK.replace_all(&out, "$1");
    let out = TRAILING.replace_all(&out, "");
    DOUBLE.replace_all(&out, " ").into_owned()
}

/// The answer without its citations.
pub fn uncited(answer: &str) -> String {
    let out = CITE.replace_all(answer, "");
    let out = SPACE_MARK.replace_all(&out, "$1");
    DOUBLE.replace_all(&out, " ").trim().to_string()
}

/// Earlier questions and their answers, oldest first.
pub type History = [(String, String)];

pub fn library_prompt(items: &[Item], question: &str, history: &History, today: Day) -> String {
    library_prompt_with(items, question, history, today, &[])
}

/// The same, told which names in the question none of the meetings searched say. Loudpaper's own addition: given parts
/// about another discount, the small model answered "What discount did Acme get?" with that one.
pub fn library_prompt_with(
    items: &[Item],
    question: &str,
    history: &History,
    today: Day,
    missing: &[String],
) -> String {
    let mut p = vec![
        format!(
            "{}{}",
            *LIBRARY_HEAD,
            if items.is_empty() { "No meetings matched this question.".into() } else { sources_text(items) }
        ),
        "</meetings>".into(),
        String::new(),
        format!("Today is {today}."),
    ];
    if !missing.is_empty() {
        let names = missing.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", ");
        p.push(format!(
            "Not said anywhere in the meetings searched: {names}. Anything about that is not in them: say so as above, \
             and never answer with something about another subject instead."
        ));
    }
    p.extend(["Answer the question below from these meetings, with the numbers of the parts like [1].".into()]);
    if !history.is_empty() {
        p.extend([String::new(), "Earlier in this chat:".into()]);
        for (q, a) in history {
            p.extend([
                "<asked>".into(),
                q.clone(),
                "</asked>".into(),
                "<answered>".into(),
                uncited(a),
                "</answered>".into(),
            ]);
        }
    }
    p.extend([String::new(), "<question>".into(), question.into(), "</question>".into()]);
    p.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn at() -> Day {
        Day::from_civil(2026, 11, 3).unwrap()
    }
    fn item(path: &str, title: &str, day: Day, at_ms: Option<u64>, text: &str) -> Item {
        let part = if at_ms.is_some() { Part::Said } else { Part::Typed };
        Item { path: PathBuf::from(path), title: title.into(), day: Some(day), at_ms, part, text: text.into() }
    }
    fn items() -> Vec<Item> {
        vec![
            item("a", "Pricing call", at(), Some(724_000), "Tarun Shah: Twenty dollars a seat."),
            item("b", "Weekly sync", at().plus(-9), None, "## Launch\n- Live on Tuesday."),
        ]
    }

    #[test]
    fn starts_with_the_same_instructions_every_time_then_the_numbered_parts_then_the_question() {
        let p = library_prompt(&items(), "What did Tarun say?", &[], at());
        assert!(p.starts_with(LIBRARY_HEAD.as_str()));
        let p2 = library_prompt(&[], "Other?", &[], at().plus(1));
        assert!(p2.starts_with(LIBRARY_HEAD.as_str()));
        let i = |x: &str| p.find(x).unwrap();
        assert!(i("Meeting: Pricing call") < i("[1] 12:04"));
        assert!(i("[1] 12:04") < i("Meeting: Weekly sync"));
        assert!(i("Meeting: Weekly sync") < i("[2] what \"You\" typed during the meeting"));
        assert!(p.contains("Tarun Shah: Twenty dollars a seat."));
        assert!(p.trim_end().ends_with("<question>\nWhat did Tarun say?\n</question>"));
        assert!(p.contains("Today is Tuesday, November 3, 2026."));
    }

    #[test]
    fn answers_with_a_judgement_and_says_the_meetings_lack_it_only_when_nothing_is_about_it() {
        assert!(LIBRARY_HEAD.contains("how something went or what someone thought"));
        assert!(LIBRARY_HEAD.contains("Only when nothing in them is about the question"));
        assert!(LIBRARY_HEAD.contains("I couldn't find anything about"));
        assert!(LIBRARY_HEAD.contains("Never make anything up."));
    }

    #[test]
    fn never_calls_the_meetings_sources() {
        let p = library_prompt(&items(), "Who is on my team?", &[("q".into(), "a [1]".into())], at());
        assert!(!p.to_lowercase().contains("source"));
        assert!(!library_prompt(&[], "q", &[], at()).to_lowercase().contains("source"));
        assert!(LIBRARY_HEAD.contains("\"your notes\""));
    }

    #[test]
    fn heads_each_meeting_with_its_title_and_day_and_labels_each_part_with_where_in_it() {
        assert_eq!(meeting_label(&items()[0]), "Meeting: Pricing call · Tuesday, November 3, 2026");
        assert_eq!(source_label(&items()[0], 1), "[1] 12:04 into the meeting");
        assert_eq!(source_label(&items()[1], 2), "[2] what \"You\" typed during the meeting");
    }

    #[test]
    fn lists_the_parts_of_one_meeting_under_one_heading_and_says_how_many_meetings_there_are() {
        let mut more = items();
        more.push(item("a", "Pricing call", at(), Some(100_000), "You: Hello."));
        let p = library_prompt(&by_meeting(more), "q", &[], at());
        assert_eq!(p.matches("\nMeeting: Pricing call").count(), 1);
        assert!(p.find("[1] 1:40").unwrap() < p.find("[2] 12:04").unwrap());
        assert!(p.find("[2] 12:04").unwrap() < p.find("Meeting: Weekly sync").unwrap());
        assert!(p.contains("These come from 2 meetings."));
        assert!(library_prompt(&items()[..1], "q", &[], at()).contains("These come from 1 meeting."));
    }

    #[test]
    fn groups_the_parts_by_meeting_best_meeting_first_each_meetings_parts_in_the_order_they_were_said() {
        let part = |ms: Option<u64>| if ms.is_some() { Part::Said } else { Part::Typed };
        let a = |ms: Option<u64>| Item { at_ms: ms, part: part(ms), ..items()[0].clone() };
        let b = |ms: Option<u64>| Item { at_ms: ms, part: part(ms), ..items()[1].clone() };
        let order: Vec<(String, Option<u64>)> =
            by_meeting(vec![a(Some(500)), b(Some(9)), a(Some(100)), b(None), a(Some(300))])
                .into_iter()
                .map(|i| (i.path.display().to_string(), i.at_ms))
                .collect();
        let want = [("a", Some(100)), ("a", Some(300)), ("a", Some(500)), ("b", None), ("b", Some(9))];
        assert_eq!(order, want.map(|(p, ms)| (p.to_string(), ms)));
    }

    #[test]
    fn says_plainly_when_nothing_was_found_and_carries_earlier_turns_without_their_citations() {
        let p = library_prompt(&[], "And then?", &[("Price?".into(), "Twenty dollars [1].".into())], at());
        assert!(p.contains("No meetings matched this question."));
        assert!(p.contains("<answered>\nTwenty dollars.\n</answered>"));
    }

    #[test]
    fn ask_knows_what_it_is_and_it_is_short() {
        assert!(ABOUT_ASK.len() <= 400 && ABOUT_ASK.contains("Loudpaper") && ABOUT_ASK.contains("on this computer"));
        assert!(ABOUT_ASK.contains("can't join calls, browse the web or change settings"));
        assert!(library_prompt(&[], "what can you do", &[], at()).contains(ABOUT_ASK));
    }

    #[test]
    fn citations_keep_one_part_a_meeting_drop_made_up_numbers_and_drop_a_pile() {
        let two = items();
        assert_eq!(cited_in("A [2] and B [1, 2] [2]."), [2, 1]);
        assert_eq!(tidy_citations("Twenty dollars [1][3].", &two), "Twenty dollars [1].");
        assert_eq!(tidy_citations("Nothing [7].", &two), "Nothing.");
        let four: Vec<Item> = ["a", "b", "c", "d"].iter().map(|p| item(p, "M", at(), Some(0), "x")).collect();
        assert_eq!(tidy_citations("I couldn't find it [1, 2, 3].", &four), "I couldn't find it.");
        assert_eq!(tidy_citations("It was **$24** [2].", &four), "It was **$24** [2].");
        assert_eq!(uncited("It was **$24** [2], then [1, 3]."), "It was **$24**, then.");
    }

    #[test]
    fn a_summary_is_labelled_as_one_and_comes_first_in_its_meeting() {
        let summary = Item {
            part: Part::Summary,
            at_ms: None,
            text: "## Booking page\n- Mira moves the form up".into(),
            ..items()[0].clone()
        };
        assert_eq!(source_label(&summary, 3), "[3] the meeting's summary");
        assert!(LIBRARY_HEAD.contains("a meeting's summary"));
        let p = library_prompt(&by_meeting(vec![items()[0].clone(), summary, items()[1].clone()]), "q", &[], at());
        assert!(p.find("Meeting: Pricing call").unwrap() < p.find("[1] the meeting's summary").unwrap());
        assert!(p.find("[1] the meeting's summary\n## Booking page").unwrap() < p.find("[2] 12:04").unwrap());
        assert!(p.find("[2] 12:04").unwrap() < p.find("[3] what \"You\" typed").unwrap());
        assert!(!p.to_lowercase().contains("source"));
    }
}
