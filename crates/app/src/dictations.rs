// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The latest dictations, kept between runs so they can be copied again: one on each line of a small text file beside
//! the settings. Only on this Mac, and never what was said into a password field.

use crate::{meetings_window::notes::When, settings};
use std::{fs, io, path::PathBuf, sync::Mutex, thread};

/// The oldest go first.
const KEPT: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dictation {
    pub when: Option<When>,
    /// The app it was said into.
    pub app: String,
    pub text: String,
}

fn path() -> Option<PathBuf> {
    Some(settings::folder()?.join("Dictations.txt"))
}

impl Dictation {
    fn to_line(&self) -> String {
        let when = self.when.map(When::stamp).unwrap_or_default();
        let app = self.app.replace(['\t', '\n', '\r'], " ");
        let text = self.text.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t").replace('\r', "");
        format!("{when}\t{app}\t{text}\n")
    }

    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.splitn(3, '\t');
        let (when, app, said) = (parts.next()?, parts.next()?, parts.next()?);
        let (mut text, mut letters) = (String::new(), said.chars());
        while let Some(letter) = letters.next() {
            match letter {
                '\\' => match letters.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some(other) => text.push(other),
                    None => text.push('\\'),
                },
                other => text.push(other),
            }
        }
        Some(Self { when: When::from_name(&format!("Meeting {when}")), app: app.into(), text })
    }
}

/// Newest first.
pub fn load() -> Vec<Dictation> {
    // a stray byte that isn't UTF-8, from an edit by hand, costs that letter, not the whole file
    let text = path().and_then(|path| fs::read(path).ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let text = text.unwrap_or_default();
    let mut all: Vec<Dictation> = text.lines().filter_map(Dictation::parse).collect();
    all.reverse();
    all
}

/// One change at a time, or one would undo another.
static CHANGING: Mutex<()> = Mutex::new(());

/// Adds one, just said. Not on the app's own thread, which has the next dictation to listen to.
pub fn add(text: String, app: String) {
    thread::spawn(move || {
        let _changing = CHANGING.lock();
        let mut all = load();
        all.insert(0, Dictation { when: When::now(), app, text });
        all.truncate(KEPT);
        if let Err(error) = save(&all) {
            eprintln!("dictations: {error}");
        }
    });
}

pub fn clear() -> io::Result<()> {
    let _changing = CHANGING.lock();
    save(&[])
}

fn save(all: &[Dictation]) -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::other("no folder for them"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // one that's there but can't be read was read as empty: written over, everything in it would be lost
    if fs::read(&path).is_err_and(|error| error.kind() != io::ErrorKind::NotFound) {
        return Err(io::Error::other(format!("{} can't be read, so it isn't written over", path.display())));
    }
    // written whole, then swapped in, so a crash never leaves half a file
    let new = path.with_extension("new");
    fs::write(&new, all.iter().rev().map(Dictation::to_line).collect::<String>())?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictation_is_one_line_and_comes_back_whole() {
        let when = When::from_name("Meeting 2026-12-16 14.14");
        for text in ["Haan, kal milte hain", "one\ntwo\tthree", r"C:\new \ file", "আমি কালকে পাঠাব"]
        {
            let said = Dictation { when, app: "Mail".into(), text: text.into() };
            let line = said.to_line();
            assert_eq!(line.matches('\n').count(), 1);
            assert_eq!(Dictation::parse(line.trim_end_matches('\n')), Some(said));
        }
        assert_eq!(Dictation::parse("not one of them"), None);
    }
}
