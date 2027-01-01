// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What the app remembers between runs, in a small text file beside the word list: `key = value`, one on each line.

use std::{
    fs, io,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use voice_core::settings::Settings;

/// The app's own folder in the person's app data, where the word list lives too.
pub fn folder() -> Option<PathBuf> {
    let data = if cfg!(target_os = "macos") {
        std::env::home_dir()?.join("Library/Application Support")
    } else {
        // TODO(windows): check this is the right folder
        PathBuf::from(std::env::var_os("APPDATA")?)
    };
    Some(data.join(if is_test_copy() { "Loudpaper Test" } else { "Loudpaper" }))
}

/// Whether this is a copy to try beside the real one, built by `scripts/test-copy-mac.sh`: it has a folder of its own, so
/// nothing it does changes the real one's meetings, words or settings. It's known by its identifier, whatever it's called.
pub fn is_test_copy() -> bool {
    static TEST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TEST.get_or_init(|| {
        let about =
            crate::onboarding::bundle().and_then(|app| fs::read_to_string(app.join("Contents/Info.plist")).ok());
        about.is_some_and(|about| about.contains("<string>app.loudpaper.test</string>"))
    })
}

/// What the app was called before, newest first.
const BEFORE: [&str; 2] = ["Sayvis", "Voice App"];

/// Under its old name the app kept its meetings, words, models and settings in a folder of that name: they come along.
/// Only for the installed app, as it starts: a copy being tried mustn't take them from the one in use.
/// Says what came of it, for the log, which isn't kept yet by then.
pub fn carry_over() -> Option<String> {
    if is_test_copy() {
        return None;
    }
    move_from_before(&folder()?)
}

fn move_from_before(folder: &std::path::Path) -> Option<String> {
    if folder.exists() {
        return None;
    }
    let old = BEFORE.iter().map(|name| folder.with_file_name(name)).find(|old| old.is_dir())?;
    // both are in the same folder, so it's one step: all of it is moved, or none
    Some(match fs::rename(&old, folder) {
        Ok(()) => format!("moved what {} had kept", crate::app_log::file_name(&old)),
        Err(error) => format!("couldn't move what {} had kept: {error}", crate::app_log::file_name(&old)),
    })
}

/// `LOUDPAPER_SETTINGS`, or beside the word list.
pub fn path() -> Option<PathBuf> {
    match std::env::var_os("LOUDPAPER_SETTINGS") {
        Some(path) => Some(path.into()),
        None => Some(folder()?.join("settings.txt")),
    }
}

/// A file of this name beside the settings: a copy being tried, with settings of its own, has its own of these too.
pub fn beside(name: &str) -> Option<PathBuf> {
    Some(path()?.with_file_name(name))
}

/// The defaults for anything not in the file, or when there's no file.
pub fn load() -> Settings {
    // a stray byte that isn't UTF-8, from an edit by hand, costs that letter, not the whole file
    let text = path().and_then(|path| fs::read(path).ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let text = text.unwrap_or_default();
    Settings::parse(&text)
}

static SAVED: AtomicU64 = AtomicU64::new(0);

/// Goes up each time they're saved: the app does what they say then, and the Settings page shows it, wherever they
/// were changed.
pub fn saved() -> u64 {
    SAVED.load(Ordering::Relaxed)
}

pub fn save(settings: &Settings) -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::other("no folder for settings"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // one that's there but can't be read was read as empty: written over, everything in it would be lost
    if fs::read(&path).is_err_and(|error| error.kind() != io::ErrorKind::NotFound) {
        return Err(io::Error::other(format!("{} can't be read, so it isn't written over", path.display())));
    }
    // written whole, then swapped in, so a crash never leaves half a file
    let new = path.with_extension("new");
    fs::write(&new, settings.to_text())?;
    fs::rename(new, path)?;
    SAVED.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_under_the_old_name_comes_along_once() {
        let data = std::env::temp_dir().join(format!("loudpaper-before-{}", std::process::id()));
        let (new, old) = (data.join("Loudpaper"), data.join("Sayvis"));
        move_from_before(&new);
        assert!(!new.exists(), "nothing to move");
        fs::create_dir_all(old.join("Meetings")).unwrap();
        fs::create_dir_all(data.join("Voice App")).unwrap();
        fs::write(old.join("Meetings/One.md"), "kept").unwrap();
        move_from_before(&new);
        assert_eq!(fs::read_to_string(new.join("Meetings/One.md")).unwrap(), "kept");
        assert!(!old.exists() && data.join("Voice App").exists(), "the newest name's");
        // one there already is never touched
        fs::create_dir_all(&old).unwrap();
        move_from_before(&new);
        assert!(old.exists() && new.join("Meetings/One.md").exists());
        fs::remove_dir_all(&data).unwrap();
    }
}
