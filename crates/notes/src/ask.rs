// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Ask: a question about one meeting, a folder of them, or all of them, answered by the model with the meetings it
//! drew from. Across meetings the answer cites numbered parts; those become the meetings it names, in order.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::chat::{ANSWER_TOKENS, MARGIN_TOKENS};
use crate::day::Day;
use crate::engine::{Engine, Message};
use crate::library::chunks::Part;
use crate::library::filters::{has_word, parse_filters};
use crate::library::prompt::{by_meeting, cited_in, library_prompt_with, source_label, tidy_citations};
use crate::library::retrieve::{Item, retrieve};
use crate::meeting::{Meeting, id_of, meetings_in};
use crate::{Answer, Error, Scope, chat};

/// The questions before this one that the model reads with it, and the most of each answer, in letters: more would take
/// the room of the meetings.
const BEFORE: usize = 3;
const BEFORE_LONGEST: usize = 1_200;

pub fn ask(engine: &mut dyn Engine, question: &str, scope: &Scope, today: Day) -> Result<Answer, Error> {
    ask_on(engine, question, &[], scope, today)
}

/// A question that goes on from those before it, with their answers, oldest first.
pub fn ask_on(
    engine: &mut dyn Engine,
    question: &str,
    before: &[(String, String)],
    scope: &Scope,
    today: Day,
) -> Result<Answer, Error> {
    let short = |(asked, said): &(String, String)| (asked.clone(), said.chars().take(BEFORE_LONGEST).collect());
    let before: Vec<(String, String)> = before[before.len().saturating_sub(BEFORE)..].iter().map(short).collect();
    let (folder, scoped) = match scope {
        Scope::Meeting(path) => {
            let text = chat::answer(engine, &Meeting::read(path)?, question, &before)?;
            return Ok(Answer { text, sources: vec![path.clone()] });
        }
        Scope::Folder(folder) => (folder, true),
        Scope::All(folder) => (folder, false),
    };
    let meetings = meetings_in(folder)?;
    // "and what did I promise them?" says nothing of who: the question before it does
    let sought = before.last().map_or(question.to_string(), |(asked, _)| format!("{asked} {question}"));
    let mut ranked = retrieve(&meetings, &sought, today, scoped).items;
    // date words ("Tuesday", "December") aren't names to look for
    let missing = missing_names(&parse_filters(question, today, &[]).rest, &meetings);
    // the parts that fit, best first, with room for the answer
    let room = engine.context_size().saturating_sub(ANSWER_TOKENS + MARGIN_TOKENS);
    let (items, prompt) = loop {
        let items = by_meeting(ranked.clone());
        let prompt = library_prompt_with(&items, question, &before, today, &missing);
        if ranked.is_empty() || engine.count(&prompt) <= room {
            break (items, prompt);
        }
        ranked.pop();
    };
    let raw = engine.chat(&[Message::user(prompt)], ANSWER_TOKENS)?;
    Ok(cite_meetings(&tidy_citations(&raw, &items), &items))
}

/// The most of all that's gathered, in letters: more would be slower to read than looking for it.
const GATHERED: usize = 60_000;
/// The most of one meeting's summary in it.
const GATHERED_SUMMARY: usize = 4_000;
/// A meeting where no more letters than this were said is there whole: with only some of it, the AI looks up the rest.
const GATHERED_WHOLE: usize = 8_000;
/// The latest meetings, whose summaries are there whatever is asked, and those there are only the names of.
const LATEST: usize = 10;
const NAMED: usize = 60;

/// What a larger AI reads with a question about the meetings in `root`, so it can mostly answer at once, with nothing
/// to look up: the parts found for it, the latest summaries, and the names of the latest meetings. Each meeting goes
/// by its id. Empty when there are no meetings.
pub fn gather(root: &Path, scoped: bool, question: &str, before: Option<&str>, today: Day) -> Result<String, Error> {
    let meetings = meetings_in(root)?;
    let sought = before.map_or(question.to_string(), |before| format!("{before} {question}"));
    let found = by_meeting(retrieve(&meetings, &sought, today, scoped).items);
    let label = |meeting: &Meeting| {
        let title = if meeting.title.is_empty() { "Untitled" } else { &meeting.title };
        let day = meeting.day.map(|day| format!(" · {day}")).unwrap_or_default();
        format!("{} | {title}{day}", id_of(root, &meeting.path))
    };
    let mut order: Vec<&Meeting> = Vec::new();
    for item in &found {
        if !order.iter().any(|meeting| meeting.path == item.path) {
            order.extend(meetings.iter().find(|meeting| meeting.path == item.path));
        }
    }
    let latest = meetings.iter().take(LATEST).filter(|meeting| !order.iter().any(|m| m.path == meeting.path));
    let latest: Vec<&Meeting> = latest.collect();
    order.extend(latest);
    let mut text = String::new();
    for meeting in order {
        let mut one = format!("## {}\n", label(meeting));
        if let Some(summary) = &meeting.summary {
            let summary: String = summary.chars().take(GATHERED_SUMMARY).collect();
            one += &format!("Its summary:\n{}\n", summary.trim());
        }
        let parts = found.iter().filter(|item| item.path == meeting.path && item.part != Part::Summary);
        let said: usize = meeting.lines.iter().map(|line| line.text.len() + line.who.len() + 3).sum();
        if said <= GATHERED_WHOLE {
            for typed in &meeting.typed {
                one += &format!("You typed: {typed}\n");
            }
            one += "All that was said:\n";
            for line in &meeting.lines {
                one += &format!("{}: {}\n", line.who, line.text);
            }
        }
        for item in parts.filter(|_| said > GATHERED_WHOLE) {
            // numbered for the small model, which cites them; here a meeting goes by its id
            let label = source_label(item, 0);
            one += &format!("{}:\n{}\n", label.trim_start_matches("[0] "), item.text.trim());
        }
        if text.len() + one.len() > GATHERED {
            break;
        }
        text += &one;
        text.push('\n');
    }
    if !meetings.is_empty() {
        let names: Vec<String> = meetings.iter().take(NAMED).map(label).collect();
        let more = if meetings.len() > NAMED { ", of more there are" } else { "" };
        text += &format!("## The latest {} meetings{more}\n{}\n", names.len(), names.join("\n"));
    }
    Ok(text)
}

/// Names in the question (capitalised past its first word, like "Acme") that no meeting searched says anywhere, nor
/// what was typed in it, nor its summary.
pub fn missing_names(question: &str, meetings: &[Meeting]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in question.split(|c: char| !c.is_alphanumeric() && c != '\'').skip(1) {
        let word = word.trim_end_matches("'s").trim_matches('\'');
        let named = word.chars().next().is_some_and(char::is_uppercase) && word.chars().count() > 1;
        if !named || out.iter().any(|w| w == word) {
            continue;
        }
        let said = meetings.iter().any(|m| {
            has_word(&m.title, word, true)
                || m.lines.iter().any(|l| has_word(&l.text, word, true) || has_word(&l.who, word, true))
                || m.typed.iter().any(|line| has_word(line, word, true))
                || m.summary.as_deref().is_some_and(|summary| has_word(summary, word, true))
        });
        if !said {
            out.push(word.to_string());
        }
    }
    out
}

static CITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d+(?:\s*,\s*\d+)*)\]").unwrap());

/// The answer with its part numbers turned into meeting numbers: [1] is the first of `sources`, and so on.
pub fn cite_meetings(answer: &str, items: &[Item]) -> Answer {
    let mut sources: Vec<PathBuf> = Vec::new();
    for n in cited_in(answer) {
        if let Some(item) = n.checked_sub(1).and_then(|i| items.get(i))
            && !sources.contains(&item.path)
        {
            sources.push(item.path.clone());
        }
    }
    let text = CITE.replace_all(answer, |c: &regex::Captures| {
        let mut ns: Vec<usize> = Vec::new();
        for n in c[1].split(',').filter_map(|x| x.trim().parse::<usize>().ok()) {
            let source =
                n.checked_sub(1).and_then(|i| items.get(i)).and_then(|it| sources.iter().position(|s| *s == it.path));
            if let Some(s) = source.map(|s| s + 1)
                && !ns.contains(&s)
            {
                ns.push(s);
            }
        }
        if ns.is_empty() {
            String::new()
        } else {
            format!("[{}]", ns.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", "))
        }
    });
    Answer { text: text.trim().to_string(), sources }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Fake;
    use crate::library::chunks::Part;
    use std::path::Path;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Meetings")
    }
    fn today() -> Day {
        Day::from_civil(2026, 12, 12).unwrap()
    }
    fn item(path: &str, at_ms: u64) -> Item {
        Item {
            path: path.into(),
            title: String::new(),
            day: None,
            at_ms: Some(at_ms),
            part: Part::Said,
            text: String::new(),
        }
    }

    #[test]
    fn part_numbers_become_meeting_numbers_in_the_order_they_are_cited() {
        let items = [item("a", 0), item("a", 60), item("b", 0)];
        let a = cite_meetings("Twenty four dollars [3], from January [1, 2]. Also [9].", &items);
        assert_eq!(a.sources, [PathBuf::from("b"), PathBuf::from("a")]);
        assert_eq!(a.text, "Twenty four dollars [1], from January [2]. Also .");
    }

    #[test]
    fn across_meetings_the_prompt_holds_the_parts_found_and_the_answer_names_the_meeting_it_cites() {
        let mut e = Fake::new(|m: &[Message]| {
            let p = &m[0].content;
            // cite the part that says the seats
            let part = p.split("\n\n").find(|s| s.contains("four hundred ten seats")).unwrap();
            let number = &part[part.find('[').unwrap()..=part.find(']').unwrap()];
            format!("Acme renewed for **410 seats** {number}.")
        });
        let a = ask(&mut e, "How many seats did Acme renew for?", &Scope::All(fixtures()), today()).unwrap();
        assert_eq!(a.sources, [fixtures().join("Clients/Meeting 2026-12-02 14.00.md")]);
        assert_eq!(a.text, "Acme renewed for **410 seats** [1].");
    }

    #[test]
    fn a_question_that_goes_on_from_another_is_read_with_it() {
        let before =
            [("How many seats did Acme renew for?".to_string(), "Acme renewed for 410 seats [1].".to_string())];
        let mut e = Fake::new(|m: &[Message]| {
            let p = &m[0].content;
            assert!(p.contains("four hundred ten seats"), "looked for with the words of the one before");
            assert!(p.contains("<asked>\nHow many seats") && p.contains("<answered>\nAcme renewed for 410 seats.\n"));
            "Fine.".into()
        });
        ask_on(&mut e, "And who said so?", &before, &Scope::All(fixtures()), today()).unwrap();
        let path = fixtures().join("Team/Meeting 2026-12-08 09.15.md");
        let mut e = Fake::new(|m: &[Message]| {
            assert_eq!(m[0].content.matches("<asked>").count(), BEFORE, "only the last few");
            assert!(m[0].content.contains("Postgres seventeen migration"));
            "Fine.".into()
        });
        let many = vec![("When?".to_string(), "long ".repeat(4_000)); 5];
        ask_on(&mut e, "Who does it?", &many, &Scope::Meeting(path), today()).unwrap();
        assert!(e.seen[0][0].content.len() < 40_000);
    }

    #[test]
    fn what_a_larger_ai_reads_has_the_parts_found_and_each_meetings_id() {
        let text = gather(&fixtures(), false, "What discount did Acme get?", None, today()).unwrap();
        let first = text.lines().next().unwrap();
        assert!(first.starts_with("## Clients/Meeting 2026-12-02 14.00 | "), "{first}");
        let long = |meeting: &Meeting| meeting.lines.iter().map(|line| line.text.len()).sum::<usize>() > GATHERED_WHOLE;
        let some = meetings_in(&fixtures()).unwrap().iter().any(long);
        assert_eq!(text.contains("into the meeting:\n"), some);
        assert!(text.contains("12"), "the discount itself");
        assert!(text.contains("## The latest "));
        assert!(!text.contains("[0]") && text.len() <= GATHERED + 10_000);
        let folder = gather(&fixtures().join("Clients"), true, "What discount?", None, today()).unwrap();
        assert!(folder.contains("## Meeting 2026-12-02 14.00 | "), "by its place in the folder: {folder}");
    }

    #[test]
    fn what_a_larger_ai_reads_has_the_latest_summaries_whatever_is_asked() {
        let dir = std::env::temp_dir().join(format!("loudpaper-gather-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(gather(&dir, false, "What now?", None, today()).unwrap(), "");
        std::fs::write(dir.join("Meeting 2026-12-02 14.00.md"), "# Plans\n\n**You** · 0:03\nHello.\n").unwrap();
        std::fs::write(dir.join("Meeting 2026-12-02 14.00.summary.md"), "Ana sends the list.\n").unwrap();
        let text = gather(&dir, false, "Zebras?", None, today()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(text.contains("Its summary:\nAna sends the list.\nAll that was said:\nYou: Hello.\n"), "{text}");
    }

    #[test]
    fn a_folder_is_searched_alone() {
        let mut e = Fake::new(|m: &[Message]| {
            assert!(!m[0].content.contains("Acme renews"), "a client meeting leaked into the team folder");
            "I couldn't find anything about Acme's discount in your meetings.".into()
        });
        let a = ask(&mut e, "What discount did Acme get?", &Scope::Folder(fixtures().join("Team")), today()).unwrap();
        assert!(e.seen[0][0].content.contains("Not said anywhere in the meetings searched: \"Acme\"."));
        assert!(a.sources.is_empty());
    }

    #[test]
    fn names_the_question_uses_that_no_meeting_says() {
        let team = meetings_in(&fixtures().join("Team")).unwrap();
        assert_eq!(missing_names("What discount did Acme's team get from Priya?", &team), ["Acme"]);
        assert!(missing_names("When is the Postgres migration?", &team).is_empty());
        assert!(missing_names("Acme?", &team).is_empty(), "the first word is capitalised anyway");
        let mut typed = team.clone();
        typed[0].typed = vec!["ask Acme first".into()];
        assert!(missing_names("What about Acme?", &typed).is_empty(), "a name only typed is there too");
        let rest = |q: &str| parse_filters(q, today(), &[]).rest;
        assert!(missing_names(&rest("What did we decide on Tuesday?"), &team).is_empty(), "a day isn't a name");
        assert!(missing_names(&rest("What came up in December?"), &team).is_empty(), "nor a month");
    }

    #[test]
    fn nothing_found_says_so_to_the_model_and_cites_nothing() {
        let mut e = Fake::new(|m: &[Message]| {
            assert!(m[0].content.contains("No meetings matched this question."));
            "I couldn't find anything about an office move to Lisbon in your meetings [1].".into()
        });
        let a = ask(&mut e, "What about the Lisbon relocation?", &Scope::All(fixtures()), today()).unwrap();
        assert!(a.sources.is_empty() && !a.text.contains('['));
    }

    #[test]
    fn one_meeting_is_answered_from_its_own_transcript() {
        let path = fixtures().join("Team/Meeting 2026-12-08 09.15.md");
        let mut e = Fake::new(|m: &[Message]| {
            assert!(m[0].content.contains("Postgres seventeen migration"));
            "Saturday, December 20th.".into()
        });
        let a = ask(&mut e, "When is the migration?", &Scope::Meeting(path.clone()), today()).unwrap();
        assert_eq!((a.text.as_str(), a.sources), ("Saturday, December 20th.", vec![path]));
    }

    #[test]
    fn parts_that_dont_fit_are_left_out_worst_first() {
        let mut e = Fake::new(|_: &[Message]| "ok".into());
        e.context = 2_500;
        ask(&mut e, "what did we decide this week?", &Scope::All(fixtures()), today()).unwrap();
        let p = &e.seen[0][0].content;
        assert!(crate::engine::guess(p) <= 2_500 - ANSWER_TOKENS - MARGIN_TOKENS);
    }

    #[test]
    fn an_answer_said_plainly_only_in_a_summary_finds_that_meeting_and_its_name_is_not_missing() {
        let dir = std::env::temp_dir().join(format!("loudpaper-ask-summary-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("Meeting 2026-12-10 10.00.md", "# Design review\n\n**Mira** · 0:05\nLet's look at the form.\n");
        write("Meeting 2026-12-10 10.00.summary.md", "## Booking page\n\n- Ravi owns the Kestrel checkout redesign\n");
        write("Meeting 2026-12-11 09.00.md", "# Standup\n\n**You** · 0:01\nThe deploy went out.\n");
        let mut e = Fake::new(|m: &[Message]| {
            let p = &m[0].content;
            assert!(!p.contains("Not said anywhere"), "a name only in a summary is there too");
            let part = p.split("\n\n").find(|s| s.contains("Kestrel checkout")).unwrap();
            assert!(part.contains("the meeting's summary"), "{part}");
            let number = &part[part.find('[').unwrap()..=part.find(']').unwrap()];
            format!("**Ravi** owns it {number}.")
        });
        let a = ask(&mut e, "Who owns the Kestrel checkout?", &Scope::All(dir.clone()), today()).unwrap();
        assert_eq!(a.sources, [dir.join("Meeting 2026-12-10 10.00.md")]);
        assert_eq!(a.text, "**Ravi** owns it [1].");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
