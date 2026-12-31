// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Meeting notes read back from their Markdown files, and the folder of them listed.
//!
//! The files are written by `Transcript::to_markdown`: a `# Title`, then turns like `**You** · 0:03` followed by what
//! was said, one line for each stretch said without a pause, and maybe a `## Heard twice` section at the end. People
//! can edit them, so anything unexpected is kept as plain text rather than lost.

use super::weave::{self, Kind, Line};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use voice_core::{
    Millis,
    calls::CallPlace,
    transcript::{clock, length_line},
};
/// The heading of what the person wrote themselves, one list item a line.
pub use voice_notes::meeting::TYPED as MINE;
use voice_notes::meeting::{CALL_IN, InCall};

/// What the person using the app is called in the notes.
pub const YOU: &str = "You";
const HEARD_TWICE: &str = "Heard twice";
/// Headings that say nothing about what a meeting was about.
const PLAIN_HEADINGS: [&str; 7] =
    ["next steps", "summary", "overview", "decisions", "action items", "key points", "your notes"];
/// Beside a meeting's notes: `Meeting 2026-12-12 05.23.summary.md`.
const SUMMARY: &str = ".summary.md";
/// Under the length while notes are still being taken: still there once they're not, the app stopped while they were.
const UNFINISHED: &str = "<!-- still being recorded -->";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    /// The `# ` heading, if there is one.
    pub title: Option<String>,
    /// How long it ran, if the notes say: those from before 18 December 2026 don't.
    pub ran: Option<Millis>,
    /// Said to be still being recorded: if it isn't, the app stopped before the meeting did.
    pub unfinished: bool,
    /// The others invited to it, as the calendar had them.
    pub invited: Vec<String>,
    /// When the call with others in it began and ended, where that was plainly seen and there was talk outside it.
    pub call: InCall,
    /// The app the call was in, if the notes say: those from before 31 December 2026 mostly don't.
    pub place: Option<CallPlace>,
    /// Lines before the first turn, other than the heading.
    pub before: Vec<String>,
    pub turns: Vec<Turn>,
    /// The microphone's copies of the other side, left out of the turns.
    pub heard_twice: Vec<HeardTwice>,
    /// What the person wrote themselves, one for each line.
    pub mine: Vec<String>,
    /// Any other `## ` sections, as written.
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub speaker: String,
    /// Meeting time when the turn started.
    pub at: Millis,
    /// One for each line under the heading: lines said without a real pause.
    pub paragraphs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeardTwice {
    pub at: Option<Millis>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: String,
    pub paragraphs: Vec<String>,
}

impl Turn {
    pub fn is_you(&self) -> bool {
        self.speaker == YOU
    }
}

impl Notes {
    /// How long the meeting ran; in notes that don't say, the latest time in them, which is a little less.
    pub fn length(&self) -> Option<Millis> {
        if self.ran.is_some() {
            return self.ran;
        }
        let turns = self.turns.iter().map(|turn| turn.at);
        turns.chain(self.heard_twice.iter().filter_map(|copy| copy.at)).max()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty() && self.before.is_empty() && self.heard_twice.is_empty() && self.sections.is_empty()
    }

    /// Who else spoke: those whose names are known, in the order they first did, and how many others.
    pub fn others(&self) -> (Vec<&str>, usize) {
        let (mut named, mut unnamed) = (Vec::new(), Vec::new());
        for turn in self.turns.iter().filter(|turn| !turn.is_you()) {
            let who = turn.speaker.as_str();
            let known = who != "Them" && !who.strip_prefix("Speaker ").is_some_and(|n| n.parse::<u32>().is_ok());
            let list = if known { &mut named } else { &mut unnamed };
            if !list.contains(&who) {
                list.push(who);
            }
        }
        (named, unnamed.len())
    }

    /// The one other person in it, when there was just one: their name, or None while it isn't known.
    pub fn one_other(&self) -> Option<Option<&str>> {
        if self.invited.len() > 1 {
            return None;
        }
        match self.others() {
            (named, 0) if named.len() == 1 => Some(Some(named[0])),
            (named, 1) if named.is_empty() => Some(None),
            _ => None,
        }
    }

    /// The first turn of whoever that is, while their name isn't known.
    pub fn unknown(&self) -> Option<usize> {
        self.one_other()?.is_none().then(|| self.turns.iter().position(|turn| !turn.is_you()))?
    }

    /// The speaker already called `to`, whatever its capitals, unless that's who `from` is.
    pub fn other_speaker(&self, from: &str, to: &str) -> Option<String> {
        let small = to.to_lowercase();
        let same = |turn: &&Turn| turn.speaker != from && turn.speaker.to_lowercase() == small;
        self.turns.iter().find(same).map(|turn| turn.speaker.clone())
    }

    /// "Elif, Ravi and 2 others", "One other person", "Only you"; None when nobody spoke.
    pub fn people(&self) -> Option<String> {
        let (named, unnamed) = self.others();
        let count = match (unnamed, named.is_empty()) {
            (0, _) => None,
            (1, true) => Some("One other person".to_string()),
            (n, true) => Some(format!("{n} other people")),
            (1, false) => Some("one other".to_string()),
            (n, false) => Some(format!("{n} others")),
        };
        let mut all: Vec<String> = named.into_iter().map(String::from).chain(count).collect();
        match all.pop() {
            Some(last) if all.is_empty() => Some(last),
            Some(last) => Some(format!("{} and {last}", all.join(", "))),
            None => (!self.turns.is_empty()).then(|| "Only you".to_string()),
        }
    }
}

/// Reads a meeting's notes. Never fails: a file that isn't notes comes back as lines of plain text.
pub fn parse(text: &str) -> Notes {
    enum At {
        Top,
        Turn,
        Section,
    }
    let mut notes = Notes::default();
    let mut at = At::Top;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ") {
            notes.sections.push(Section { heading: heading.trim().to_string(), paragraphs: Vec::new() });
            at = At::Section;
            continue;
        }
        if let (At::Top, None, true, Some(title)) =
            (&at, &notes.title, notes.before.is_empty(), line.strip_prefix("# "))
        {
            notes.title = Some(title.trim().to_string());
            continue;
        }
        if let (At::Top, Some(ran)) = (&at, read_length(line)) {
            notes.ran = Some(ran);
            continue;
        }
        if matches!(at, At::Top) && line == UNFINISHED {
            notes.unfinished = true;
            continue;
        }
        if let (At::Top, Some(people)) = (&at, read_invited(line)) {
            notes.invited = people;
            continue;
        }
        if let (At::Top, Some(call)) = (&at, voice_notes::meeting::read_call(line)) {
            notes.call = call;
            continue;
        }
        if let (At::Top, Some(place)) = (&at, read_place(line)) {
            notes.place = Some(place);
            continue;
        }
        if !matches!(at, At::Section)
            && let Some((speaker, time)) = turn_heading(line)
        {
            notes.turns.push(Turn { speaker, at: time, paragraphs: Vec::new() });
            at = At::Turn;
            continue;
        }
        let said = line.to_string();
        match at {
            At::Top => notes.before.push(said),
            At::Turn => notes.turns.last_mut().expect("a turn was started").paragraphs.push(said),
            At::Section => notes.sections.last_mut().expect("a section was started").paragraphs.push(said),
        }
    }
    // the heard-twice list, out of its explanation
    if let Some(n) = notes.sections.iter().position(|s| s.heading == HEARD_TWICE) {
        let section = notes.sections.remove(n);
        notes.heard_twice = section
            .paragraphs
            .iter()
            .filter_map(|line| line.strip_prefix("- "))
            .map(|item| match item.split_once(' ').and_then(|(time, text)| Some((parse_clock(time)?, text))) {
                Some((time, text)) => HeardTwice { at: Some(time), text: text.trim().to_string() },
                None => HeardTwice { at: None, text: item.trim().to_string() },
            })
            .collect();
    }
    if let Some(n) = notes.sections.iter().position(|s| s.heading == MINE) {
        let written = notes.sections.remove(n).paragraphs;
        notes.mine = written.iter().map(|line| line.strip_prefix("- ").unwrap_or(line).to_string()).collect();
    }
    notes
}

const INVITED: &str = "<!-- invited: ";

/// The line under the length that names who was invited, none for nobody.
pub fn invited_line(people: &[String]) -> String {
    if people.is_empty() { String::new() } else { format!("{INVITED}{} -->\n", people.join("; ")) }
}

/// Who was invited, from the line that says so.
fn read_invited(line: &str) -> Option<Vec<String>> {
    let people = line.strip_prefix(INVITED)?.strip_suffix(" -->")?;
    Some(people.split(';').filter_map(voice_core::names::clean).collect())
}

/// Notes with who was invited under their length.
pub fn with_invited(text: &str, people: &[String]) -> String {
    match text.split_once(" long -->\n") {
        Some((top, rest)) if !people.is_empty() => format!("{top} long -->\n{}{rest}", invited_line(people)),
        _ => text.to_string(),
    }
}

/// Notes with when the call was under their length, if any of it is known.
pub fn with_call(text: &str, call: InCall) -> String {
    match text.split_once(" long -->\n") {
        Some((top, rest)) if call != InCall::default() => {
            format!("{top} long -->\n{}\n{rest}", voice_notes::meeting::call_line(call))
        }
        _ => text.to_string(),
    }
}

/// The app the call was in, from the line that says so.
fn read_place(line: &str) -> Option<CallPlace> {
    CallPlace::from_name(line.strip_prefix(CALL_IN)?.strip_suffix(" -->")?)
}

/// Notes with the app the call was in under their length.
pub fn with_place(text: &str, place: Option<CallPlace>) -> String {
    match (text.split_once(" long -->\n"), place) {
        (Some((top, rest)), Some(place)) => format!("{top} long -->\n{CALL_IN}{} -->\n{rest}", place.name()),
        _ => text.to_string(),
    }
}

/// How long the meeting ran, from the line that says so.
fn read_length(line: &str) -> Option<Millis> {
    parse_clock(line.strip_prefix("<!-- ")?.strip_suffix(" long -->")?)
}

/// Notes just made of the rest of a meeting, with the turns it had `before` put first.
pub fn with_turns_before(text: &str, before: &[Turn]) -> String {
    let (title, rest) = text.split_once('\n').unwrap_or((text, ""));
    let turns: String = before
        .iter()
        .map(|turn| format!("\n**{}** · {}\n{}\n", turn.speaker, clock(turn.at), turn.paragraphs.join("\n")))
        .collect();
    format!("{title}\n{turns}{rest}")
}

/// Notes just made, with how long the meeting ran under their title.
pub fn with_length(text: &str, ran: Millis) -> String {
    let (title, rest) = text.split_once('\n').unwrap_or((text, ""));
    format!("{title}\n\n{}\n{rest}", length_line(ran))
}

/// Notes just made, said to be still being recorded under their length.
pub fn unfinished(text: &str) -> String {
    let (top, rest) = text.split_once(" long -->\n").unwrap_or((text, ""));
    format!("{top} long -->\n{UNFINISHED}\n{rest}")
}

/// What the person wrote, as the section of the notes it's kept in; empty for nothing.
pub fn own_section(mine: &[String]) -> String {
    let lines: Vec<String> = mine.iter().map(|line| one_line(line)).filter(|line| !line.is_empty()).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("\n## {MINE}\n\n{}", lines.iter().map(|line| format!("- {line}\n")).collect::<String>())
}

/// The notes with `mine` as what the person wrote, in place of what was there.
fn with_mine(text: &str, mine: &[String]) -> String {
    let (mut kept, mut inside) = (String::new(), false);
    for line in text.split_inclusive('\n') {
        if let Some(heading) = line.trim().strip_prefix("## ") {
            inside = heading.trim() == MINE;
        }
        if !inside {
            kept += line;
        }
    }
    format!("{}\n{}", kept.trim_end(), own_section(mine))
}

fn summary_lines(summary: &str) -> impl Iterator<Item = Line> + '_ {
    summary.lines().filter_map(weave::line)
}

/// What a meeting was about, from its summary: the first heading that says so.
fn topic(summary: &str) -> Option<String> {
    let headings = summary.lines().filter_map(|line| line.trim().strip_prefix('#'));
    headings
        .map(|heading| heading.trim_start_matches('#').replace("**", "").trim().trim_end_matches(':').to_string())
        .find(|heading| !heading.is_empty() && !PLAIN_HEADINGS.contains(&heading.to_lowercase().as_str()))
}

/// `**Speaker 2** · 1:10`: the speaker and the time.
fn turn_heading(line: &str) -> Option<(String, Millis)> {
    let (speaker, rest) = line.strip_prefix("**")?.split_once("**")?;
    let time = rest.trim().strip_prefix('·')?;
    let speaker = speaker.trim();
    (!speaker.is_empty()).then_some(())?;
    Some((speaker.to_string(), parse_clock(time.trim())?))
}

/// `m:ss` or `h:mm:ss`, as `transcript::clock` writes it.
pub fn parse_clock(text: &str) -> Option<Millis> {
    let parts: Vec<&str> = text.split(':').collect();
    let numbers: Vec<Millis> = parts.iter().map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let seconds = match numbers[..] {
        [m, s] if s < 60 => m * 60 + s,
        [h, m, s] if m < 60 && s < 60 => h * 3_600 + m * 60 + s,
        _ => return None,
    };
    Some(seconds * 1_000)
}

/// A date and time, as in a meeting's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct When {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

pub(super) const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub(super) const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl When {
    /// From the name the app gives a meeting: `Meeting 2026-12-12 05.23`.
    pub fn from_name(name: &str) -> Option<Self> {
        let rest = name.strip_prefix("Meeting ")?;
        let (date, time) = rest.trim().split_once(' ')?;
        let mut date = date.split('-');
        let (year, month, day) = (date.next()?.parse().ok()?, date.next()?.parse().ok()?, date.next()?.parse().ok()?);
        let (hour, minute) = time.split_once('.')?;
        let (hour, minute) = (hour.parse().ok()?, minute.parse().ok()?);
        let valid = date.next().is_none() && (1..=12).contains(&month) && (1..=31).contains(&day);
        (valid && hour < 24 && minute < 60).then_some(Self { year, month, day, hour, minute })
    }

    /// As in the name the app gives a meeting: `2026-12-12 05.23`.
    pub fn file_minute(self) -> String {
        format!("{:04}-{:02}-{:02} {:02}.{:02}", self.year, self.month, self.day, self.hour, self.minute)
    }

    /// Minutes since 1970, for sorting next to file times.
    pub fn minutes(self) -> i64 {
        // days from the civil date, after Howard Hinnant's algorithm
        let (y, m) = if self.month <= 2 { (self.year - 1, self.month + 9) } else { (self.year, self.month - 3) };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m as i64 + 2) / 5 + self.day as i64 - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        (days * 24 + self.hour as i64) * 60 + self.minute as i64
    }

    /// As in a meeting's file name: `2026-12-12 05.23`.
    pub fn stamp(self) -> String {
        let Self { year, month, day, hour, minute } = self;
        format!("{year}-{month:02}-{day:02} {hour:02}.{minute:02}")
    }

    /// 12 Dec 2026, 05:23
    pub fn show(self) -> String {
        let month = MONTHS[(self.month - 1) as usize];
        format!("{} {month} {}, {:02}:{:02}", self.day, self.year, self.hour, self.minute)
    }
}

/// One meeting's file, read.
#[derive(Clone, Debug)]
pub struct Meeting {
    pub path: PathBuf,
    /// The subfolder it's in, as a path from the meetings folder; None at the top.
    pub folder: Option<String>,
    pub when: Option<When>,
    pub notes: Notes,
    /// What it was about, from its summary.
    topic: Option<String>,
    /// Its summary as it was then, for searching and for a line about it in a list.
    summed: String,
    /// Newest first sorts on this.
    sort: i64,
    /// Its title, date and what was said, folded for searching.
    search: String,
    /// When its notes and summary were last changed, as it was read: unchanged, it needn't be read again.
    stamp: Stamp,
}

/// When a meeting's notes file was changed and how long it is, and when its summary was changed.
type Stamp = (Option<std::time::SystemTime>, u64, Option<std::time::SystemTime>);

fn stamp(path: &Path) -> Stamp {
    let notes = fs::metadata(path).ok();
    let summary = fs::metadata(summary_path(path)).and_then(|m| m.modified()).ok();
    (notes.as_ref().and_then(|m| m.modified().ok()), notes.map_or(0, |m| m.len()), summary)
}

impl Meeting {
    pub fn read(path: &Path, folder: Option<String>) -> Self {
        let stamp = stamp(path);
        let text = fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
        let notes = parse(&text);
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let when = When::from_name(name).or_else(|| notes.title.as_deref().and_then(When::from_name));
        let modified = || {
            let time = fs::metadata(path).and_then(|m| m.modified()).ok()?;
            Some(time.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64 / 60)
        };
        let sort = when.map(When::minutes).or_else(modified).unwrap_or_default();
        let summed = fs::read_to_string(summary_path(path)).unwrap_or_default();
        let topic = topic(&summed);
        let mut meeting =
            Self { path: path.to_path_buf(), folder, when, notes, topic, summed, sort, search: String::new(), stamp };
        meeting.search = meeting.searched();
        meeting
    }

    /// Everything a search looks through, folded: one line each, so words don't run into each other.
    fn searched(&self) -> String {
        let notes = &self.notes;
        let mut all = vec![self.title()];
        all.extend(self.when.map(When::show));
        // and with the month in full, `12 December 2026`
        all.extend(self.when.map(|w| format!("{} {} {}", w.day, MONTH_NAMES[(w.month - 1) as usize], w.year)));
        // as the file name has it, `2026-12-12`
        all.extend(self.when.map(|w| format!("{}-{:02}-{:02}", w.year, w.month, w.day)));
        all.extend(self.folder.clone());
        all.extend(notes.place.map(|place| place.name().to_string()));
        all.extend(summary_lines(&self.summed).map(|line| line.text));
        all.extend(notes.before.iter().cloned());
        all.extend(notes.mine.iter().cloned());
        for turn in &notes.turns {
            all.push(turn.speaker.clone());
            all.extend(turn.paragraphs.iter().cloned());
        }
        all.extend(notes.heard_twice.iter().map(|copy| copy.text.clone()));
        for section in &notes.sections {
            all.push(section.heading.clone());
            all.extend(section.paragraphs.iter().cloned());
        }
        fold(&all.join("\n"))
    }

    /// Whether every word of `query` is in its title, date or what was said, whatever the case. An empty query
    /// matches everything.
    pub fn matches(&self, query: &str) -> bool {
        fold(query).split_whitespace().all(|word| self.search.contains(word))
    }

    /// What its summary says, a line each, without headings.
    pub fn summed(&self) -> impl Iterator<Item = String> + '_ {
        summary_lines(&self.summed).filter(|line| line.kind != Kind::Heading).map(|line| line.text)
    }

    /// Its summary as it was last read, empty with none.
    pub fn summary_read(&self) -> &str {
        &self.summed
    }

    /// Who said they'd do what after it, as its summary has it.
    pub fn next_steps(&self) -> Vec<(String, String)> {
        voice_notes::summary::next_steps(&self.summed)
    }

    /// What came of it in one line: the first thing its summary says.
    pub fn gist(&self) -> Option<String> {
        self.summed().next()
    }

    /// Whether every word of `query` was said in it, by anyone.
    pub fn was_said(&self, query: &str) -> bool {
        let said = |word: &str| {
            let mut lines = self.notes.turns.iter().flat_map(|turn| &turn.paragraphs).chain(&self.notes.before);
            lines.any(|line| fold(line).contains(word))
        };
        fold(query).split_whitespace().all(said)
    }

    /// The title someone gave it, if they did: not the date it was named with.
    pub fn named(&self) -> Option<&str> {
        self.notes.title.as_deref().filter(|title| When::from_name(title).is_none())
    }

    /// When it was, or when its file last changed if its name doesn't say.
    pub fn at(&self) -> When {
        self.when.unwrap_or_else(|| When::from_minutes(self.sort))
    }

    /// Keeps what the person wrote themselves, in place of what they had.
    pub fn write_mine(&self, mine: &[String]) -> io::Result<()> {
        let text =
            String::from_utf8(fs::read(&self.path)?).map_err(|_| io::Error::other("the notes aren't plain text"))?;
        write_whole(&self.path, &with_mine(&text, mine))
    }

    /// Gives it a title, in the file's `# ` heading; an empty one gives back the name it was saved with. The file
    /// keeps its name, so its date, summary and place in answers stay as they were.
    pub fn rename(&self, title: &str) -> io::Result<()> {
        let bytes = fs::read(&self.path)?;
        // strictly: a stray byte elsewhere in the notes mustn't be quietly rewritten
        let text = String::from_utf8(bytes).map_err(|_| io::Error::other("the notes aren't plain text"))?;
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let title = one_line(title);
        let renamed = with_title(&text, if title.is_empty() { &stem } else { &title });
        write_whole(&self.path, &renamed)
    }

    /// Gives a speaker another name, in all their turns and in the summary. A name the notes can't hold, or use for
    /// something else ("You"), changes nothing.
    pub fn name_speaker(&self, from: &str, to: &str) -> io::Result<()> {
        let Some(to) = voice_core::names::clean(to) else {
            return Err(io::Error::other("that can't be used as a name"));
        };
        let text =
            String::from_utf8(fs::read(&self.path)?).map_err(|_| io::Error::other("the notes aren't plain text"))?;
        write_whole(&self.path, &with_speaker(&text, from, &to))?;
        match self.summary() {
            // "them" is also just a word
            Some(summary) if from != "Them" => {
                write_whole(&self.summary_path(), &(with_name(&summary, from, &to) + "\n"))
            }
            _ => Ok(()),
        }
    }

    /// Its heading; while that's only the date the app named it with, what its summary says it was about.
    pub fn title(&self) -> String {
        match (self.named(), self.when) {
            (Some(title), _) => title.to_string(),
            (None, Some(_)) => self.topic.clone().unwrap_or_else(|| "Meeting".into()),
            (None, None) => self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    /// As it's found in a list: its name there, who else was in it when that doesn't say, and what it was about. A call
    /// with one other person goes by their name, unless it was given a title.
    pub fn listed(&self) -> (String, Option<String>, Option<String>) {
        let about = || self.topic.clone().or_else(|| self.gist());
        match (self.named(), self.notes.one_other(), self.notes.place) {
            (None, Some(Some(name)), _) => (name.to_string(), None, about()),
            (None, Some(None), Some(place)) => (place.call().to_string(), None, about()),
            (_, Some(None), _) => (self.title(), None, self.gist()),
            _ => {
                let (named, unnamed) = self.notes.others();
                let people = (!named.is_empty() || unnamed > 0).then(|| self.notes.people()).flatten();
                (self.title(), people, self.gist())
            }
        }
    }

    /// About how long it ran: `under a minute`, `12 min`, `1 h 5 min`; `empty`, or `no times` for a file without turns.
    pub fn length(&self) -> String {
        if self.notes.is_empty() {
            return "empty".into();
        }
        let ran = match self.notes.length() {
            Some(ran) if !self.notes.turns.is_empty() => ran,
            _ => return "no times".into(),
        };
        // to the nearest minute: 2:50 is about 3
        match (ran + 30_000) / 60_000 {
            _ if ran < 60_000 => "under a minute".into(),
            m if m < 60 => format!("{m} min"),
            m if m % 60 == 0 => format!("{} h", m / 60),
            m => format!("{} h {} min", m / 60, m % 60),
        }
    }

    pub fn summary_path(&self) -> PathBuf {
        summary_path(&self.path)
    }

    /// The summary beside the notes, if one has been written.
    pub fn summary(&self) -> Option<String> {
        let text = fs::read_to_string(self.summary_path()).ok()?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    }
}

/// `Meeting 2026-12-12 05.23.md` to `Meeting 2026-12-12 05.23.summary.md`.
pub fn summary_path(notes: &Path) -> PathBuf {
    let name = notes.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.strip_suffix(".md").unwrap_or(&name);
    notes.with_file_name(format!("{stem}{SUMMARY}"))
}

/// Writes a file whole or not at all: beside it, hidden, then put in its place.
pub(crate) fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.renaming"));
    fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// The notes with every turn of `from` headed `to`; what was said stays as it was.
fn with_speaker(text: &str, from: &str, to: &str) -> String {
    let rename = |line: &str| match turn_heading(line.trim_end()) {
        Some((speaker, _)) if speaker == from => line.replacen(from, to, 1),
        _ => line.to_string(),
    };
    text.split_inclusive('\n').map(rename).collect()
}

/// The text with the name `from` as `to`, where it stands on its own: "Speaker 1" isn't in "Speaker 12".
fn with_name(text: &str, from: &str, to: &str) -> String {
    let (mut named, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(from) {
        let (before, after) = (&rest[..at], &rest[at + from.len()..]);
        let apart = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        // what came just before is in `named` when the last match ended there
        let alone = apart(before.chars().next_back().or(named.chars().next_back())) && apart(after.chars().next());
        named += before;
        named += if alone { to } else { from };
        rest = after;
    }
    named + rest
}

/// A title as one line: line breaks and runs of spaces become one space.
pub fn one_line(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The notes with `title` as their `# ` heading: the first line's replaced if it's a heading, else one goes on top.
/// Everything else is kept as it was, line endings too.
pub fn with_title(text: &str, title: &str) -> String {
    let heading = format!("# {}", one_line(title));
    // the first line with something on it
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if !line.trim().is_empty() {
            break;
        }
        start += line.len();
    }
    let rest = &text[start..];
    let line = rest.split_inclusive('\n').next().unwrap_or_default();
    if line.trim_start().starts_with("# ") {
        let end = line.trim_end_matches(['\n', '\r']).len();
        format!("{}{heading}{}", &text[..start], &text[start + end..])
    } else if text.trim().is_empty() {
        format!("{heading}\n")
    } else {
        format!("{heading}\n\n{text}")
    }
}

/// Text as a search sees it: lowercase, whatever the script, and the Hindi and Bangla letters that can be typed two
/// ways (`ड़` as one letter, or `ड` and a dot below) always the two-part way, with the invisible joiners left out.
pub fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        // from Unicode's canonical decompositions, for Devanagari and Bengali
        let parts: &[char] = match letter {
            '\u{200c}' | '\u{200d}' => &[],
            '\u{0929}' => &['\u{0928}', '\u{093c}'],
            '\u{0931}' => &['\u{0930}', '\u{093c}'],
            '\u{0934}' => &['\u{0933}', '\u{093c}'],
            '\u{0958}' => &['\u{0915}', '\u{093c}'],
            '\u{0959}' => &['\u{0916}', '\u{093c}'],
            '\u{095a}' => &['\u{0917}', '\u{093c}'],
            '\u{095b}' => &['\u{091c}', '\u{093c}'],
            '\u{095c}' => &['\u{0921}', '\u{093c}'],
            '\u{095d}' => &['\u{0922}', '\u{093c}'],
            '\u{095e}' => &['\u{092b}', '\u{093c}'],
            '\u{095f}' => &['\u{092f}', '\u{093c}'],
            '\u{09cb}' => &['\u{09c7}', '\u{09be}'],
            '\u{09cc}' => &['\u{09c7}', '\u{09d7}'],
            '\u{09dc}' => &['\u{09a1}', '\u{09bc}'],
            '\u{09dd}' => &['\u{09a2}', '\u{09bc}'],
            '\u{09df}' => &['\u{09af}', '\u{09bc}'],
            other => {
                folded.push(other);
                continue;
            }
        };
        folded.extend(parts);
    }
    folded
}

/// Which of `meetings` match `query`, as places in it, in order.
pub fn matching(meetings: &[Meeting], query: &str) -> Vec<usize> {
    meetings.iter().enumerate().filter(|(_, m)| m.matches(query)).map(|(n, _)| n).collect()
}

/// Every meeting under `root` and the folders inside it, newest first.
pub fn list(root: &Path) -> Vec<Meeting> {
    list_again(root, Vec::new())
}

/// As [`list`], reading again only the meetings in `before` whose notes or summary changed since it was read.
pub fn list_again(root: &Path, before: Vec<Meeting>) -> Vec<Meeting> {
    let mut before: HashMap<PathBuf, Meeting> = before.into_iter().map(|m| (m.path.clone(), m)).collect();
    let mut meetings = Vec::new();
    gather(root, None, &mut before, &mut meetings);
    meetings.sort_by(|a, b| b.sort.cmp(&a.sort).then(a.path.cmp(&b.path)));
    meetings
}

fn gather(dir: &Path, folder: Option<String>, before: &mut HashMap<PathBuf, Meeting>, meetings: &mut Vec<Meeting>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // a link isn't followed: one back up to a folder above would go round for good
        let Ok(kind) = entry.file_type() else { continue };
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            let inner = match &folder {
                Some(outer) => format!("{outer}/{name}"),
                None => name,
            };
            gather(&path, Some(inner), before, meetings);
        } else if name.ends_with(".md") && !name.ends_with(SUMMARY) {
            let kept = before.remove(&path).filter(|m| m.folder == folder && m.stamp == stamp(&path));
            meetings.push(kept.unwrap_or_else(|| Meeting::read(&path, folder.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_the_call_was_stays_with_the_notes_and_out_of_them() {
        let call = InCall { from: Some(62_000), ..Default::default() };
        let nobody = InCall { nobody_came: true, ..Default::default() };
        assert_eq!(parse(&with_call("# Sync\n\n<!-- 1:00 long -->\n", nobody)).call, nobody);
        let text = with_call(&with_length("# Sync\n\n**You** · 0:00\nHi.\n", 60_000), call);
        assert_eq!((parse(&text).call, parse(&text).before.len(), parse(&text).turns.len()), (call, 0, 1));
        assert_eq!(voice_notes::Meeting::parse(Path::new("x.md"), &text, "x").call, call, "the summary reads it too");
        assert_eq!(with_call("# Sync\n\n<!-- 1:00 long -->\n", InCall::default()), "# Sync\n\n<!-- 1:00 long -->\n");
    }

    #[test]
    fn who_was_invited_stays_with_the_notes_and_out_of_them() {
        let people = ["Riley Chen".to_string(), "Ana Ruiz".to_string()];
        let text = with_invited(&with_length("# Sync\n\n**You** · 0:00\nHi.\n", 60_000), &people);
        assert!(text.contains(" long -->\n<!-- invited: Riley Chen; Ana Ruiz -->\n"), "{text}");
        let notes = parse(&unfinished(&text));
        assert_eq!((notes.invited, notes.unfinished, notes.before.len()), (people.to_vec(), true, 0));
        assert_eq!(with_invited("# Sync\n\n<!-- 1:00 long -->\n", &[]), "# Sync\n\n<!-- 1:00 long -->\n");
    }

    #[cfg(unix)]
    #[test]
    fn only_a_changed_meeting_is_read_again_and_links_are_not_followed() {
        let root = std::env::temp_dir().join(format!("loudpaper-list-again-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Work")).unwrap();
        fs::write(root.join("Meeting 2026-12-12 04.45.md"), "# Prices\n").unwrap();
        fs::write(root.join("Work/Meeting 2026-12-13 09.00.md"), "# Stand-up\n").unwrap();
        std::os::unix::fs::symlink(&root, root.join("Work/Loop")).unwrap();
        let first = list(&root);
        assert_eq!(first.len(), 2, "the loop isn't gone round");
        let mut marked = first.clone();
        marked.iter_mut().for_each(|m| m.topic = Some("kept".into()));
        // one changed, by length, as a write within the same instant would be
        fs::write(root.join("Work/Meeting 2026-12-13 09.00.md"), "# Stand-up, longer\n").unwrap();
        let again = list_again(&root, marked);
        let topic = |name: &str| again.iter().find(|m| m.path.ends_with(name)).and_then(|m| m.topic.clone());
        assert_eq!(topic("Meeting 2026-12-12 04.45.md").as_deref(), Some("kept"), "not read again");
        assert_eq!(topic("Meeting 2026-12-13 09.00.md"), None, "read again");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_speaker_gets_a_name_everywhere_but_in_what_was_said() {
        let text = "# T\n\n**Speaker 1** · 0:03\nSpeaker 1 is loud\n\n**Speaker 12** · 0:09\nHi\n\n**Speaker 1** · 1:00\nBye\n";
        assert_eq!(
            with_speaker(text, "Speaker 1", "Riley"),
            "# T\n\n**Riley** · 0:03\nSpeaker 1 is loud\n\n**Speaker 12** · 0:09\nHi\n\n**Riley** · 1:00\nBye\n"
        );
        assert_eq!(
            with_name("- Speaker 1 and Speaker 12: Speaker 1's plan", "Speaker 1", "Riley"),
            "- Riley and Speaker 12: Riley's plan"
        );
    }

    #[test]
    fn a_name_someone_else_in_the_meeting_has() {
        let notes = parse("# T\n\n**You** · 0:03\nHi\n\n**Speaker 2** · 0:05\nHi\n\n**Elif** · 0:09\nHello\n");
        assert_eq!(notes.other_speaker("Speaker 2", "elif").as_deref(), Some("Elif"));
        assert_eq!(notes.other_speaker("Speaker 2", "Ravi"), None);
        assert_eq!(notes.other_speaker("Elif", "ELIF"), None, "only its capitals change");
    }

    #[test]
    fn turns_with_their_speakers_and_times() {
        let notes = parse(
            "# Meeting 2026-12-12 05.23\n\n**You** · 0:03\nHi, can you hear me?\n\n**Speaker 2** · 1:10\nYes.\n\n\
             **You** · 1:02:03\nGood.\n",
        );
        assert_eq!(notes.title.as_deref(), Some("Meeting 2026-12-12 05.23"));
        let turns: Vec<(&str, Millis, usize)> =
            notes.turns.iter().map(|t| (t.speaker.as_str(), t.at, t.paragraphs.len())).collect();
        assert_eq!(turns, [("You", 3_000, 1), ("Speaker 2", 70_000, 1), ("You", 3_723_000, 1)]);
        assert!(notes.turns[0].is_you() && !notes.turns[1].is_you());
        assert_eq!(notes.turns[1].paragraphs, ["Yes."]);
        assert!(notes.before.is_empty() && notes.heard_twice.is_empty() && notes.sections.is_empty());
        assert_eq!(notes.length(), Some(3_723_000));
    }

    #[test]
    fn how_long_it_ran_is_kept_under_the_title_and_never_read_as_something_said() {
        let said = "# Meeting 2026-12-12 05.23\n\n**You** · 0:03\nHi.\n\n**Speaker 1** · 2:42\nBye.\n";
        let text = with_length(said, 179_400);
        assert!(text.starts_with("# Meeting 2026-12-12 05.23\n\n<!-- 2:59 long -->\n\n**You** · 0:03\n"), "{text}");
        assert_eq!(parse(said).length(), Some(162_000), "notes that don't say: when the last turn began");
        // still there, and still only that, after everything the window does to a file
        let changed = with_mine(&with_speaker(&with_title(&text, "Plan"), "Speaker 1", "Ravi"), &["ask Ravi".into()]);
        let (notes, plain) = (parse(&changed), parse(said));
        assert_eq!((notes.length(), notes.mine.len(), notes.before.len()), (Some(179_000), 1, 0));
        assert_eq!(notes.turns.len(), plain.turns.len());
        assert!(notes.turns.iter().all(|turn| turn.paragraphs.len() == 1));
        let read = voice_notes::meeting::Meeting::parse(Path::new("a.md"), &changed, "a");
        assert_eq!((read.title.as_str(), read.lines.len(), read.typed.len()), ("Plan", 2, 1));
        assert!(parse(&with_length("# T\n", 5_000)).is_empty(), "nothing was said in it");

        let dir = scratch("length");
        let shown = |ran| {
            let path = dir.join("Meeting 2026-12-12 05.23.md");
            fs::write(&path, with_length(said, ran)).unwrap();
            Meeting::read(&path, None).length()
        };
        assert_eq!(
            [59_000, 60_000, 179_000, 180_300, 3_590_000, 3_900_000].map(shown),
            ["under a minute", "1 min", "3 min", "3 min", "1 h", "1 h 5 min"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_turn_keeps_each_stretch_of_speech_as_its_own_paragraph() {
        let notes = parse(
            "# Call\n\n**Them** · 0:07\nThanks for joining.\nSounds good, I finished the pricing page.\n\n\
             A line after a blank, added by hand.\n",
        );
        assert_eq!(notes.turns.len(), 1);
        assert_eq!(
            notes.turns[0].paragraphs,
            [
                "Thanks for joining.",
                "Sounds good, I finished the pricing page.",
                "A line after a blank, added by hand."
            ]
        );
    }

    #[test]
    fn the_heard_twice_list_is_kept_apart_from_the_turns() {
        let notes = parse(
            "# Call\n\n**You** · 0:00\nHello.\n\n## Heard twice\n\nThe microphone also picked up the other side from \
             the speakers. These copies are left out above:\n\n- 0:12 Can you hear me?\n- 1:05 Yes.\n- odd one\n",
        );
        assert_eq!(notes.turns.len(), 1);
        assert_eq!(notes.turns[0].paragraphs, ["Hello."], "the explanation stays out of the last turn");
        assert_eq!(
            notes.heard_twice,
            [
                HeardTwice { at: Some(12_000), text: "Can you hear me?".into() },
                HeardTwice { at: Some(65_000), text: "Yes.".into() },
                HeardTwice { at: None, text: "odd one".into() },
            ]
        );
        assert!(notes.sections.is_empty());
        assert_eq!(notes.length(), Some(65_000));
    }

    #[test]
    fn a_meeting_where_nothing_was_said() {
        let notes = parse("# Meeting 2026-12-12 04.53\n");
        assert_eq!(notes.title.as_deref(), Some("Meeting 2026-12-12 04.53"));
        assert!(notes.is_empty());
        assert_eq!(notes.length(), None);
        assert!(parse("").is_empty());
    }

    #[test]
    fn a_malformed_file_comes_back_as_plain_text() {
        let notes = parse("just some text\n**You** 0:03\n**You** · soon\n** · 0:01\n# Late heading\n## Other\nmore\n");
        assert_eq!(notes.title, None);
        assert!(notes.turns.is_empty(), "no header with a speaker and a time");
        assert_eq!(notes.before, ["just some text", "**You** 0:03", "**You** · soon", "** · 0:01", "# Late heading"]);
        assert_eq!(notes.sections, [Section { heading: "Other".into(), paragraphs: vec!["more".into()] }]);
        // text before the first turn, then turns
        let notes = parse("stray\n**You** · 0:01\nhi\n");
        assert_eq!((notes.before.len(), notes.turns.len()), (1, 1));
    }

    #[test]
    fn clocks_read_back_as_transcript_writes_them() {
        assert_eq!(parse_clock("0:00"), Some(0));
        assert_eq!(parse_clock("12:34"), Some(754_000));
        assert_eq!(parse_clock("1:02:03"), Some(3_723_000));
        for bad in ["", "5", "1:60", "a:00", "1:2:3:4", "-1:00"] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_meetings_name_gives_its_date() {
        let when = When::from_name("Meeting 2026-12-12 05.23").unwrap();
        assert_eq!(when.show(), "12 Dec 2026, 05:23");
        assert_eq!(When::from_name("Meeting 2026-13-12 05.23"), None);
        assert_eq!(When::from_name("Launch plan"), None);
        assert_eq!(When { year: 1970, month: 1, day: 1, hour: 0, minute: 1 }.minutes(), 1);
        assert!(when.minutes() > When::from_name("Meeting 2026-12-11 23.59").unwrap().minutes());
    }

    #[test]
    fn the_summary_sits_beside_the_notes() {
        let path = Path::new("/m/Work/Meeting 2026-12-12 05.23.md");
        assert_eq!(summary_path(path), Path::new("/m/Work/Meeting 2026-12-12 05.23.summary.md"));
    }

    #[test]
    fn a_folder_lists_newest_first_with_those_in_folders_inside_it() {
        let root = std::env::temp_dir().join(format!("loudpaper-meetings-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Work")).unwrap();
        let write = |name: &str, text: &str| fs::write(root.join(name), text).unwrap();
        write("Meeting 2026-12-10 09.00.md", "# Meeting 2026-12-10 09.00\n\n**You** · 0:03\nOld.\n");
        write("Meeting 2026-12-12 05.23.md", "# Launch plan\n\n**You** · 12:03\nNew.\n");
        write("Meeting 2026-12-12 05.23.summary.md", "Shipped on Friday.\n");
        write("Work/Meeting 2026-12-11 10.00.md", "# Meeting 2026-12-11 10.00\n");
        write("Work/Meeting 2026-12-11 10.00.summary.md", "## Next steps\n- None\n## **Migration**:\n- Saturday\n");
        let meetings = list(&root);
        let names: Vec<String> = meetings.iter().map(Meeting::title).collect();
        assert_eq!(names, ["Launch plan", "Migration", "Meeting"], "what its summary says, for one without a title");
        assert_eq!(meetings.iter().map(Meeting::length).collect::<Vec<_>>(), ["12 min", "empty", "under a minute"]);
        assert_eq!(meetings[1].folder.as_deref(), Some("Work"));
        assert_eq!(meetings[0].summary().as_deref(), Some("Shipped on Friday."));
        assert_eq!(meetings[2].summary(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    /// A scratch folder of its own for a test, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("loudpaper-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_title_takes_the_place_of_the_heading() {
        let notes = "# Meeting 2026-12-12 05.23\n\n**You** · 0:03\nHi.\n";
        assert_eq!(with_title(notes, "Launch plan"), "# Launch plan\n\n**You** · 0:03\nHi.\n");
        // line endings, blank lines on top and stray spaces stay as they were
        assert_eq!(with_title("\r\n# Old\r\n\r\nText\r\n", "New"), "\r\n# New\r\n\r\nText\r\n");
        assert_eq!(with_title("  # Old", "New"), "# New");
        // one line, however it was typed
        assert_eq!(with_title("# Old\n", "  Two\nlines  "), "# Two lines\n");
        // no heading: one goes on top, and a ## section isn't one
        assert_eq!(with_title("**You** · 0:03\nHi.\n", "Call"), "# Call\n\n**You** · 0:03\nHi.\n");
        assert_eq!(with_title("## Heard twice\n", "Call"), "# Call\n\n## Heard twice\n");
        assert_eq!(with_title("", "Call"), "# Call\n");
        assert_eq!(with_title("\n\n", "Call"), "# Call\n");
    }

    #[test]
    fn the_app_a_call_was_in_is_kept_and_a_call_with_one_person_goes_by_their_name() {
        let said =
            |them: &str| format!("# Meeting 2026-12-30 16.29\n\n**You** · 0:00\nHi.\n\n**{them}** · 0:04\nHello.\n");
        for place in CallPlace::ALL {
            let text = with_place(&with_length(&said("Riley Chen"), 60_000), Some(place));
            let notes = parse(&text);
            assert_eq!((notes.place, notes.before.is_empty(), notes.turns.len()), (Some(place), true, 2));
            // out of what the summaries and Ask read, too
            let read = voice_notes::Meeting::parse(Path::new("a.md"), &text, "Meeting 2026-12-30 16.29");
            assert_eq!(read.lines.len(), 2);
        }
        let folder = std::env::temp_dir().join(format!("loudpaper-listed-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Meeting 2026-12-30 16.29.md");
        let listed = |text: String, place| {
            fs::write(&path, with_place(&with_length(&text, 60_000), place)).unwrap();
            let meeting = Meeting::read(&path, None);
            assert_eq!(meeting.matches("whatsapp"), place == Some(CallPlace::WhatsApp));
            (meeting.listed(), meeting.notes.unknown())
        };
        fs::write(summary_path(&path), "## The price list\n\n- Riley sends it by Thursday\n").unwrap();
        let whatsapp = Some(CallPlace::WhatsApp);
        let about = Some("The price list".to_string());
        assert_eq!(listed(said("Riley Chen"), whatsapp), (("Riley Chen".into(), None, about.clone()), None));
        assert_eq!(listed(said("Them"), whatsapp), (("WhatsApp call".into(), None, about), Some(1)));
        // not known where: what it was about says more than "Meeting"
        assert_eq!(listed(said("Speaker 1"), None).0.0, "The price list");
        // a title someone gave it stays, with who was there beside it
        let titled = said("Riley Chen").replace("Meeting 2026-12-30 16.29", "Prices");
        assert_eq!(listed(titled, whatsapp).0.0, "Prices");
        let three = said("Riley Chen") + "\n**Dev Patel** · 0:09\nHey.\n";
        assert_eq!(listed(three, whatsapp).0.1.as_deref(), Some("Riley Chen and Dev Patel"));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_title_changes_nothing_else_the_notes_are_read_for() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../notes/tests/fixtures/Meetings");
        let mut seen = 0;
        for folder in ["Clients", "Team"] {
            for entry in fs::read_dir(fixtures.join(folder)).unwrap() {
                let path = entry.unwrap().path();
                let text = fs::read_to_string(&path).unwrap();
                let titled = with_title(&text, "সাপ্তাহিক মিটিং · साप्ताहिक बैठक");
                let (before, after) = (parse(&text), parse(&titled));
                assert_eq!(after.title.as_deref(), Some("সাপ্তাহিক মিটিং · साप्ताहिक बैठक"));
                assert_eq!(Notes { title: before.title.clone(), ..after }, before, "{}", path.display());
                // and as the summaries and Ask read them
                let stem = path.file_stem().unwrap().to_str().unwrap();
                let (was, now) = (
                    voice_notes::Meeting::parse(&path, &text, stem),
                    voice_notes::Meeting::parse(&path, &titled, stem),
                );
                assert_eq!(now.title, "সাপ্তাহিক মিটিং · साप्ताहिक बैठक");
                assert_eq!((now.lines, now.day, now.minute), (was.lines, was.day, was.minute), "{}", path.display());
                seen += 1;
            }
        }
        assert!(seen > 0);
    }

    #[test]
    fn a_meeting_is_renamed_in_its_file_and_back_to_its_date() {
        let dir = scratch("rename");
        let path = dir.join("Meeting 2026-12-12 06.30.md");
        fs::write(&path, "# Meeting 2026-12-12 06.30\n\n**You** · 0:03\nHi.\n").unwrap();
        let meeting = Meeting::read(&path, None);
        assert_eq!((meeting.named(), meeting.title()), (None, "Meeting".into()));

        meeting.rename("  Launch\nplan ").unwrap();
        let meeting = Meeting::read(&path, None);
        assert_eq!(meeting.named(), Some("Launch plan"));
        assert_eq!(meeting.title(), "Launch plan");
        assert_eq!(meeting.notes.turns.len(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Launch plan\n\n**You** · 0:03\nHi.\n");
        let names: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["Meeting 2026-12-12 06.30.md"], "the file keeps its name, and nothing is left beside it");

        // an empty title gives back the name it was saved with
        meeting.rename(" ").unwrap();
        let meeting = Meeting::read(&path, None);
        assert_eq!((meeting.named(), meeting.title()), (None, "Meeting".into()));
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Meeting 2026-12-12 06.30\n\n**You** · 0:03\nHi.\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn notes_that_arent_plain_text_are_not_rewritten() {
        let dir = scratch("rename-bytes");
        let path = dir.join("Meeting 2026-12-12 06.30.md");
        let bytes = b"# Meeting 2026-12-12 06.30\n\n**You** \xc2\xb7 0:01\nHello \xff there.\n";
        fs::write(&path, bytes).unwrap();
        assert!(Meeting::read(&path, None).rename("Call").is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn meeting(name: &str, text: &str) -> Meeting {
        let mut meeting = Meeting {
            topic: None,
            summed: String::new(),
            path: PathBuf::from(format!("/m/{name}.md")),
            folder: Some("Team".into()),
            when: When::from_name(name),
            notes: parse(text),
            sort: 0,
            search: String::new(),
            stamp: (None, 0, None),
        };
        meeting.search = meeting.searched();
        meeting
    }

    #[test]
    fn a_search_finds_titles_dates_and_what_was_said_whatever_the_case() {
        let launch =
            meeting("Meeting 2026-12-12 06.30", "# Launch Plan\n\n**You** · 0:03\nThe PRICING page is done.\n");
        let standup =
            meeting("Meeting 2026-11-02 09.15", "# Meeting 2026-11-02 09.15\n\n**Speaker 2** · 0:01\nBugs.\n");
        let both = [launch, standup];
        let found = |query: &str| matching(&both, query);
        assert_eq!(found(""), [0, 1]);
        assert_eq!(found("   "), [0, 1]);
        assert_eq!(found("launch"), [0]);
        assert_eq!(found("LAUNCH plan"), [0]);
        assert_eq!(found("pricing"), [0], "what was said");
        assert_eq!(found("Pricing page"), [0], "every word, anywhere");
        assert_eq!(found("pricing bugs"), [0; 0], "every word, in the same meeting");
        assert_eq!(found("12 dec"), [0], "the date as shown");
        assert_eq!(found("nov"), [1]);
        assert_eq!(found("2 november"), [1], "the month in full");
        assert_eq!(found("2026-11-02"), [1], "the date as the file has it");
        assert_eq!(found("speaker 2"), [1]);
        assert_eq!(found("team"), [0, 1], "the folder");
        assert_eq!(found("zebra"), [0; 0]);
    }

    #[test]
    fn a_search_finds_bangla_and_hindi() {
        let bangla = meeting("Meeting 2026-12-12 06.30", "# সাপ্তাহিক মিটিং\n\n**You** · 0:03\nআমরা শুক্রবার লঞ্চ করব।\n");
        let hindi = meeting(
            "Meeting 2026-12-11 10.00",
            "# Meeting 2026-12-11 10.00\n\n**You** · 0:03\nहम शुक्रवार को Launch करेंगे।\n",
        );
        let both = [bangla, hindi];
        let found = |query: &str| matching(&both, query);
        assert_eq!(found("মিটিং"), [0], "the title");
        assert_eq!(found("শুক্রবার"), [0]);
        assert_eq!(found("शुक्रवार"), [1]);
        assert_eq!(found("शुक्रवार LAUNCH"), [1], "mixed with English, whatever its case");
        // the same letter typed two ways: one character, or a letter and a dot below it
        let typed = meeting("Meeting 2026-12-10 10.00", "# Meeting 2026-12-10 10.00\n\n**You** · 0:03\nবড়ো আর पढ़ाई\n");
        let one = [typed];
        assert_eq!(matching(&one, "\u{09ac}\u{09a1}\u{09bc}\u{09cb}"), [0], "বড়ো with ড় and ো in two parts");
        assert_eq!(matching(&one, "\u{09ac}\u{09dc}\u{09c7}\u{09be}"), [0], "বড়ো with ড় as one");
        assert_eq!(matching(&one, "\u{092a}\u{095d}\u{093e}\u{0908}"), [0], "पढ़ाई with ढ़ as one");
        assert_eq!(matching(&one, "\u{092a}\u{0922}\u{093c}\u{093e}\u{0908}"), [0], "पढ़ाई with ढ़ in two parts");
        assert_eq!(fold("ব\u{200d}ড়"), fold("বড়"), "joiners don't count");
    }

    #[test]
    fn who_else_was_there() {
        let people = |speakers: &[&str]| {
            let said: String = speakers.iter().map(|who| format!("**{who}** · 0:01\nHi.\n\n")).collect();
            parse(&said).people()
        };
        assert_eq!(people(&["You", "Elif", "Ravi", "Elif", "Oskar"]).as_deref(), Some("Elif, Ravi and Oskar"));
        assert_eq!(people(&["Them", "You"]).as_deref(), Some("One other person"));
        assert_eq!(people(&["Speaker 1", "Speaker 2", "Speaker 1"]).as_deref(), Some("2 other people"));
        assert_eq!(people(&["Ravi", "Speaker 2"]).as_deref(), Some("Ravi and one other"));
        assert_eq!(people(&["You"]).as_deref(), Some("Only you"));
        assert_eq!(people(&[]), None);
    }

    #[test]
    fn what_the_person_wrote_is_kept_with_the_notes() {
        let dir = scratch("mine");
        let path = dir.join("Meeting 2026-12-12 06.30.md");
        let said = "# Plan\n\n**You** · 0:03\nHi.\n\n## Heard twice\n\nCopies:\n\n- 0:12 Yes.\n";
        fs::write(&path, said).unwrap();
        let write = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
            Meeting::read(&path, None).write_mine(&lines).unwrap();
            Meeting::read(&path, None)
        };
        let meeting = write(&["keep the old photos", " ", "## only for groups"]);
        assert_eq!(meeting.notes.mine, ["keep the old photos", "## only for groups"]);
        assert_eq!((meeting.notes.turns.len(), meeting.notes.heard_twice.len()), (1, 1));
        assert!(meeting.notes.sections.is_empty() && meeting.matches("GROUPS"));
        assert_eq!(write(&["another"]).notes.mine, ["another"]);
        assert!(write(&[]).notes.mine.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), said);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn notes_still_being_recorded_say_so_under_their_length() {
        let made = with_length("# Standup\n\n**You** · 0:01\nHello\n", 162_000);
        let going = unfinished(&made);
        assert!(going.starts_with("# Standup\n\n<!-- 2:42 long -->\n<!-- still being recorded -->\n"), "{going}");
        let notes = parse(&going);
        assert!(notes.unfinished && notes.before.is_empty());
        assert_eq!((notes.ran, notes.turns.len()), (Some(162_000), 1));
        assert!(!parse(&made).unfinished);
    }
}
