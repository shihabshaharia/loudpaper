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

#[cfg(test)]
mod tests {
    use super::*;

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
