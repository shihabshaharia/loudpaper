// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A meeting's notes file read back: its title, its date when the title has one, and who said what when.
//!
//! The file is what `Transcript::to_markdown` writes: a "# " title, then each turn as `**You** · 0:03` with what was
//! said on the lines under it, one line a bubble. After it come sections under "## " headings: what the person typed
//! themselves ([`TYPED`]), and the echo copies listed as "Heard twice", which are not part of the meeting and are left
//! out.

use std::fs;
use std::path::{Path, PathBuf};

use crate::Error;
use crate::day::Day;

/// The heading of the section with what the person typed themselves, one "- " line for each.
pub const TYPED: &str = "Your notes";

/// One bubble of a turn: who said it, when the turn started, and what was said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub who: String,
    pub at_ms: u64,
    pub text: String,
}

/// When the call with others in it began and ended, in the meeting's time: None for an end nobody plainly saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InCall {
    pub from: Option<u64>,
    pub to: Option<u64>,
    /// Nobody else joined it: its summary is written only when asked for.
    pub nobody_came: bool,
}

impl InCall {
    /// Whether a turn that starts at `at`, the next one at `next`, was wholly before the others came or after they left.
    pub fn is_outside(self, at: u64, next: Option<u64>) -> bool {
        // the notes have whole seconds
        self.from.is_some_and(|from| next.is_some_and(|next| next <= from / 1_000 * 1_000))
            || self.to.is_some_and(|to| at >= to.div_ceil(1_000) * 1_000)
    }
}

const CALL: &str = "<!-- the call: ";
/// How the line of the notes starts that says which app the call was in: `<!-- call in: WhatsApp -->`.
pub const CALL_IN: &str = "<!-- call in: ";
const NOBODY_CAME: &str = "<!-- the call: nobody came -->";

/// The line of the notes that says when the call was: `<!-- the call: 3:12 to 47:05 -->`, "-" for an end not known.
pub fn call_line(call: InCall) -> String {
    if call.nobody_came {
        return NOBODY_CAME.into();
    }
    let clock = |ms: Option<u64>| ms.map_or("-".into(), |ms| format!("{}:{:02}", ms / 60_000, ms / 1_000 % 60));
    format!("{CALL}{} to {} -->", clock(call.from), clock(call.to))
}

pub fn read_call(line: &str) -> Option<InCall> {
    if line.trim() == NOBODY_CAME {
        return Some(InCall { nobody_came: true, ..Default::default() });
    }
    let (from, to) = line.trim().strip_prefix(CALL)?.strip_suffix(" -->")?.split_once(" to ")?;
    let read = |text: &str| {
        let (minutes, seconds) = text.split_once(':')?;
        Some((minutes.parse::<u64>().ok()? * 60 + seconds.parse::<u64>().ok()?) * 1_000)
    };
    Some(InCall { from: read(from), to: read(to), nobody_came: false })
}

/// The section of the notes that says the call's other side wasn't recorded, and why.
pub const ONLY_YOURS: &str = "Only your side";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meeting {
    pub path: PathBuf,
    pub title: String,
    /// The day it was held, from a "2026-12-12" in its title or file name.
    pub day: Option<Day>,
    /// Its time of day in minutes, from a "04.45" after that date.
    pub minute: Option<u32>,
    pub lines: Vec<Said>,
    /// What the person typed themselves during the meeting or after it.
    pub typed: Vec<String>,
    /// The summary written beside the notes ([`summary_path`]), when there is one.
    pub summary: Option<String>,
    /// A call whose other side wasn't recorded: all of it is "You", and that's only one person.
    pub one_side: bool,
    /// The others invited, as the calendar had them, from the line under the title.
    pub invited: Vec<String>,
    /// When the call was, from the line that says so.
    pub call: InCall,
}

impl Meeting {
    pub fn read(path: &Path) -> Result<Self, Error> {
        // read leniently: one file with a stray byte mustn't stop questions about all the others
        let bytes = fs::read(path).map_err(|e| Error::Read(path.to_path_buf(), e))?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let mut meeting = Self::parse(path, &String::from_utf8_lossy(&bytes), stem);
        meeting.summary = summary_of(path);
        Ok(meeting)
    }

    /// The notes in `text`; `stem` names it when the file has no title.
    pub fn parse(path: &Path, text: &str, stem: &str) -> Self {
        let mut title = String::new();
        let (mut lines, mut typed, mut invited) = (Vec::new(), Vec::new(), Vec::new());
        let mut call = InCall::default();
        let mut one_side = false;
        // the section it's in, once past what was said
        let mut section: Option<&str> = None;
        let mut turn: Option<(String, u64)> = None;
        for line in text.lines() {
            let line = line.trim_end();
            if let Some(heading) = line.strip_prefix("## ") {
                section = Some(heading.trim());
                one_side |= section == Some(ONLY_YOURS);
                continue;
            }
            if let Some(section) = section {
                let words = line.trim().strip_prefix("- ").unwrap_or(line).trim();
                if section == TYPED && !words.is_empty() {
                    typed.push(words.to_string());
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("# ") {
                if title.is_empty() && turn.is_none() {
                    title = rest.trim().to_string();
                }
                continue;
            }
            if let Some(people) = line.strip_prefix("<!-- invited: ").and_then(|l| l.strip_suffix(" -->"))
                && turn.is_none()
            {
                invited = people.split(';').map(|name| name.trim().to_string()).filter(|n| !n.is_empty()).collect();
                continue;
            }
            if turn.is_none() && line.starts_with(CALL_IN) {
                continue;
            }
            if let (Some(seen), None) = (read_call(line), &turn) {
                call = seen;
                continue;
            }
            if let Some(head) = turn_head(line) {
                turn = Some(head);
                continue;
            }
            if let (Some((who, at_ms)), false) = (&turn, line.trim().is_empty()) {
                lines.push(Said { who: who.clone(), at_ms: *at_ms, text: line.trim().to_string() });
            }
        }
        if title.is_empty() {
            title = stem.to_string();
        }
        // the file's name first: a title someone gave it may name another day ("Prep for the 2027-01-15 launch")
        let (day, minute) = when(stem).or_else(|| when(&title)).map_or((None, None), |(d, m)| (Some(d), m));
        Self { path: path.to_path_buf(), title, day, minute, lines, typed, summary: None, one_side, invited, call }
    }

    /// Without what was said before the others came to the call or after they left: a video, or talk in the room. All
    /// of it when that would leave nothing.
    pub fn only_the_call(mut self) -> Self {
        let mut starts: Vec<u64> = self.lines.iter().map(|line| line.at_ms).collect();
        starts.dedup();
        let next = |at: u64| starts.iter().copied().find(|start| *start > at);
        let inside: Vec<Said> =
            self.lines.iter().filter(|line| !self.call.is_outside(line.at_ms, next(line.at_ms))).cloned().collect();
        if !inside.is_empty() {
            self.lines = inside;
        }
        self
    }

    /// Minutes from the first turn to the last.
    pub fn minutes(&self) -> Option<f64> {
        let last = self.lines.last()?;
        Some(last.at_ms.saturating_sub(self.lines[0].at_ms) as f64 / 60_000.0)
    }

    /// The voices heard, as the notes name them, in the order they first speak.
    pub fn speakers(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for l in &self.lines {
            if !out.contains(&l.who.as_str()) {
                out.push(&l.who);
            }
        }
        out
    }
}

/// `Meeting 2026-12-12 05.23.md` to `Meeting 2026-12-12 05.23.summary.md`, where its summary is written.
pub fn summary_path(notes: &Path) -> PathBuf {
    let name = notes.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.strip_suffix(".md").unwrap_or(&name);
    notes.with_file_name(format!("{stem}.summary.md"))
}

/// The summary beside the notes, read leniently: none when it's missing or empty, never an error.
fn summary_of(notes: &Path) -> Option<String> {
    let bytes = fs::read(summary_path(notes)).ok()?;
    let text = String::from_utf8_lossy(&bytes).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// `**Speaker 2** · 1:10` as the speaker and the time in milliseconds.
fn turn_head(line: &str) -> Option<(String, u64)> {
    let rest = line.strip_prefix("**")?;
    let (who, time) = rest.split_once("** · ")?;
    let mut ms = 0u64;
    for part in time.trim().split(':') {
        ms = ms * 60 + part.parse::<u64>().ok()?;
    }
    (!who.is_empty()).then(|| (who.to_string(), ms * 1_000))
}

/// "Meeting 2026-12-12 04.45" as the day and the minute of the day.
fn when(text: &str) -> Option<(Day, Option<u32>)> {
    let b = text.as_bytes();
    (0..b.len().saturating_sub(9)).find_map(|i| {
        let s = text.get(i..i + 10)?;
        let digits = |r: std::ops::Range<usize>| s.get(r).filter(|d| d.bytes().all(|c| c.is_ascii_digit()));
        let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
        if &s[4..5] != "-" || &s[7..8] != "-" {
            return None;
        }
        let day = Day::from_civil(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?;
        let time = text.get(i + 11..i + 16).and_then(|t| {
            let (h, min) = t.split_once(['.', ':'])?;
            Some(h.parse::<u32>().ok()? * 60 + min.parse::<u32>().ok()?)
        });
        Some((day, time))
    })
}

/// Every meeting's notes file under `folder`, in it and its subfolders, newest first.
pub fn meetings_in(folder: &Path) -> Result<Vec<Meeting>, Error> {
    let mut files = Vec::new();
    collect(folder, &mut files).map_err(|e| Error::Read(folder.to_path_buf(), e))?;
    // one that can't be read, deleted or moved meanwhile, is left out, not every other one with it
    let mut out: Vec<Meeting> = files
        .iter()
        .filter_map(|f| Meeting::read(f).inspect_err(|e| eprintln!("notes: a meeting was left out: {}", e.why())).ok())
        .collect();
    out.sort_by(|a, b| (b.day, b.minute, &b.path).cmp(&(a.day, a.minute, &a.path)));
    Ok(out)
}

fn collect(folder: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        // hidden files and folders aren't meetings, as the Meetings window doesn't list them
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            continue;
        }
        // a link isn't followed: what it points to may be outside the meetings, or back up to them
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            // a folder gone meanwhile has nothing in it
            let _ = collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "md")
            // a summary written beside a meeting isn't a meeting of its own
            && !path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".summary.md"))
        {
            out.push(path);
        }
    }
    Ok(())
}

/// How a link to a meeting starts. The rest is its [`id_of`], with what isn't a letter, digit or "/" written as %XX.
pub const LINK: &str = "loudpaper://meeting/";
/// The same, from before the app had its name: ones pasted somewhere still work.
const LINK_BEFORE: &str = "sayvis://meeting/";

/// The meeting's name under `root`, without ".md": "Clients/Meeting 2026-11-21 14.00".
pub fn id_of(root: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(root).unwrap_or(path).with_extension("");
    inside.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// A link to the meeting, to paste into an AI app that can read the meetings.
pub fn link(root: &Path, path: &Path) -> String {
    let mut link = LINK.to_string();
    for byte in id_of(root, path).bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => link.push(byte as char),
            _ => link.push_str(&format!("%{byte:02X}")),
        }
    }
    link
}

/// The meeting's id from a [`link`] to it, or the text as it is when it isn't one.
pub fn id_from(text: &str) -> String {
    let text = text.trim().trim_matches(['<', '>', '`', '"', '\'']);
    let Some(rest) = text.strip_prefix(LINK).or_else(|| text.strip_prefix(LINK_BEFORE)) else {
        return text.to_string();
    };
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| rest.get(i + 1..i + 3)).flatten();
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use voice_core::transcript::{Line, Track, Transcript};

    fn line(track: Track, start_ms: u64, speaker: Option<&str>, text: &str) -> Line {
        Line { track, start_ms, end_ms: start_ms + 1_500, speaker: speaker.map(String::from), text: text.into() }
    }

    #[test]
    fn a_call_with_only_your_side_is_told_from_a_room_on_one_microphone() {
        let said = "# Call\n\n**You** · 0:00\nSo the price stays the same?\n";
        let read = |text: &str| Meeting::parse(Path::new("Call.md"), text, "Call");
        assert!(!read(said).one_side);
        let one = read(&format!("{said}\n## {ONLY_YOURS}\n\nSystem Audio Recording is turned off for Loudpaper.\n"));
        assert!(one.one_side);
        assert_eq!(one.lines, read(said).lines, "why isn't something anyone said");
    }

    #[test]
    fn reads_back_what_the_app_writes() {
        let mut t = Transcript::default();
        t.add(line(Track::Me, 3_000, None, "Shall we start?"));
        t.add(line(Track::Me, 4_600, None, "The price first."));
        t.add(line(Track::Them, 7_000, Some("Speaker 2"), "Twenty dollars a seat."));
        t.add(line(Track::Them, 12_000, Some("Speaker 2"), "Per month."));
        t.add(line(Track::Them, 70_000, Some("Speaker 3"), "Agreed."));
        let mut md = t.to_markdown("Meeting 2026-12-12 04.45");
        md += "\n## Heard twice\n\nThe microphone also picked up the other side:\n\n- 0:07 Twenty dollars a seat.\n";
        let m = Meeting::parse(Path::new("a.md"), &md, "a");
        assert_eq!(m.title, "Meeting 2026-12-12 04.45");
        assert_eq!(m.day, Day::from_civil(2026, 12, 12));
        assert_eq!(m.minute, Some(4 * 60 + 45));
        let said: Vec<(&str, u64, &str)> = m.lines.iter().map(|l| (l.who.as_str(), l.at_ms, l.text.as_str())).collect();
        assert_eq!(
            said,
            [
                ("You", 3_000, "Shall we start? The price first."),
                ("Speaker 2", 7_000, "Twenty dollars a seat."),
                ("Speaker 2", 7_000, "Per month."),
                ("Speaker 3", 70_000, "Agreed."),
            ],
            "one line a bubble, and the copies heard twice left out"
        );
        assert_eq!(m.speakers(), ["You", "Speaker 2", "Speaker 3"]);
    }

    #[test]
    fn what_was_typed_is_read_wherever_it_is_and_the_copies_never_are() {
        let said = "# Plan\n\n**You** · 0:03\nHi.\n";
        let (typed, twice) =
            ("\n## Your notes\n\n- old photos\n- ## groups\n", "\n## Heard twice\n\nCopies:\n\n- 0:12 Yes.\n");
        for md in [format!("{said}{typed}{twice}"), format!("{said}{twice}{typed}")] {
            let m = Meeting::parse(Path::new("a.md"), &md, "a");
            assert_eq!(m.typed, ["old photos", "## groups"]);
            assert_eq!(m.lines.len(), 1);
        }
        assert!(Meeting::parse(Path::new("a.md"), &format!("{said}{twice}"), "a").typed.is_empty());
    }

    #[test]
    fn hours_and_a_missing_title() {
        let m = Meeting::parse(Path::new("x.md"), "**Them** · 1:02:03\nHello.\n", "Standup 2026-01-05");
        assert_eq!(m.title, "Standup 2026-01-05");
        assert_eq!(m.day, Day::from_civil(2026, 1, 5));
        assert_eq!(m.minute, None);
        assert_eq!(m.lines[0].at_ms, 3_723_000);
        assert_eq!(Meeting::parse(Path::new("y.md"), "# Chat\n", "y").day, None);
    }

    #[test]
    fn a_stray_byte_or_a_hidden_folder_does_not_stop_the_others() {
        let dir = std::env::temp_dir().join(format!("loudpaper-notes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        fs::write(dir.join("a.md"), b"# A\n\n**You** \xc2\xb7 0:01\nHello \xff there.\n").unwrap();
        fs::write(dir.join(".hidden/b.md"), "# B\n").unwrap();
        fs::write(dir.join("a.summary.md"), "## Summary\n").unwrap();
        let found = meetings_in(&dir).expect("read leniently");
        assert_eq!(found.iter().map(|m| m.path.clone()).collect::<Vec<_>>(), [dir.join("a.md")]);
        // the summary beside it is read with it, not as a meeting of its own
        assert_eq!(found[0].summary.as_deref(), Some("## Summary"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed_and_an_unreadable_meeting_leaves_the_rest() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("loudpaper-links-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("loudpaper-outside-{}", std::process::id()));
        let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&outside));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("private.md"), "# Not a meeting\n").unwrap();
        symlink(&outside, dir.join("Linked")).unwrap();
        symlink(&dir, dir.join("Loop")).unwrap();
        fs::write(dir.join("a.md"), "# A\n").unwrap();
        fs::write(dir.join("locked.md"), "# Locked\n").unwrap();
        fs::set_permissions(dir.join("locked.md"), fs::Permissions::from_mode(0o000)).unwrap();
        let found = meetings_in(&dir).expect("the others are read");
        assert_eq!(found.iter().map(|m| m.path.clone()).collect::<Vec<_>>(), [dir.join("a.md")]);
        fs::set_permissions(dir.join("locked.md"), fs::Permissions::from_mode(0o600)).unwrap();
        let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&outside));
    }

    #[test]
    fn a_summary_is_beside_its_notes_and_an_empty_or_missing_one_is_none() {
        let notes = Path::new("/m/Work/Meeting 2026-12-12 05.23.md");
        assert_eq!(summary_path(notes), Path::new("/m/Work/Meeting 2026-12-12 05.23.summary.md"));
        let dir = std::env::temp_dir().join(format!("loudpaper-summary-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Booking page.md"), "# Booking page\n").unwrap();
        fs::write(dir.join("Booking page.summary.md"), "  \n\n").unwrap();
        fs::write(dir.join("Plain.md"), "# Plain\n").unwrap();
        assert_eq!(Meeting::read(&dir.join("Booking page.md")).unwrap().summary, None);
        assert_eq!(Meeting::read(&dir.join("Plain.md")).unwrap().summary, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_meeting_edited_out_of_order_has_no_negative_length() {
        let m = Meeting::parse(Path::new("x.md"), "**You** · 2:00\nLate.\n\n**You** · 1:00\nEarly.\n", "x");
        assert_eq!(m.minutes(), Some(0.0));
    }

    #[test]
    fn a_link_to_a_meeting_gives_back_its_name() {
        let root = Path::new("/notes");
        let path = root.join("Clients/Meeting 2026-11-21 14.00 Lakeside & co, প্রথম.md");
        let link = link(root, &path);
        assert!(
            link.starts_with("loudpaper://meeting/Clients/Meeting%202026-11-21%2014.00%20Lakeside%20%26%20co"),
            "{link}"
        );
        assert!(!link.contains(' '));
        assert_eq!(id_from(&link), "Clients/Meeting 2026-11-21 14.00 Lakeside & co, প্রথম");
        assert_eq!(id_from(&format!("  <{link}>\n")), id_from(&link));
        assert_eq!(id_from("Meeting 2026-12-16 09.30"), "Meeting 2026-12-16 09.30");
        assert_eq!(id_from("loudpaper://meeting/50%25%zz"), "50%%zz");
        assert_eq!(id_from("sayvis://meeting/A%20b"), "A b");
    }
}
