// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The to-do list, a small text file beside the settings, only on this computer: what the person added, and what they
//! kept of what they said they'd do in meetings. A meeting's are asked about once its summary is there, and are on the
//! list only once kept. Loudpaper and the server AI apps talk to both change the file, so each change reads it again
//! first, one at a time.

use crate::{
    day::{Day, today},
    summary::next_steps,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::Path,
};

pub const FILE: &str = "To do.txt";
/// How long after a meeting from before they were asked about, in days, what was said in it is still to do.
pub const DAYS: i64 = 14;
/// In a meeting's place, for one they added themselves.
pub const OWN: &str = "Own";
/// Between a to-do and the words that sound like it's done.
const HEARD: &str = " ← “";
/// The most remembered of those done or not wanted: far more than two weeks have.
const REMEMBERED: usize = 300;

/// A to-do of a meeting's: its notes' file's name, which stays when it's renamed or moved, and what's to be done.
pub type Step = (String, String);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// What they added themselves, newest first.
    pub own: Vec<String>,
    /// What they kept of the meetings', newest first.
    pub kept: Vec<Step>,
    pub done: Vec<Step>,
    /// The day each was done, for those since 30 December 2026.
    pub done_on: BTreeMap<Step, Day>,
    pub unwanted: Vec<Step>,
    /// Ticked by an AI app and not yet seen by the person; no meeting for one of their own.
    pub ticked: Vec<(Option<String>, String)>,
    /// Those of `kept` that something said in a later meeting sounds like having done, with those words: to ask about.
    pub maybe: Vec<(Step, String)>,
    /// Those of `kept` that somebody else is to do.
    pub waits: Vec<Step>,
    /// Meetings from this minute on, "2026-12-30 16.30", are asked about. What was said in earlier ones was put on the
    /// list without asking, and stays.
    pub asks_from: Option<String>,
}

/// Where one of a meeting's next steps stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not answered yet.
    Asked,
    Listed,
    Over,
}

/// Whether what a line of the summary says is to be done by the person: "You", in the languages it's written in.
pub fn is_you(who: &str) -> bool {
    matches!(who.to_lowercase().as_str(), "you" | "আপনি" | "आप" | "aap" | "apni")
}

/// What the person said they'd do, as the meeting's summary has it.
pub fn yours(summary: &str) -> Vec<String> {
    next_steps(summary).into_iter().filter(|(who, _)| is_you(who)).map(|(_, what)| what).collect()
}

/// What the summary has to put on the list: that, and what others said they'd do for the person, where the words are there
/// to show it. One a model wrote down without them may be the wrong person's.
pub fn items(summary: &str) -> Vec<String> {
    let is_one = |(who, what): &(String, String)| is_you(who) || crate::yours::origin(summary, what).is_some();
    next_steps(summary).into_iter().filter(is_one).map(|(_, what)| what).collect()
}

/// The minute in a meeting's file name, "Meeting 2026-12-16 11.05".
fn minute(meeting: &str) -> Option<&str> {
    meeting.strip_prefix("Meeting ")?.get(..16)
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl List {
    /// Lines like "- [ ] Call Dev", "- [+] Meeting 2026-12-16 11.05: Send the deck"; any other is left out.
    pub fn parse(text: &str) -> Self {
        let mut list = Self::default();
        for line in text.lines() {
            if let Some(from) = line.strip_prefix("Asks from ") {
                list.asks_from = Some(from.trim().to_string());
            }
            let Some((mark, what)) = line.strip_prefix("- [").and_then(|rest| rest.split_once("] ")) else { continue };
            if mark == " " {
                list.own.extend(Some(what.trim().to_string()).filter(|what| !what.is_empty()));
                continue;
            }
            let Some((meeting, what)) = what.split_once(": ") else { continue };
            let step = (meeting.to_string(), what.trim().to_string());
            if let Some(day) = mark.strip_prefix("x ") {
                let mut parts = day.splitn(3, '-').map(|part| part.parse::<u32>().ok());
                let mut next = || parts.next().flatten();
                if let (Some(year), Some(month), Some(day)) = (next(), next(), next())
                    && let Some(day) = Day::from_civil(year.into(), month, day)
                {
                    list.done_on.insert(step.clone(), day);
                }
                list.done.push(step);
                continue;
            }
            match mark {
                "+" => list.kept.push(step),
                "x" => list.done.push(step),
                "-" => list.unwanted.push(step),
                "w" => list.waits.push(step),
                "?" => {
                    let Some((what, said)) = step.1.rsplit_once(HEARD) else { continue };
                    list.maybe.push(((step.0, what.to_string()), said.trim_end_matches('”').to_string()));
                }
                "ai" => list.ticked.push((Some(step.0).filter(|meeting| meeting != OWN), step.1)),
                _ => {}
            }
        }
        list
    }

    pub fn to_text(&self) -> String {
        let steps = |mark: &str, steps: &[Step]| -> String {
            steps.iter().map(|(meeting, what)| format!("- [{mark}] {meeting}: {what}\n")).collect()
        };
        let ticked = self.ticked.iter().map(|(of, what)| format!("- [ai] {}: {what}\n", of.as_deref().unwrap_or(OWN)));
        let done = |(meeting, what): &Step, on: Option<&Day>| match on.map(|day| day.to_civil()) {
            Some((y, m, d)) => format!("- [x {y}-{m:02}-{d:02}] {meeting}: {what}\n"),
            None => format!("- [x] {meeting}: {what}\n"),
        };
        [
            self.asks_from.iter().map(|from| format!("Asks from {from}\n")).collect(),
            self.own.iter().map(|what| format!("- [ ] {what}\n")).collect(),
            steps("+", &self.kept),
            self.done.iter().map(|step| done(step, self.done_on.get(step))).collect(),
            steps("-", &self.unwanted),
            steps("w", &self.waits),
            ticked.collect::<String>(),
            self.maybe
                .iter()
                .map(|((meeting, what), said)| format!("- [?] {meeting}: {what}{HEARD}{said}”\n"))
                .collect(),
        ]
        .concat()
    }

    /// Empty when there's no file yet.
    pub fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(Self::parse(&String::from_utf8_lossy(&bytes))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// Changes the list in the file at `path` as it is now, and gives it back. One that's there but can't be read is
    /// left alone: written over, everything in it would be lost.
    pub fn change<T>(path: &Path, change: impl FnOnce(&mut Self) -> T) -> io::Result<(Self, T)> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // held until this returns: Loudpaper and an AI app's server may both be changing it
        let lock = File::create(path.with_extension("lock"))?;
        lock.lock()?;
        let before = Self::read(path)?;
        let mut list = before.clone();
        let out = change(&mut list);
        for steps in [&mut list.done, &mut list.unwanted, &mut list.waits] {
            steps.drain(..steps.len().saturating_sub(REMEMBERED));
        }
        if list != before {
            // written whole, then swapped in, so a crash never leaves half a file
            let new = path.with_extension("new");
            fs::write(&new, list.to_text())?;
            fs::rename(new, path)?;
        }
        Ok((list, out))
    }

    /// Where a step of `meeting`'s stands.
    pub fn state(&self, meeting: &str, what: &str) -> State {
        let has = |steps: &[Step]| steps.iter().any(|(of, step)| of == meeting && step == what);
        let ticked = self.ticked.iter().any(|(of, step)| of.as_deref() == Some(meeting) && step == what);
        // a summary may be written with no time in its file's name: then it's asked about
        let earlier = match (&self.asks_from, minute(meeting)) {
            (Some(from), Some(at)) => at < from.as_str(),
            (None, _) => true,
            (_, None) => false,
        };
        match () {
            () if ticked || has(&self.done) || has(&self.unwanted) => State::Over,
            () if earlier || has(&self.kept) => State::Listed,
            () => State::Asked,
        }
    }

    /// What's on the list: their own, what they kept, and what was said in `recent` meetings, each its file's name and
    /// its summary, from before they were asked.
    pub fn open<'a>(&self, recent: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<(Option<String>, String)> {
        let mut open: Vec<(Option<String>, String)> = self.own.iter().map(|what| (None, what.clone())).collect();
        open.extend(self.kept.iter().map(|(meeting, what)| (Some(meeting.clone()), what.clone())));
        for (meeting, summary) in recent {
            for what in yours(summary) {
                let item = (Some(meeting.to_string()), what);
                if self.state(meeting, &item.1) == State::Listed && !open.contains(&item) {
                    open.push(item);
                }
            }
        }
        open
    }

    /// Takes one off the list as done. An AI app's is remembered until the person has seen it.
    pub fn finish(&mut self, meeting: Option<&str>, what: &str, by_ai: bool) {
        if let Some(meeting) = meeting {
            self.not_yet(meeting, what);
        }
        match meeting {
            Some(meeting) => self.kept.retain(|(of, step)| of != meeting || step != what),
            None => self.own.retain(|step| step != what),
        }
        match meeting {
            _ if by_ai => self.ticked.push((meeting.map(str::to_string), what.to_string())),
            _ => self.did((meeting.unwrap_or(OWN).to_string(), what.to_string())),
        }
    }

    fn did(&mut self, step: Step) {
        self.done_on.extend(today().map(|today| (step.clone(), today)));
        self.done.push(step);
    }

    /// They said something that sounds like having done this one: it's asked about, once.
    pub fn heard_done(&mut self, meeting: &str, what: &str, said: &str) {
        let step = (meeting.to_string(), what.to_string());
        if self.kept.contains(&step) && !self.maybe.iter().any(|(other, _)| *other == step) {
            self.maybe.push((step, said.to_string()));
        }
    }

    /// It isn't done, or needn't be asked about any more.
    pub fn not_yet(&mut self, meeting: &str, what: &str) {
        self.maybe.retain(|((of, step), _)| of != meeting || step != what);
    }

    /// Puts a done one back, at `place` among those like it.
    pub fn put_back(&mut self, meeting: Option<&str>, what: &str, place: usize) {
        self.ticked.retain(|(of, step)| of.as_deref() != meeting || step != what);
        self.done.retain(|(of, step)| of != meeting.unwrap_or(OWN) || step != what);
        self.done_on.retain(|(of, step), _| of != meeting.unwrap_or(OWN) || step != what);
        match meeting {
            Some(meeting) => {
                let step = (meeting.to_string(), what.to_string());
                if !self.kept.contains(&step) {
                    self.kept.insert(place.min(self.kept.len()), step);
                }
            }
            None if self.own.iter().any(|own| own == what) => {}
            None => self.own.insert(place.min(self.own.len()), what.to_string()),
        }
    }

    /// The person has seen what an AI app ticked: it stays done.
    pub fn seen(&mut self) {
        for (meeting, what) in std::mem::take(&mut self.ticked) {
            self.did((meeting.unwrap_or(OWN.into()), what));
        }
    }

    /// Somebody else is to do this one of `meeting`'s.
    pub fn is_waiting(&self, meeting: &str, what: &str) -> bool {
        self.waits.iter().any(|(of, step)| of == meeting && step == what)
    }

    /// The answer about a meeting's: these are wanted, in this order, and those aren't.
    pub fn answer(&mut self, meeting: &str, wanted: &[String], unwanted: &[String]) {
        self.unwanted.extend(unwanted.iter().map(|what| (meeting.to_string(), what.clone())));
        for what in wanted.iter().rev().filter(|what| self.state(meeting, what) == State::Asked).collect::<Vec<_>>() {
            self.kept.insert(0, (meeting.to_string(), what.clone()));
        }
    }
}

/// The one on the list an AI app means by `text`: the same words, or, with none, the only one that has them.
pub fn meant<'a>(open: &'a [(Option<String>, String)], text: &str) -> Result<&'a (Option<String>, String), String> {
    let text = text.trim();
    let exact: Vec<_> = open.iter().filter(|(_, what)| same(what, text)).collect();
    let near =
        || open.iter().filter(|(_, what)| what.to_lowercase().contains(&text.to_lowercase())).collect::<Vec<_>>();
    match exact.as_slice() {
        _ if text.is_empty() => Err("Say which to-do, in the words list_to_dos gives.".into()),
        [one] => Ok(one),
        [] => match near().as_slice() {
            [one] => Ok(one),
            [] => Err(format!("There’s no to-do “{text}” on the list. list_to_dos gives what’s there.")),
            _ => Err(format!("More than one to-do has “{text}” in it. Give the whole text of one.")),
        },
        _ => Err(format!("“{text}” is there from more than one meeting. Give its meeting’s id too.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEPS: &str =
        "## Price\n- Up\n## Next steps\n- **You:** send the deck\n- **Ana:** new photos\n- **You:** call Dev";
    const NEW: &str = "Meeting 2026-12-31 10.00";
    const OLD: &str = "Meeting 2026-12-20 10.00";

    fn asking() -> List {
        List { asks_from: Some("2026-12-30 16.30".into()), ..List::default() }
    }

    fn texts(open: Vec<(Option<String>, String)>) -> Vec<String> {
        open.into_iter().map(|(_, what)| what).collect()
    }

    #[test]
    fn a_meetings_are_on_the_list_only_once_wanted() {
        let mut list = asking();
        assert_eq!(yours(STEPS), ["Send the deck", "Call Dev"], "not Ana's");
        assert_eq!(list.state(NEW, "Call Dev"), State::Asked);
        assert_eq!(texts(list.open([(NEW, STEPS)])), [""; 0]);
        // as before, for a meeting from before it asked
        assert_eq!(texts(list.open([(OLD, STEPS)])), ["Send the deck", "Call Dev"]);

        list.answer(NEW, &["Send the deck".into()], &["Call Dev".into()]);
        assert_eq!(texts(list.open([(NEW, STEPS)])), ["Send the deck"]);
        assert_eq!(list.state(NEW, "Call Dev"), State::Over, "not asked twice");
        list.answer(NEW, &["Send the deck".into()], &[]);
        assert_eq!(list.kept.len(), 1, "nor put there twice");
    }

    #[test]
    fn who_waits_for_whom_is_in_the_file() {
        let mut list = asking();
        list.answer(NEW, &["Send the prices".into()], &[]);
        list.waits.push((NEW.into(), "Send the prices".into()));
        let read = List::parse(&list.to_text());
        assert_eq!(read, list);
        assert!(read.is_waiting(NEW, "Send the prices") && !read.is_waiting(OLD, "Send the prices"));
    }

    #[test]
    fn what_an_ai_app_ticks_can_be_put_back_until_its_seen() {
        let mut list = asking();
        list.own = vec!["Book the room".into()];
        list.answer(NEW, &["Send the deck".into()], &[]);
        list.finish(Some(NEW), "Send the deck", true);
        list.finish(None, "Book the room", true);
        assert!(list.open([(NEW, STEPS)]).is_empty());
        list.put_back(None, "Book the room", 0);
        list.put_back(Some(NEW), "Send the deck", 0);
        assert_eq!(texts(list.open([(NEW, STEPS)])), ["Book the room", "Send the deck"]);
        list.finish(Some(NEW), "Send the deck", true);
        list.seen();
        assert!(list.ticked.is_empty());
        assert_eq!(list.state(NEW, "Send the deck"), State::Over);
        // so is one of their own
        list.finish(None, "Book the room", false);
        assert_eq!(list.done.last(), Some(&(OWN.to_string(), "Book the room".to_string())));
        list.put_back(None, "Book the room", 0);
        assert_eq!((list.own.len(), list.done.len()), (1, 1));
        // one from before it asked is put back on the list too
        list.finish(Some(OLD), "Call Dev", false);
        list.put_back(Some(OLD), "Call Dev", 0);
        assert_eq!(texts(list.open([(OLD, STEPS)])), ["Book the room", "Call Dev", "Send the deck"]);
    }

    #[test]
    fn the_file_reads_back_as_it_was_written_and_an_older_ones_too() {
        let step = |what: &str| (NEW.to_string(), what.to_string());
        let list = List {
            own: vec!["Call Dev: today".into()],
            kept: vec![step("Send the deck: both")],
            done: vec![step("Pay")],
            unwanted: vec![step("Sing")],
            ticked: vec![(None, "Book: now".into()), (Some(NEW.into()), "Write".into())],
            ..asking()
        };
        assert_eq!(List::parse(&list.to_text()), list);
        let before = List::parse("a note of mine\n- [ ] \n- [ ] Call Dev\n- [x] Meeting 2026-12-16 11.05: Send it\n");
        assert_eq!((before.own.len(), before.done.len(), before.asks_from), (1, 1, None));
    }

    #[test]
    fn two_programs_changing_it_at_once_lose_nothing() {
        let path = std::env::temp_dir().join(format!("loudpaper-list-{}", std::process::id())).join(FILE);
        let _ = fs::remove_dir_all(path.parent().unwrap());
        std::thread::scope(|scope| {
            for who in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    for n in 0..25 {
                        List::change(path, |list| list.own.push(format!("{who} {n}"))).unwrap();
                    }
                });
            }
        });
        assert_eq!(List::read(&path).unwrap().own.len(), 100);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_ai_app_ticks_only_the_one_it_means() {
        let open = vec![(None, "Call Dev".to_string()), (None, "Call Ana".into()), (Some(NEW.into()), "Pay".into())];
        assert_eq!(meant(&open, " call dev ").unwrap().1, "Call Dev");
        assert_eq!(meant(&open, "Ana").unwrap().1, "Call Ana");
        assert!(meant(&open, "Call").is_err() && meant(&open, "Sleep").is_err() && meant(&open, " ").is_err());
    }

    #[test]
    fn one_that_sounds_done_is_asked_about_until_answered() {
        let step = ("Meeting 2026-12-16 11.05".to_string(), "Send the deck".to_string());
        let mut list = List { kept: vec![step.clone()], ..List::default() };
        list.heard_done(&step.0, &step.1, "I sent the deck.");
        list.heard_done(&step.0, &step.1, "I sent it, the deck.");
        list.heard_done(&step.0, "Call Dev", "I called Dev.");
        assert_eq!(list.maybe, [(step.clone(), "I sent the deck.".to_string())]);
        assert_eq!(List::parse(&list.to_text()), list);
        let mut not_yet = list.clone();
        not_yet.not_yet(&step.0, &step.1);
        assert_eq!((not_yet.maybe.len(), not_yet.kept.len()), (0, 1));
        list.finish(Some(&step.0), &step.1, false);
        assert_eq!((list.maybe.len(), list.kept.len(), list.done.len()), (0, 0, 1));
        assert_eq!(list.done_on.get(&step).copied(), today());
        assert_eq!(List::parse(&list.to_text()), list, "with the day");
        list.put_back(Some(&step.0), &step.1, 0);
        assert!(list.done_on.is_empty());
    }
}
