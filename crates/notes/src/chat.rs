// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/chat.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/chat.test.ts and askAbout.test.ts.

//! A question about one meeting, answered from its transcript. The prompt starts exactly like the summary's
//! (TRANSCRIPT_HEAD and the transcript), so the model can keep the meeting read between the two; anything about the
//! question comes last. A meeting too long to read whole gets the turns around the lines with the question's words.

use std::collections::{BTreeSet, HashMap};

use crate::Error;
use crate::engine::{Engine, Message, guess};
use crate::library::prompt::ABOUT_ASK;
use crate::library::retrieve::{stem, words_of};
use crate::meeting::{Meeting, Said};
use crate::summary::{TRANSCRIPT_HEAD, transcript_text, typed_text};

/// the longest answer
pub const ANSWER_TOKENS: usize = 1024;
/// room kept for the tokenizer guessing low
pub const MARGIN_TOKENS: usize = 256;

/// how a transcript cut to the parts that matter starts
pub const EXCERPT_HEAD: &str = "Here are parts of the transcript of a meeting, the ones that matter most to the \
question below (\"…\" is where lines were left out). Each line starts with who said it: \"You\" is the person who \
recorded it, a name is someone on the call, and \"Them\" is the other side of the call when no name is known.\n<transcript>\n";
/// The most transcript a meeting too long to read whole gets for one question. Filling the whole window instead took
/// Yogurt's model almost two minutes before the first word; 8k about 15 s, with answers only a little less correct.
pub const EXCERPT_TOKENS: usize = 8000;
/// the best matches widened around first, so lines that share only a common word don't take all the room
const TOP_HITS: usize = 3;
/// matches used at all
const HITS_USED: usize = 8;

/// A turn as the summary has it, with the lines under it.
pub struct Unit {
    pub text: String,
    pub ids: Vec<usize>,
}

pub fn turns_of(lines: &[Said]) -> Vec<Unit> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        match groups.last_mut() {
            Some(g) if lines[g[0]].who == l.who => g.push(i),
            _ => groups.push(vec![i]),
        }
    }
    groups
        .into_iter()
        .map(|ids| Unit { text: transcript_text(&ids.iter().map(|&i| lines[i].clone()).collect::<Vec<_>>()), ids })
        .collect()
}

/// What follows the transcript: what the person typed, then the meeting.
pub fn context_tail(meeting: &Meeting) -> String {
    let title = if meeting.title.is_empty() { "Untitled" } else { &meeting.title };
    let typed = match typed_text(&meeting.typed) {
        typed if typed.is_empty() => typed,
        typed => format!("{typed}\n\n"),
    };
    format!("</transcript>\n\n{typed}Meeting: {title}\nPeople invited: not known.")
}

/// What the model reads to answer: the whole transcript when it fits max_tokens; otherwise the turns around the lines
/// that say the question's words (hits, best first), or the latest turns when none do.
pub fn chat_context(meeting: &Meeting, max_tokens: usize, hits: &[usize], count: &dyn Fn(&str) -> usize) -> String {
    let tail = context_tail(meeting);
    let turns = turns_of(&meeting.lines);
    let cost = |s: &str| count(s) + 1;
    let whole = turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join("\n");
    if count(TRANSCRIPT_HEAD) + turns.iter().map(|t| cost(&t.text)).sum::<usize>() + count(&tail) <= max_tokens {
        return format!("{TRANSCRIPT_HEAD}{whole}\n{tail}");
    }
    let budget = EXCERPT_TOKENS.min(max_tokens.saturating_sub(count(EXCERPT_HEAD) + count(&tail)));
    // a turn too big to share the room (a long monologue) is offered line by line
    let units: Vec<Unit> = turns
        .into_iter()
        .flat_map(|t| {
            if cost(&t.text) <= budget / 4 || t.ids.len() < 2 {
                vec![t]
            } else {
                t.ids.iter().map(|&id| Unit { text: transcript_text(&meeting.lines[id..=id]), ids: vec![id] }).collect()
            }
        })
        .collect();
    let at: HashMap<usize, usize> =
        units.iter().enumerate().flat_map(|(i, u)| u.ids.iter().map(move |&id| (id, i))).collect();
    let mut hit: Vec<usize> = Vec::new();
    for h in hits.iter().filter_map(|id| at.get(id)) {
        if !hit.contains(h) && hit.len() < HITS_USED {
            hit.push(*h);
        }
    }
    let mut chosen = BTreeSet::new();
    let mut used = 0;
    let mut take = |i: isize, used: &mut usize| {
        if i < 0 || i as usize >= units.len() || chosen.contains(&(i as usize)) {
            return;
        }
        let n = cost(&units[i as usize].text);
        if *used + n > budget {
            return;
        }
        chosen.insert(i as usize);
        *used += n;
    };
    if !hit.is_empty() {
        // the best few with the turns around them first, then each hit, widening while there is room
        for &h in hit.iter().take(TOP_HITS) {
            for r in 0..=2isize {
                take(h as isize - r, &mut used);
                if r > 0 {
                    take(h as isize + r, &mut used);
                }
            }
        }
        let mut r = 0isize;
        while (r as usize) < units.len() && used < budget {
            for &h in &hit {
                take(h as isize - r, &mut used);
                if r > 0 {
                    take(h as isize + r, &mut used);
                }
            }
            r += 1;
        }
    } else {
        for i in (0..units.len() as isize).rev() {
            if used >= budget {
                break;
            }
            take(i, &mut used);
        }
    }
    let kept: Vec<usize> = chosen.into_iter().collect();
    let mut lines: Vec<&str> = Vec::new();
    for (k, &i) in kept.iter().enumerate() {
        if i > if k > 0 { kept[k - 1] + 1 } else { 0 } {
            lines.push("…");
        }
        lines.push(&units[i].text);
    }
    if kept.last().is_some_and(|&l| l + 1 < units.len()) {
        lines.push("…");
    }
    format!("{EXCERPT_HEAD}{}\n{tail}", lines.join("\n"))
}

/// The lines that say any of the question's words, most of its words first.
pub fn line_hits(meeting: &Meeting, question: &str) -> Vec<usize> {
    let words = words_of(question);
    let mut scored: Vec<(usize, usize)> = meeting
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let said: Vec<String> = l.text.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(stem).collect();
            let n = words.iter().filter(|w| said.contains(w)).count();
            (n > 0).then_some((i, n))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

pub fn chat_prompt(context: &str, question: &str, history: &[(String, String)]) -> String {
    let mut p = vec![
        String::new(),
        "Answer the question below about this meeting, for the person who recorded it (\"You\" in the transcript)."
            .to_string(),
    ];
    if !history.is_empty() {
        p.extend([String::new(), "Earlier in this chat:".into()]);
        for (q, a) in history {
            p.extend([
                "<asked>".into(),
                q.clone(),
                "</asked>".into(),
                "<answered>".into(),
                a.clone(),
                "</answered>".into(),
            ]);
        }
    }
    p.extend(
        [
            "",
            // after the transcript, not before it: the start stays the summary's
            ABOUT_ASK,
            "",
            "How to answer:",
            "- Answer in the language the question is written in.",
            "- Use only what was said in the meeting and what is in the notes. If the answer is not there, say so in \
             a sentence. Never make anything up.",
            "- Be brief and direct: a sentence or two, or short \"- \" bullets for a list. **Bold** only the key \
             facts. No headings, no introduction, no closing line.",
            "- People: call them by their name when it is known, and \"you\" for the person asking. \"Them\" in the \
             transcript is not a name: for anyone without one, say who they are in plain words from what they said \
             or do (like \"the designer\", \"the client\"), or leave out who said it. Never make up a name.",
            "- When asked to write something (an email, a message, a summary), write it in full, ready to use.",
            "",
            "<question>",
            question,
            "</question>",
        ]
        .map(String::from),
    );
    format!("{context}\n{}", p.join("\n"))
}

/// One question about one meeting, answered from it; `before` are those asked before it with their answers.
pub fn answer(
    engine: &mut dyn Engine,
    meeting: &Meeting,
    question: &str,
    before: &[(String, String)],
) -> Result<String, Error> {
    let total = engine.context_size().saturating_sub(ANSWER_TOKENS + MARGIN_TOKENS);
    let room = total.saturating_sub(engine.count(&chat_prompt("", question, before)));
    // counted by the model's own tokenizer: the whole first, then each turn only when it doesn't fit
    let whole = chat_context(meeting, usize::MAX, &[], &guess);
    let context = if engine.count(&whole) <= room {
        whole
    } else {
        let mut known: HashMap<String, usize> = HashMap::new();
        for t in turns_of(&meeting.lines) {
            let n = engine.count(&t.text);
            known.insert(t.text, n);
        }
        for s in [TRANSCRIPT_HEAD.to_string(), EXCERPT_HEAD.to_string(), context_tail(meeting)] {
            let n = engine.count(&s);
            known.insert(s, n);
        }
        let count = |s: &str| known.get(s).copied().unwrap_or_else(|| guess(s));
        chat_context(meeting, room, &line_hits(meeting, question), &count)
    };
    engine.chat(&[Message::user(chat_prompt(&context, question, before))], ANSWER_TOKENS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn meeting(lines: Vec<Said>) -> Meeting {
        Meeting {
            path: PathBuf::from("m.md"),
            title: "Website launch".into(),
            day: None,
            minute: None,
            lines,
            typed: vec![],
            summary: None,
            one_side: false,
            invited: Vec::new(),
            call: Default::default(),
        }
    }
    /// you and Speaker 2 take turns; line 7 is the only one about pricing
    fn talk() -> Meeting {
        meeting(
            (0..20)
                .map(|i| Said {
                    who: if i % 2 == 1 { "Speaker 2" } else { "You" }.into(),
                    at_ms: i as u64 * 5_000,
                    text: if i == 7 {
                        "The pricing page needs another review before launch.".into()
                    } else {
                        format!("We talked about item number {} for a while.", i + 1)
                    },
                })
                .collect(),
        )
    }

    #[test]
    fn has_the_whole_transcript_when_it_fits_starting_the_way_the_summary_does() {
        let m = talk();
        let ctx = chat_context(&m, 100_000, &[], &guess);
        assert!(ctx.starts_with(&format!("{TRANSCRIPT_HEAD}{}", transcript_text(&m.lines))));
        assert!(ctx.contains("Meeting: Website launch"));
    }

    #[test]
    fn what_was_typed_is_there_whole_or_cut() {
        let mut m = talk();
        assert!(!chat_context(&m, 100_000, &[], &guess).contains("typed"));
        m.typed = vec!["invoice goes to Noor".into()];
        for limit in [100_000, 250] {
            assert!(
                chat_context(&m, limit, &[7], &guess)
                    .contains("<typed>\n- invoice goes to Noor\n</typed>\n\nMeeting: ")
            );
        }
    }

    #[test]
    fn with_a_tiny_limit_keeps_the_turns_with_the_words_of_the_question_and_marks_what_was_left_out() {
        let ctx = chat_context(&talk(), 200, &[7], &guess);
        assert!(ctx.contains("The pricing page needs another review before launch."));
        assert!(!ctx.contains("item number 1 ") && !ctx.contains("item number 20"));
        assert!(ctx.contains('…'));
        // the turns kept stay in order, neighbours first
        assert!(ctx.find("item number 7 ").unwrap() < ctx.find("pricing").unwrap());
    }

    #[test]
    fn with_nothing_matching_and_too_little_room_keeps_the_latest_turns() {
        let ctx = chat_context(&talk(), 160, &[], &guess);
        assert!(ctx.contains("item number 20") && !ctx.contains("item number 2 "));
    }

    #[test]
    fn a_meeting_too_long_to_read_whole_is_cut_to_excerpt_tokens_even_with_more_room() {
        let lines = (0..400)
            .map(|i| Said {
                who: if i % 2 == 1 { "Speaker 2" } else { "You" }.into(),
                at_ms: i as u64 * 5_000,
                text: format!(
                    "{}{}",
                    if i == 200 { "The pricing page needs another review. " } else { "" },
                    "word ".repeat(20)
                ),
            })
            .collect();
        let m = meeting(lines);
        let count = |s: &str| s.len();
        let ctx = chat_context(&m, 30_000, &[200], &count);
        assert!(ctx.starts_with(EXCERPT_HEAD) && ctx.contains("pricing page"));
        assert!(count(&ctx) <= EXCERPT_TOKENS + count(EXCERPT_HEAD) + 400);
        assert!(count(&ctx) as f64 > EXCERPT_TOKENS as f64 * 0.9);
        // one that fits is still read whole, however long
        assert!(!chat_context(&m, 60_000, &[], &count).starts_with(EXCERPT_HEAD));
    }

    #[test]
    fn lines_with_only_common_words_dont_crowd_out_the_turns_around_the_best_match() {
        let ctx = chat_context(&talk(), 250, &[7, 0, 2, 4, 11, 13, 15, 17, 19], &guess);
        assert!(ctx.contains("item number 7 ") && ctx.contains("item number 9 "));
    }

    #[test]
    fn finds_lines_with_any_of_the_words_best_first() {
        assert_eq!(line_hits(&talk(), "What about the pricing page?"), [7]);
        assert!(line_hits(&talk(), "Lisbon").is_empty());
    }

    #[test]
    fn the_prompt_has_the_context_then_who_ask_is_then_the_question_last() {
        let p = chat_prompt("<transcript>\nYou: hi\n</transcript>", "what can you do", &[]);
        assert!(p.find(ABOUT_ASK).unwrap() > p.find("</transcript>").unwrap());
        assert!(p.trim_end().ends_with("<question>\nwhat can you do\n</question>"));
        assert!(p.contains("\"Them\" in the transcript is not a name"));
        for x in [&p, EXCERPT_HEAD] {
            assert!(!x.contains("letter"));
        }
    }
}
