// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The person's own names and words, in a text file: changed in Settings, or by hand.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};
use voice_core::{
    fixes::{Fix, learn},
    words::{Word, parse_words, with_word, without_word},
};

const NEW_LIST: &str = "\
# Names and words this app should know, one on each line.
# Save this file, and they work from your next dictation.
#
# If one still comes out wrong, add what it comes out as after a colon:
#   Siobhan: Shevaun, Chevonne
#
# Everything after the colon is always replaced, so leave out phrases you really say.

";

/// `LOUDPAPER_WORDS`, or in the person's own app data folder.
fn path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("LOUDPAPER_WORDS") {
        return Some(path.into());
    }
    Some(crate::settings::folder()?.join("words.txt"))
}

/// Empty when there is no list yet.
pub fn load() -> Vec<Word> {
    let Some(path) = path() else { return Vec::new() };
    match fs::read_to_string(path) {
        Ok(list) => parse_words(&list),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            eprintln!("word list: {error}");
            Vec::new()
        }
    }
}

/// A correction put on the list, which can be taken back.
pub struct Added {
    path: PathBuf,
    before: String,
    after: String,
}

impl Added {
    /// The list as it was, unless it has been changed since. False when it was.
    pub fn take_back(self) -> io::Result<bool> {
        if fs::read_to_string(&self.path)? != self.after {
            return Ok(false);
        }
        write(&self.path, &self.before)?;
        Ok(true)
    }
}

/// The list as it's written, or a new one.
fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(NEW_LIST.to_string()),
        read => read,
    }
}

/// Puts what was typed in Settings on the list. False when it was there already.
pub fn add_typed(typed: &str) -> io::Result<bool> {
    let path = path().ok_or(io::ErrorKind::NotFound)?;
    let Some(after) = with_word(&read(&path)?, typed) else { return Ok(false) };
    write(&path, &after)?;
    Ok(true)
}

/// Takes a word off it.
pub fn remove(spelling: &str) -> io::Result<()> {
    let path = path().ok_or(io::ErrorKind::NotFound)?;
    write(&path, &without_word(&read(&path)?, spelling))
}

/// Puts a correction on the list. `None` when there was nothing to learn from it.
pub fn add(fix: &Fix) -> io::Result<Option<Added>> {
    let path = path().ok_or(io::ErrorKind::NotFound)?;
    let before = read(&path)?;
    let english = English::load();
    let Some(after) = learn(&before, fix, |word| english.is_everyday(word), |word| english.is_real(word)) else {
        return Ok(None);
    };
    write(&path, &after)?;
    Ok(Some(Added { path, before, after }))
}

/// Whole or not at all: it's a list they may have written by hand.
fn write(path: &Path, list: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("new");
    fs::write(&new, list)?;
    fs::rename(&new, path)
}

/// Everyday words the Mac's dictionary from 1934 doesn't have.
const NEWER: &str = " app apps email emails laptop laptops online offline website websites internet wifi video videos \
    login logout signup inbox iphone software hardware podcast blog okay ok gonna wanna yeah tv phone photo photos \
    smartphone screenshot upload download reboot username url api ui ux pdf ai ";

/// Which words are English.
struct English {
    /// One on each line.
    dictionary: String,
}

impl English {
    fn load() -> Self {
        // TODO(windows): has no such file, so only words with capitals inside them are learned there
        Self { dictionary: fs::read_to_string("/usr/share/dict/words").unwrap_or_default() }
    }

    fn has(&self, word: &str) -> bool {
        let mut letters = word.chars();
        let capital: String = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
        self.dictionary.contains(&format!("\n{word}\n")) || self.dictionary.contains(&format!("\n{capital}\n"))
    }

    fn is_everyday(&self, word: &str) -> bool {
        // contractions are missing too, and no name has one
        if self.dictionary.is_empty() || word.contains(['\'', '’']) || NEWER.contains(&format!(" {word} ")) {
            return true;
        }
        // it lists "walk" but not "walks", "walked" or "walking"
        let endings =
            [("", ""), ("s", ""), ("es", ""), ("ies", "y"), ("ed", ""), ("ed", "e"), ("ing", ""), ("ing", "e")];
        endings.iter().any(|(end, instead)| {
            let stem = word.strip_suffix(end).filter(|stem| end.is_empty() || stem.len() >= 3);
            stem.is_some_and(|stem| {
                let undoubled =
                    || stem.len() >= 4 && stem.as_bytes()[stem.len() - 1] == stem.as_bytes()[stem.len() - 2];
                self.has(&format!("{stem}{instead}"))
                    || (end.len() > 1 && undoubled() && stem.get(..stem.len() - 1).is_some_and(|stem| self.has(stem)))
            })
        })
    }

    /// The spelling checker knows newer words and many names.
    fn is_real(&self, word: &str) -> bool {
        self.is_everyday(word) || spelling_checker_knows(word)
    }
}

#[cfg(target_os = "macos")]
fn spelling_checker_knows(word: &str) -> bool {
    use objc2_app_kit::NSSpellChecker;
    use objc2_foundation::{NSString, ns_string};

    let checker = NSSpellChecker::sharedSpellChecker();
    // SAFETY: a null word count is allowed
    let wrong = unsafe {
        checker.checkSpellingOfString_startingAt_language_wrap_inSpellDocumentWithTag_wordCount(
            &NSString::from_str(word),
            0,
            Some(ns_string!("en")),
            false,
            0,
            std::ptr::null_mut(),
        )
    };
    wrong.length == 0
}

#[cfg(not(target_os = "macos"))]
fn spelling_checker_knows(_word: &str) -> bool {
    true
}

/// Opens the list in a text editor, and makes it first if there is none.
pub fn edit() -> io::Result<()> {
    let path = path().ok_or(io::ErrorKind::NotFound)?;
    if !path.exists() {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&path, NEW_LIST)?;
    }
    open(&path)
}

#[cfg(target_os = "macos")]
fn open(path: &Path) -> io::Result<()> {
    // `status` returns once the editor is asked to open it, and leaves no finished process behind
    Command::new("open").arg("-t").arg(path).status().map(drop)
}

#[cfg(not(target_os = "macos"))]
fn open(path: &Path) -> io::Result<()> {
    Command::new("notepad").arg(path).spawn().map(drop)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn tells_names_from_everyday_words() {
        let english = English::load();
        for word in ["lunch", "launch", "meetings", "stopped", "making", "tried", "email", "i've", "pi", "monday"] {
            assert!(english.is_everyday(word), "{word}");
        }
        for word in ["bhai", "siobhan", "posthog", "figma"] {
            assert!(!english.is_everyday(word), "{word}");
        }
        assert!(english.is_real("bhai") && !english.is_real("shevaun"));
    }
}
