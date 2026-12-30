// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Deleting a meeting: its notes, its summary and any sound kept of it go to the Mac's Trash. Where each went is
//! remembered, in a small text file beside the settings, so Loudpaper can put them back: macOS doesn't let an app look
//! through the Trash, but does let it take out what it knows is there.

use super::notes::When;
use crate::settings;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The oldest are forgotten first: Finder can still put those back.
const KEPT: usize = 100;

/// A meeting in the Trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    pub title: String,
    pub when: Option<When>,
    /// Where each of its files was, its notes first, and where it is now.
    pub files: Vec<(PathBuf, PathBuf)>,
}

impl Gone {
    fn to_line(&self) -> String {
        let when = self.when.map(When::stamp).unwrap_or_default();
        let files = self.files.iter().flat_map(|(was, is)| [was, is]).map(|path| path.to_string_lossy().into_owned());
        let parts = [when, super::notes::one_line(&self.title)].into_iter().chain(files);
        parts.collect::<Vec<_>>().join("\t") + "\n"
    }

    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (when, title) = (parts.next()?, parts.next()?);
        let paths: Vec<PathBuf> = parts.map(PathBuf::from).collect();
        let files: Vec<_> = paths.as_chunks().0.iter().map(|[was, is]| (was.clone(), is.clone())).collect();
        let when = When::from_name(&format!("Meeting {when}"));
        (!files.is_empty()).then(|| Self { title: title.into(), when, files })
    }

    /// Moves it back to where it was; its notes' file. All of it or nothing.
    fn put_back(&self) -> io::Result<PathBuf> {
        let notes = self.files.first().ok_or_else(|| io::Error::other("it has no files"))?.0.clone();
        if let Some((was, _)) = self.files.iter().find(|(was, _)| was.exists()) {
            let name = was.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(io::Error::other(format!("there’s another {name} in its place")));
        }
        for (n, (was, is)) in self.files.iter().enumerate() {
            let moved = was.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::rename(is, was));
            if let Err(error) = moved {
                for (was, is) in &self.files[..n] {
                    let _ = fs::rename(was, is);
                }
                return Err(error);
            }
        }
        Ok(notes)
    }
}

fn record() -> Option<PathBuf> {
    Some(settings::folder()?.join("Trashed.txt"))
}

/// The meetings deleted here that are still in the Trash, newest first.
pub fn list() -> Vec<Gone> {
    let text = record().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
    let mut all: Vec<Gone> = text.lines().filter_map(Gone::parse).collect();
    // emptied, or put back from Finder
    all.retain(|gone| gone.files[0].1.exists());
    all.reverse();
    all
}

fn save(all: &[Gone]) -> io::Result<()> {
    let path = record().ok_or_else(|| io::Error::other("no folder for the list"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let new = path.with_extension("new");
    fs::write(&new, all.iter().rev().map(Gone::to_line).collect::<String>())?;
    fs::rename(new, path)
}

/// Moves a meeting's files to the Trash, and remembers where they went. If one can't be, those before it are put back.
pub fn delete(title: String, files: Vec<PathBuf>) -> io::Result<()> {
    let mut gone = Gone { title, when: When::now(), files: Vec::new() };
    for file in files {
        match trash(&file) {
            Ok(to) => gone.files.push((file, to)),
            Err(error) => {
                if !gone.files.is_empty() {
                    gone.put_back()?;
                }
                return Err(error);
            }
        }
    }
    let mut all = list();
    all.insert(0, gone);
    all.truncate(KEPT);
    // in the Trash either way
    save(&all).or_else(|error| {
        eprintln!("trash: {error}");
        Ok(())
    })
}

/// Puts a deleted meeting back where it was; its notes' file.
pub fn put_back(gone: &Gone) -> io::Result<PathBuf> {
    let notes = gone.put_back()?;
    let mut all = list();
    all.retain(|other| other != gone);
    if let Err(error) = save(&all) {
        eprintln!("trash: {error}");
    }
    Ok(notes)
}

/// The files a meeting is kept in: its notes, and its summary and sound if there are any.
pub fn files(notes: &Path, summary: &Path) -> Vec<PathBuf> {
    let mut files = vec![notes.to_path_buf()];
    if summary.exists() {
        files.push(summary.to_path_buf());
    }
    files.extend(crate::kept_audio::folder(notes).filter(|audio| audio.is_dir()));
    files
}

/// Moves a file to the Trash, as Finder's Move to Trash does; where it is there.
#[cfg(target_os = "macos")]
fn trash(path: &Path) -> io::Result<PathBuf> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let mut to = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut to))
        .map_err(|error| io::Error::other(error.localizedDescription().to_string()))?;
    let to = to.and_then(|url| url.path()).ok_or_else(|| io::Error::other("macOS didn’t say where it went"))?;
    Ok(PathBuf::from(to.to_string()))
}

#[cfg(not(target_os = "macos"))]
fn trash(_: &Path) -> io::Result<PathBuf> {
    Err(io::Error::other("moving to the Trash only works on a Mac"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_goes_with_its_notes_only_when_there_is_one() {
        let dir = std::env::temp_dir().join(format!("loudpaper-trash-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (notes, summary) =
            (dir.join("Meeting 2026-12-12 05.23.md"), dir.join("Meeting 2026-12-12 05.23.summary.md"));
        fs::write(&notes, "# Meeting 2026-12-12 05.23\n").unwrap();
        assert_eq!(files(&notes, &summary), std::slice::from_ref(&notes));
        fs::write(&summary, "Shipped.\n").unwrap();
        assert_eq!(files(&notes, &summary), [notes.clone(), summary.clone()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_meeting_is_put_back_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("loudpaper-put-back-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Trash")).unwrap();
        let file = |name: &str| (dir.join("Work").join(name), dir.join("Trash").join(name));
        let gone = Gone { title: "Plan\tB".into(), when: None, files: vec![file("a.md"), file("a.summary.md")] };
        let read = Gone::parse(gone.to_line().trim_end_matches('\n')).unwrap();
        assert_eq!((read.title.as_str(), &read.files), ("Plan B", &gone.files));
        fs::write(&gone.files[0].1, "# Plan\n").unwrap();
        assert!(gone.put_back().is_err(), "its summary is gone");
        assert!(gone.files[0].1.exists() && !gone.files[0].0.exists(), "so its notes stay where they are");
        fs::write(&gone.files[1].1, "- Ship it\n").unwrap();
        assert_eq!(gone.put_back().unwrap(), gone.files[0].0);
        assert!(gone.files.iter().all(|(was, is)| was.exists() && !is.exists()));
        assert!(gone.put_back().is_err(), "never over another");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Puts a real file in the Trash, so it's left out of the usual run: `cargo test -p voice-app -- --ignored trash`.
    #[test]
    #[ignore]
    fn a_file_goes_to_the_trash() {
        let dir = std::env::temp_dir().join(format!("loudpaper-trash-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Loudpaper trash test.md");
        fs::write(&file, "# Loudpaper trash test\n").unwrap();
        let there = trash(&file).unwrap();
        assert!(!file.exists());
        let gone = Gone { title: "Try".into(), when: None, files: vec![(file.clone(), there)] };
        assert_eq!(gone.put_back().unwrap(), file);
        assert!(file.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
