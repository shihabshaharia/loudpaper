// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The folders meetings are sorted into: real ones inside the Meetings folder, so Finder shows the same.

use super::notes::{Meeting, summary_path};
use std::{fs, io, path::Path};

/// Told apart by colour, in the order they were made.
pub const COLOURS: [u32; 6] = [0xa04a28, 0x4691e2, 0xed9212, 0x4f8a5b, 0x8a63c9, 0xc2477f];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// Its path from the meetings folder: "Clients/Acme".
    pub name: String,
    pub colour: u32,
}

/// Every folder under `root`, A to Z.
pub fn list(root: &Path) -> Vec<Folder> {
    let mut found = Vec::new();
    gather(root, "", &mut found);
    found.sort();
    let mut folders: Vec<Folder> = found
        .into_iter()
        .enumerate()
        .map(|(n, (_, name))| Folder { name, colour: COLOURS[n % COLOURS.len()] })
        .collect();
    folders.sort_by_key(|folder| folder.name.to_lowercase());
    folders
}

fn gather(dir: &Path, outer: &str, found: &mut Vec<(Option<std::time::SystemTime>, String)>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !entry.path().is_dir() {
            continue;
        }
        let name = if outer.is_empty() { name } else { format!("{outer}/{name}") };
        gather(&entry.path(), &name, found);
        found.push((entry.metadata().and_then(|about| about.created()).ok(), name));
    }
}

/// Whether a meeting in `inner` is in `folder`, or in one inside it.
pub fn holds(folder: &str, inner: Option<&str>) -> bool {
    inner.is_some_and(|inner| inner.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

/// A folder name as typed, made one Finder can hold; None when nothing's left of it.
fn clean(name: &str) -> Option<String> {
    let name = super::notes::one_line(&name.replace(['/', ':'], " "));
    let name = name.trim_start_matches('.').trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn taken(name: &str) -> io::Error {
    io::Error::other(format!("there’s already a folder called “{name}”"))
}

/// Makes a folder; what it's called.
pub fn make(root: &Path, name: &str) -> io::Result<String> {
    let name = clean(name).ok_or_else(|| io::Error::other("it needs a name"))?;
    fs::create_dir_all(root)?;
    match fs::create_dir(root.join(&name)) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(taken(&name)),
        made => made.map(|()| name),
    }
}

/// Gives a folder another name, where it is; its whole name after.
pub fn rename(root: &Path, folder: &str, name: &str) -> io::Result<String> {
    let name = clean(name).ok_or_else(|| io::Error::other("it needs a name"))?;
    let to = match folder.rsplit_once('/') {
        Some((outer, _)) => format!("{outer}/{name}"),
        None => name.clone(),
    };
    let (from, into) = (root.join(folder), root.join(&to));
    // only the case changed: the same folder, on a Mac
    if into.exists() && to.to_lowercase() != folder.to_lowercase() {
        return Err(taken(&name));
    }
    fs::rename(from, into).map(|()| to)
}

/// Moves a meeting, and its summary, to a folder, or out of them all; its file after.
pub fn put(root: &Path, meeting: &Meeting, folder: Option<&str>) -> io::Result<std::path::PathBuf> {
    let name = meeting.path.file_name().ok_or_else(|| io::Error::other("it has no file"))?;
    let to = folder.map_or_else(|| root.to_path_buf(), |folder| root.join(folder)).join(name);
    if to == meeting.path {
        return Ok(to);
    }
    if to.exists() || summary_path(&to).exists() {
        return Err(io::Error::other("there’s already one with its file name there"));
    }
    fs::rename(&meeting.path, &to)?;
    let summary = meeting.summary_path();
    if summary.exists()
        && let Err(error) = fs::rename(&summary, summary_path(&to))
    {
        // both or neither
        fs::rename(&to, &meeting.path)?;
        return Err(error);
    }
    Ok(to)
}

/// Where a meeting could go, worked out from where others like it are.
#[derive(Debug, PartialEq, Eq)]
pub enum Suggested {
    Into(String),
    /// A new folder of this name, for all of these.
    New(String, Vec<std::path::PathBuf>),
}

/// What a meeting is called, for finding others of the same; None for a name that says nothing about it.
pub fn called(meeting: &Meeting) -> Option<String> {
    const SAY_NOTHING: [&str; 6] = ["meeting", "call", "untitled", "slack call", "whatsapp call", "google meet"];
    let name = meeting.named()?.trim().to_lowercase();
    (!name.is_empty() && !SAY_NOTHING.contains(&name.as_str())).then_some(name)
}

/// The others in it, by name, who spoke or were invited.
fn with(meeting: &Meeting) -> Vec<String> {
    let (spoke, _) = meeting.notes.others();
    let mut all: Vec<_> =
        spoke.into_iter().chain(meeting.notes.invited.iter().map(String::as_str)).map(str::to_lowercase).collect();
    all.sort();
    all.dedup();
    all
}

/// The last meeting before one in the calendar: of its name, or else with just the same people.
pub fn last_like<'a>(meetings: &'a [Meeting], title: &str, people: &[String]) -> Option<&'a Meeting> {
    let title = title.trim().to_lowercase();
    let mut people: Vec<_> = people.iter().map(|name| name.to_lowercase()).collect();
    people.sort();
    people.dedup();
    let last = |all: &mut dyn Iterator<Item = &'a Meeting>| all.max_by_key(|meeting| meeting.at().minutes());
    last(&mut meetings.iter().filter(|meeting| called(meeting).as_ref() == Some(&title)))
        .or_else(|| last(&mut meetings.iter().filter(|meeting| !people.is_empty() && with(meeting) == people)))
}

/// For a meeting in no folder: the one the last of the same name went to, then a folder of that name, then the one that
/// all with just the same people went to, two or more. If none has one yet, a new folder for those of its name.
pub fn suggest(folders: &[Folder], meetings: &[Meeting], this: &Meeting) -> Option<Suggested> {
    if this.folder.is_some() {
        return None;
    }
    let others = || meetings.iter().filter(|other| other.path != this.path);
    let name = called(this);
    if let Some(name) = &name {
        let same = others().filter(|other| called(other).as_ref() == Some(name) && other.folder.is_some());
        if let Some(last) = same.max_by_key(|other| other.at().minutes()) {
            return last.folder.clone().map(Suggested::Into);
        }
        if let Some(folder) = folders.iter().find(|folder| folder.name.to_lowercase() == *name) {
            return Some(Suggested::Into(folder.name.clone()));
        }
    }
    let people = with(this);
    if !people.is_empty() {
        let mut to = others().filter(|other| with(other) == people).filter_map(|other| other.folder.as_ref());
        if let (Some(first), Some(second)) = (to.next(), to.next())
            && first == second
            && to.all(|folder| folder == first)
        {
            return Some(Suggested::Into(first.clone()));
        }
    }
    let name = name?;
    let mut all: Vec<_> =
        others().filter(|other| called(other).as_ref() == Some(&name)).map(|other| other.path.clone()).collect();
    if all.is_empty() {
        return None;
    }
    all.push(this.path.clone());
    Some(Suggested::New(clean(this.named()?)?, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meeting_is_suggested_where_others_like_it_went() {
        let root = scratch("suggest");
        let mut day = 0;
        let mut held = |folder: Option<&str>, title: &str, who: &[&str]| {
            day += 1;
            let dir = folder.map_or(root.clone(), |folder| root.join(folder));
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("Meeting 2026-12-{day:02} 10.00.md"));
            let said: String = who.iter().map(|who| format!("**{who}** · 0:03\nHi.\n\n")).collect();
            fs::write(&path, format!("# {title}\n\n{said}")).unwrap();
            Meeting::read(&path, folder.map(String::from))
        };
        let into = |folder: &str| Some(Suggested::Into(folder.into()));

        // by name, whatever its capitals, where the last one went
        let mut all = vec![held(Some("Old"), "Weekly catch-up", &["Riley Chen"])];
        all.push(held(Some("Team"), "Weekly catch-up", &["Riley Chen"]));
        let next = held(None, "weekly Catch-up", &["Ana Ruiz"]);
        assert_eq!(suggest(&list(&root), &all, &next), into("Team"));
        assert_eq!(suggest(&list(&root), &all, &all[0]), None, "it's in one");
        // to a folder of its own name
        assert_eq!(suggest(&list(&root), &[], &held(None, "team", &[])), into("Team"));
        // by who was there: only with two before, all in the one folder
        let mut all = vec![held(Some("Prices"), "Spring", &["Dev Patel", "Kim Park"])];
        let next = held(None, "Autumn", &["Kim Park", "Dev Patel"]);
        assert_eq!(suggest(&list(&root), &all, &next), None);
        all.push(held(Some("Prices"), "Summer", &["Dev Patel", "Kim Park"]));
        assert_eq!(suggest(&list(&root), &all, &next), into("Prices"));
        assert_eq!(suggest(&list(&root), &all, &held(None, "Autumn", &["Kim Park"])), None);
        assert_eq!(suggest(&list(&root), &all, &held(None, "Autumn", &["Speaker 1"])), None);
        all.push(held(Some("Team"), "Winter", &["Dev Patel", "Kim Park"]));
        assert_eq!(suggest(&list(&root), &all, &next), None);
        // none of its name has one yet
        let one = held(None, "Design review", &[]);
        let two = held(None, "Design review", &[]);
        let both = vec![one.path.clone(), two.path.clone()];
        assert_eq!(suggest(&list(&root), &[one], &two), Some(Suggested::New("Design review".into(), both)));
        // the last one before a meeting in the calendar
        let last = |title: &str, who: &[&str]| {
            let who: Vec<_> = who.iter().map(|name| name.to_string()).collect();
            last_like(&all, title, &who).and_then(|meeting| meeting.named().map(String::from))
        };
        assert_eq!(last("spring ", &["Omar"]).as_deref(), Some("Spring"));
        assert_eq!(last("Plans", &["Dev Patel", "Kim Park"]).as_deref(), Some("Winter"), "the newest with them");
        assert_eq!((last("Plans", &["Dev Patel"]), last("Plans", &[])), (None, None));
        // a name that says nothing
        let calls = [held(Some("Team"), "Slack call", &[]), held(None, "Slack call", &[])];
        assert_eq!(suggest(&list(&root), &calls, &calls[1]), None);
        fs::remove_dir_all(&root).unwrap();
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("loudpaper-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn made_renamed_and_listed() {
        let root = scratch("made");
        assert_eq!(make(&root, "  Customer   calls ").unwrap(), "Customer calls");
        assert_eq!(make(&root, "../up").unwrap(), "up", "never outside the meetings folder");
        assert!(make(&root, " / ").is_err() && make(&root, "Customer calls").is_err());
        fs::create_dir_all(root.join("Customer calls/Acme")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        let names = || list(&root).into_iter().map(|folder| folder.name).collect::<Vec<_>>();
        assert_eq!(names(), ["Customer calls", "Customer calls/Acme", "up"]);
        assert_eq!(rename(&root, "Customer calls/Acme", "Northwind").unwrap(), "Customer calls/Northwind");
        assert!(rename(&root, "up", "Customer calls").is_err());
        assert_eq!(rename(&root, "up", "Up").unwrap(), "Up");
        assert_eq!(names(), ["Customer calls", "Customer calls/Northwind", "Up"]);
        assert!(holds("Customer calls", Some("Customer calls/Northwind")) && holds("Up", Some("Up")));
        assert!(!holds("Up", Some("Upper")) && !holds("Up", None));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_meeting_moves_with_its_summary_and_never_over_another() {
        let root = scratch("put");
        let name = "Meeting 2026-12-12 05.23";
        fs::write(root.join(format!("{name}.md")), "# Launch plan\n").unwrap();
        fs::write(root.join(format!("{name}.summary.md")), "- Ship it\n").unwrap();
        make(&root, "Website").unwrap();
        let meeting = Meeting::read(&root.join(format!("{name}.md")), None);
        let to = put(&root, &meeting, Some("Website")).unwrap();
        let moved = Meeting::read(&to, Some("Website".into()));
        assert_eq!((moved.title().as_str(), moved.summary().as_deref()), ("Launch plan", Some("- Ship it")));
        assert!(!meeting.path.exists() && !meeting.summary_path().exists());
        fs::write(&meeting.path, "# Another\n").unwrap();
        assert!(put(&root, &moved, None).is_err());
        assert!(to.exists(), "left where it was");
        fs::remove_dir_all(&root).unwrap();
    }
}
