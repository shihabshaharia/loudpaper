// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/library/chunks.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/libraryChunks.test.ts.

//! A meeting's transcript cut into pieces of about 300 words, for search across meetings: big enough to hold a point
//! with what led to it, small enough that the top dozen fit in one answer. Cuts fall where the speaker changes, so a
//! chunk reads like the transcript the notes read ("Name: …" lines). What the person typed, and the meeting's summary,
//! are cut into chunks of their own.

use crate::meeting::Said;
use crate::summary::transcript_text;

pub const CHUNK_WORDS: usize = 300;

/// Where a chunk comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// What was said, from the transcript.
    Said,
    /// What the person typed themselves: its times mean nothing.
    Typed,
    /// The meeting's summary, written from its transcript: its times mean nothing.
    Summary,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub speakers: Vec<String>,
    pub part: Part,
}

fn count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// lines: the meeting's lines, in order
pub fn chunk_transcript(lines: &[Said]) -> Vec<Chunk> {
    // turns, and a turn too long for one chunk as runs of its lines
    let mut units: Vec<Vec<&Said>> = Vec::new();
    for s in lines {
        match units.last_mut() {
            Some(last)
                if last[0].who == s.who
                    && last.iter().map(|x| count(&x.text)).sum::<usize>() + count(&s.text) <= CHUNK_WORDS =>
            {
                last.push(s)
            }
            _ => units.push(vec![s]),
        }
    }
    let mut chunks: Vec<Vec<&Said>> = Vec::new();
    let mut size = 0;
    for u in units {
        let n: usize = u.iter().map(|x| count(&x.text)).sum();
        match chunks.last_mut() {
            Some(last) if size + n <= CHUNK_WORDS => {
                last.extend(u);
                size += n;
            }
            _ => {
                chunks.push(u);
                size = n;
            }
        }
    }
    chunks
        .into_iter()
        .map(|c| {
            let mut speakers: Vec<String> = Vec::new();
            for s in &c {
                if !speakers.contains(&s.who) {
                    speakers.push(s.who.clone());
                }
            }
            let owned: Vec<Said> = c.iter().map(|s| (*s).clone()).collect();
            Chunk {
                start_ms: c[0].at_ms,
                end_ms: c.iter().map(|s| s.at_ms).max().unwrap_or(0),
                text: transcript_text(&owned),
                speakers,
                part: Part::Said,
            }
        })
        .collect()
}

/// What the person typed, cut the same way between its lines.
pub fn chunk_typed(typed: &[String]) -> Vec<Chunk> {
    let mut chunks: Vec<(String, usize)> = Vec::new();
    for line in typed {
        let n = count(line);
        match chunks.last_mut() {
            Some((text, size)) if *size + n <= CHUNK_WORDS => {
                *text += &format!("\n- {line}");
                *size += n;
            }
            _ => chunks.push((format!("- {line}"), n)),
        }
    }
    let chunk = |(text, _)| Chunk { start_ms: 0, end_ms: 0, text, speakers: vec!["You".into()], part: Part::Typed };
    chunks.into_iter().map(chunk).collect()
}

/// A meeting's summary, cut between its "## " sections and kept whole up to about 300 words; a longer section is cut
/// between its lines, each piece under the section's heading again so it still says what it is about. Blank lines are
/// dropped: the prompt keeps parts apart with them.
pub fn chunk_summary(summary: &str) -> Vec<Chunk> {
    let mut sections: Vec<Vec<&str>> = Vec::new();
    for line in summary.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()) {
        match sections.last_mut() {
            Some(section) if !line.starts_with("## ") => section.push(line),
            _ => sections.push(vec![line]),
        }
    }
    // a section too long for one chunk as runs of its lines, each under its heading
    let mut pieces: Vec<(String, usize)> = Vec::new();
    for section in sections {
        let heading = section[0].starts_with("## ").then_some(section[0]);
        let mut piece: Option<(String, usize)> = None;
        for line in section {
            let n = count(line);
            match piece.as_mut() {
                Some((text, size)) if *size + n <= CHUNK_WORDS => {
                    *text += &format!("\n{line}");
                    *size += n;
                }
                _ => {
                    pieces.extend(piece.take());
                    piece = Some(match heading {
                        Some(h) if h != line => (format!("{h}\n{line}"), count(h) + n),
                        _ => (line.to_string(), n),
                    });
                }
            }
        }
        pieces.extend(piece);
    }
    // whole sections together while they fit
    let mut chunks: Vec<(String, usize)> = Vec::new();
    for (text, n) in pieces {
        match chunks.last_mut() {
            Some((last, size)) if *size + n <= CHUNK_WORDS => {
                *last += &format!("\n{text}");
                *size += n;
            }
            _ => chunks.push((text, n)),
        }
    }
    let chunk = |(text, _)| Chunk { start_ms: 0, end_ms: 0, text, speakers: vec![], part: Part::Summary };
    chunks.into_iter().map(chunk).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(who: &str, at_ms: u64, text: &str) -> Said {
        Said { who: who.into(), at_ms, text: text.into() }
    }
    fn words(n: usize, w: &str) -> String {
        vec![w; n].join(" ")
    }

    #[test]
    fn keeps_a_short_meeting_whole_written_the_way_the_notes_read_it_with_who_spoke_and_when() {
        let c = chunk_transcript(&[
            line("You", 0, "Hello there."),
            line("Tarun Shah", 1_000, "Hi, the price is 20 dollars."),
            line("Tarun Shah", 2_000, "Per seat."),
        ]);
        assert_eq!(
            c,
            [Chunk {
                start_ms: 0,
                end_ms: 2_000,
                text: "You: Hello there.\nTarun Shah: Hi, the price is 20 dollars. Per seat.".into(),
                speakers: vec!["You".into(), "Tarun Shah".into()],
                part: Part::Said,
            }]
        );
    }

    #[test]
    fn cuts_at_a_change_of_speaker_once_a_chunk_has_about_300_words_never_inside_a_turn_that_fits() {
        let segs: Vec<Said> = (0..12)
            .map(|i| line(if i % 2 == 1 { "Them" } else { "You" }, i * 10_000, &words(60, &format!("w{i}"))))
            .collect();
        let c = chunk_transcript(&segs);
        assert!(c.len() > 1);
        for x in &c {
            let n = x.text.split_whitespace().filter(|w| !w.ends_with(':')).count();
            assert!(n <= CHUNK_WORDS + 60);
            for l in x.text.split('\n') {
                assert!(l.starts_with("You: ") || l.starts_with("Them: "));
            }
        }
        // nothing lost, in order, and the times line up
        assert_eq!(c.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n").split('\n').count(), 12);
        assert_eq!(c[0].start_ms, 0);
        assert_eq!(c.last().unwrap().end_ms, 110_000);
        for i in 1..c.len() {
            assert!(c[i].start_ms > c[i - 1].end_ms);
        }
    }

    #[test]
    fn splits_one_long_monologue_at_its_lines() {
        let segs: Vec<Said> = (0..10).map(|i| line("Ann Lee", i * 10_000, &words(80, "word"))).collect();
        let c = chunk_transcript(&segs);
        assert!(c.len() > 2);
        for x in &c {
            assert!(x.text.starts_with("Ann Lee: "));
            assert_eq!(x.speakers, ["Ann Lee"]);
        }
        assert!(chunk_transcript(&[]).is_empty());
    }

    #[test]
    fn a_short_summary_is_one_chunk_without_its_blank_lines() {
        let c = chunk_summary(
            "## Booking page\n\n- Mira moves the form above the fold\n\n## Next steps\n- **Ravi:** test it\n",
        );
        assert_eq!(c.len(), 1);
        assert_eq!(
            c[0].text,
            "## Booking page\n- Mira moves the form above the fold\n## Next steps\n- **Ravi:** test it"
        );
        assert_eq!((c[0].part, c[0].speakers.is_empty(), c[0].start_ms), (Part::Summary, true, 0));
        assert!(chunk_summary(" \n\n").is_empty());
    }

    #[test]
    fn a_long_summary_is_cut_between_sections_and_a_long_section_keeps_its_heading_on_each_piece() {
        let bullets: Vec<String> = (0..8).map(|i| format!("- {}", words(60, &format!("b{i}")))).collect();
        let md = format!("## Pricing\n- {}\n## Booking page\n{}", words(200, "price"), bullets.join("\n"));
        let c = chunk_summary(&md);
        assert!(c.len() >= 3, "{c:?}");
        assert!(c[0].text.starts_with("## Pricing") && !c[0].text.contains("Booking"));
        for x in &c[1..] {
            assert!(x.text.starts_with("## Booking page\n- b"), "{}", x.text);
            assert!(count(&x.text) <= CHUNK_WORDS + 3);
        }
        // nothing lost, in order
        let kept: Vec<&str> = c.iter().flat_map(|x| x.text.lines()).filter(|l| l.starts_with("- b")).collect();
        assert_eq!(kept, bullets.iter().map(String::as_str).collect::<Vec<_>>());
    }
}
