// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/shared/transcript.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/transcriptView.test.ts.

//! A meeting's transcript: lines from two sides, the microphone (me) and the Mac's own sound (them), on meeting time.

use crate::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    /// The microphone: the person using the app, and anyone in the room with them.
    Me,
    /// The Mac's own sound: the other side of a call.
    Them,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub track: Track,
    pub start_ms: Millis,
    pub end_ms: Millis,
    /// A voice told apart from the others on its side, once there is one.
    pub speaker: Option<String>,
    pub text: String,
}

/// A pause this long starts a new turn, so the time shows again.
const NEW_TURN_AFTER_MS: Millis = 30_000;
/// A pause this long between lines of one voice starts a new bubble, like a new thought.
pub const BUBBLE_GAP_MS: Millis = 1_500;

/// Meeting time as m:ss, or h:mm:ss past the first hour.
pub fn clock(ms: Millis) -> String {
    let s = ms / 1_000;
    let (h, m, s) = (s / 3_600, s % 3_600 / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// How long a meeting ran, as a line for its notes that doesn't show when they're read as Markdown. It goes right under
/// the title: further down it would be part of what was said, or of what the person wrote.
pub fn length_line(ms: Millis) -> String {
    format!("<!-- {} long -->", clock(ms))
}

/// Who a line reads as: the microphone is You, the other side its speaker's name or Them.
pub fn speaker(line: &Line) -> &str {
    match (line.track, &line.speaker) {
        (Track::Me, _) => "You",
        (Track::Them, Some(name)) => name,
        (Track::Them, None) => "Them",
    }
}

/// Lines in a row from the same voice, so each turn shows its name and time once.
pub fn turns(lines: &[Line]) -> Vec<&[Line]> {
    split(lines, |prev, line| {
        prev.track == line.track
            && prev.speaker == line.speaker
            && line.start_ms.saturating_sub(prev.end_ms) < NEW_TURN_AFTER_MS
    })
}

/// The lines of one turn, grouped into bubbles: lines said without a real pause between them share one.
pub fn bubbles(lines: &[Line]) -> Vec<&[Line]> {
    split(lines, |prev, line| line.start_ms.saturating_sub(prev.end_ms) < BUBBLE_GAP_MS)
}

/// Runs of lines where each `belongs` with the one before.
fn split(lines: &[Line], belongs: impl Fn(&Line, &Line) -> bool) -> Vec<&[Line]> {
    let mut out = Vec::new();
    let mut start = 0;
    for n in 1..=lines.len() {
        if n == lines.len() || !belongs(&lines[n - 1], &lines[n]) {
            out.push(&lines[start..n]);
            start = n;
        }
    }
    out
}

/// The last line that started by `ms` (lines sorted by start), if any: a binary search, for long meetings.
pub fn line_at(lines: &[Line], ms: Millis) -> Option<usize> {
    lines.partition_point(|line| line.start_ms <= ms).checked_sub(1)
}

/// The whole meeting, kept in order of when each line was said.
#[derive(Debug, Default)]
pub struct Transcript {
    lines: Vec<Line>,
}

impl Transcript {
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// A line read later than one said after it (the two sides are read in turn) still goes in its place.
    /// Gives the line at `index` another speaker, as when the voices are told apart again after the meeting.
    pub fn name(&mut self, index: usize, speaker: Option<String>) {
        if let Some(line) = self.lines.get_mut(index) {
            line.speaker = speaker;
        }
    }

    pub fn add(&mut self, line: Line) {
        if line.text.trim().is_empty() {
            return;
        }
        let at = self.lines.partition_point(|l| l.start_ms <= line.start_ms);
        self.lines.insert(at, line);
    }

    /// As notes to read: each turn with its speaker and time, then what was said.
    pub fn to_markdown(&self, title: &str) -> String {
        let mut out = format!("# {title}\n");
        for turn in turns(&self.lines) {
            out += &format!("\n**{}** · {}\n", speaker(&turn[0]), clock(turn[0].start_ms));
            for bubble in bubbles(turn) {
                let said: Vec<&str> = bubble.iter().map(|l| l.text.trim()).collect();
                out += &format!("{}\n", said.join(" "));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(track: Track, start_ms: Millis, speaker: Option<&str>, end_ms: Option<Millis>) -> Line {
        let end_ms = end_ms.unwrap_or(start_ms + 2_000);
        Line { track, start_ms, end_ms, speaker: speaker.map(String::from), text: String::new() }
    }
    fn starts(runs: Vec<&[Line]>) -> Vec<Vec<Millis>> {
        runs.iter().map(|run| run.iter().map(|l| l.start_ms).collect()).collect()
    }
    use Track::{Me, Them};

    #[test]
    fn clock_shows_minutes_and_seconds_from_the_start_of_the_meeting() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(500), "0:00");
        assert_eq!(clock(5_200), "0:05");
        assert_eq!(clock(65_000), "1:05");
        assert_eq!(clock(59 * 60_000 + 59_999), "59:59");
        assert_eq!(clock(3_723_000), "1:02:03", "hours past the first hour");
    }

    #[test]
    fn turns_keep_one_person_speaking_in_a_row_together() {
        let lines = [
            l(Me, 0, None, None),
            l(Me, 2_500, None, None),
            l(Them, 5_000, Some("A"), None),
            l(Them, 8_000, Some("A"), None),
            l(Me, 11_000, None, None),
        ];
        assert_eq!(starts(turns(&lines)), [vec![0, 2_500], vec![5_000, 8_000], vec![11_000]]);
    }

    #[test]
    fn a_new_turn_when_another_voice_on_the_same_side_speaks() {
        let lines = [l(Them, 0, Some("A"), None), l(Them, 3_000, Some("B"), None), l(Them, 6_000, Some("B"), None)];
        assert_eq!(turns(&lines).iter().map(|t| t.len()).collect::<Vec<_>>(), [1, 2]);
        let unlabelled = [l(Them, 0, None, None), l(Them, 3_000, None, None)];
        assert_eq!(turns(&unlabelled).len(), 1, "together until voices are told apart");
    }

    #[test]
    fn a_new_turn_after_a_long_silence_so_its_time_shows() {
        assert_eq!(turns(&[l(Me, 0, None, Some(2_000)), l(Me, 40_000, None, None)]).len(), 2);
        assert!(turns(&[]).is_empty());
    }

    #[test]
    fn line_at_finds_the_last_line_that_started_by_then() {
        let lines = [
            l(Me, 0, None, None),
            l(Them, 5_000, Some("A"), None),
            l(Me, 10_000, None, None),
            l(Them, 13_000, Some("B"), None),
        ];
        assert_eq!(line_at(&lines, 0), Some(0));
        assert_eq!(line_at(&lines, 4_999), Some(0));
        assert_eq!(line_at(&lines, 5_000), Some(1));
        assert_eq!(line_at(&lines, 12_000), Some(2));
        assert_eq!(line_at(&lines, 99_000), Some(3));
        assert_eq!(line_at(&[l(Me, 2_000, None, None)], 1_000), None);
        assert_eq!(line_at(&[], 1_000), None);
    }

    #[test]
    fn bubbles_keep_lines_said_without_a_real_pause_together() {
        let lines = [
            l(Me, 0, None, Some(2_000)),
            l(Me, 2_400, None, Some(4_000)),
            l(Me, 7_000, None, Some(9_000)),
            l(Me, 9_200, None, None),
        ];
        assert_eq!(starts(bubbles(&lines)), [vec![0, 2_400], vec![7_000, 9_200]]);
        assert!(bubbles(&[]).is_empty());
    }

    #[test]
    fn a_transcript_reads_as_notes_in_the_order_things_were_said() {
        let mut transcript = Transcript::default();
        let say = |track, start_ms, text: &str| Line {
            track,
            start_ms,
            end_ms: start_ms + 1_500,
            speaker: None,
            text: text.into(),
        };
        transcript.add(say(Me, 0, "Hi, can you hear me?"));
        transcript.add(say(Them, 2_000, "Yes, loud and clear."));
        // read after the line that came later
        transcript.add(say(Me, 1_000, "Great."));
        transcript.add(say(Them, 9_000, "  "));
        assert_eq!(
            transcript.to_markdown("Call"),
            "# Call\n\n**You** · 0:00\nHi, can you hear me? Great.\n\n**Them** · 0:02\nYes, loud and clear.\n"
        );
    }
}
