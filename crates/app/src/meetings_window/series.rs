// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Meetings that come again go to their folder by themselves, once they've said so for one of that name. Each is a line
//! of a small text file beside the settings. Taking one out of the folder, or to another, ends it.

use super::{
    MeetingsWindow, folders,
    notes::{Meeting, When},
};
use crate::settings;
use gpui::Context;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const FILE: &str = "Folders.txt";
/// One without a summary is moved once its file has been left alone this long: a summary may be about to be written.
const LEFT_ALONE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Series {
    /// What they're called, in small letters.
    name: String,
    folder: String,
    /// Only those held since, in minutes since 1970: the ones before stay where they were put.
    since: i64,
}

#[derive(Default)]
pub(super) struct Filing {
    all: Vec<Series>,
    /// The one just put in a folder by hand, to offer it for those to come.
    pub just_put: Option<PathBuf>,
}

fn parse(text: &str) -> Vec<Series> {
    let line = |line: &str| {
        let mut parts = line.splitn(3, '\t');
        let (since, folder, name) = (parts.next()?.parse().ok()?, parts.next()?, parts.next()?);
        Some(Series { name: name.into(), folder: folder.into(), since })
    };
    text.lines().filter_map(line).collect()
}

fn to_text(all: &[Series]) -> String {
    all.iter().map(|one| format!("{}\t{}\t{}\n", one.since, one.folder, one.name)).collect()
}

/// Where this one goes by itself, if it does.
fn goes_to<'a>(all: &'a [Series], meeting: &Meeting) -> Option<&'a str> {
    let name = folders::called(meeting).filter(|_| meeting.folder.is_none())?;
    let held = meeting.at().minutes();
    all.iter().find(|one| one.name == name && held >= one.since).map(|one| one.folder.as_str())
}

/// Nothing will be written beside it any more.
fn is_settled(path: &Path) -> bool {
    let changed = fs::metadata(path).and_then(|file| file.modified()).ok();
    voice_notes::meeting::summary_path(path).exists()
        || changed.and_then(|at| SystemTime::now().duration_since(at).ok()).is_some_and(|ago| ago >= LEFT_ALONE)
}

impl Filing {
    pub fn read() -> Self {
        let text = settings::beside(FILE).and_then(|path| fs::read(path).ok()).unwrap_or_default();
        Self { all: parse(&String::from_utf8_lossy(&text)), just_put: None }
    }

    fn save(&self) -> io::Result<()> {
        let path = settings::beside(FILE).ok_or_else(|| io::Error::other("no folder for it"))?;
        let new = path.with_extension("new");
        fs::write(&new, to_text(&self.all))?;
        fs::rename(new, path)
    }

    /// Whether those of its name go to the folder it's in by themselves.
    pub fn has(&self, meeting: &Meeting) -> bool {
        let name = folders::called(meeting);
        self.all.iter().any(|one| Some(&one.name) == name.as_ref() && Some(&one.folder) == meeting.folder.as_ref())
    }

    /// One of this name was moved by hand: to anywhere but its folder, that's the end of it.
    pub fn moved(&mut self, name: Option<String>, to: Option<&str>) {
        let Some(name) = name else { return };
        let before = self.all.len();
        self.all.retain(|one| one.name != name || Some(one.folder.as_str()) == to);
        if self.all.len() != before
            && let Err(error) = self.save()
        {
            eprintln!("folders: {error}");
        }
    }

    /// A folder has another name: what goes there, or inside it, still does.
    pub fn renamed(&mut self, from: &str, to: &str) {
        for one in &mut self.all {
            if folders::holds(from, Some(&one.folder)) {
                one.folder = format!("{to}{}", &one.folder[from.len()..]);
            }
        }
        if let Err(error) = self.save() {
            eprintln!("folders: {error}");
        }
    }
}

impl MeetingsWindow {
    /// Whether to offer that those to come go to this one's folder too: it was just put there, and there are others of
    /// its name, or will be by the calendar.
    pub(super) fn offers_series(&self, meeting: &Meeting) -> bool {
        let just = self.filing.just_put.as_ref() == Some(&meeting.path) && meeting.folder.is_some();
        let Some(name) = folders::called(meeting).filter(|_| just && !self.filing.has(meeting)) else { return false };
        let others = self.meetings.iter().filter(|other| other.path != meeting.path);
        others.into_iter().any(|other| folders::called(other).as_ref() == Some(&name)) || self.coming_up.has(&name)
    }

    pub(super) fn set_series(&mut self, path: &Path, on: bool, cx: &mut Context<Self>) {
        self.menu = None;
        let Some(meeting) = self.meeting_in(path) else { return };
        let (Some(name), Some(folder)) = (folders::called(meeting), meeting.folder.clone()) else { return };
        self.filing.all.retain(|one| one.name != name);
        if on {
            let since = When::now().map_or(i64::MAX, When::minutes);
            self.filing.all.push(Series { name, folder, since });
        }
        self.filing.just_put = None;
        self.problem = self.filing.save().err().map(|error| format!("Couldn’t save it: {error}"));
        cx.notify();
    }

    /// Moves those that go by themselves. Not the one on the page, nor one that's still being written.
    pub(super) fn file_by_itself(&mut self) -> bool {
        let shown = self.shown().map(|meeting| meeting.path.clone());
        let mut moved = false;
        for meeting in &self.meetings {
            let Some(folder) = goes_to(&self.filing.all, meeting) else { continue };
            let waits = shown.as_ref() == Some(&meeting.path) || super::is_busy(&meeting.path);
            if waits || !is_settled(&meeting.path) || !self.root.join(folder).is_dir() {
                continue;
            }
            match folders::put(&self.root, meeting, Some(folder)) {
                Ok(_) => moved = true,
                Err(error) => eprintln!("folders: one stays where it is: {error}"),
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_to_come_go_to_their_folder() {
        let dir = std::env::temp_dir().join(format!("loudpaper-series-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let held = |day: u32, title: &str, folder: Option<&str>| {
            let path = dir.join(format!("Meeting 2026-12-{day:02} 10.00.md"));
            fs::write(&path, format!("# {title}\n\n**You** · 0:03\nHi.\n")).unwrap();
            Meeting::read(&path, folder.map(String::from))
        };
        let since = When::from_name("Meeting 2026-12-10 00.00").unwrap().minutes();
        let all = vec![Series { name: "weekly catch-up".into(), folder: "Team/Weekly".into(), since }];
        assert_eq!(parse(&to_text(&all)), all);
        assert_eq!(goes_to(&all, &held(14, "Weekly Catch-up", None)), Some("Team/Weekly"));
        assert_eq!(goes_to(&all, &held(7, "Weekly Catch-up", None)), None, "from before it was asked for");
        assert_eq!(goes_to(&all, &held(15, "Weekly Catch-up", Some("Old"))), None, "it's in one");
        assert_eq!(goes_to(&all, &held(16, "Design review", None)), None);

        let one = held(17, "Weekly catch-up", None);
        assert!(!is_settled(&one.path), "its summary may be on its way");
        fs::write(voice_notes::meeting::summary_path(&one.path), "## Plan\n- Up\n").unwrap();
        assert!(is_settled(&one.path));
        fs::remove_dir_all(&dir).unwrap();
    }
}
