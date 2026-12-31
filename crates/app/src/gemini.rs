// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Their own Gemini key: kept in a file only they can read, beside the settings and never in them, and tried before
//! it's kept. Choosing the model on this Mac instead throws the key away, so there's one or there isn't.
// TODO: in the Keychain, once releases are signed: until then macOS would ask for the Mac's password after each update

use crate::settings;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};
use voice_core::settings::Tidy;
use voice_notes::gemini::{Gemini, Key};

/// Where Google hands out keys.
pub const GET_A_KEY: &str = "https://aistudio.google.com/apikey";

/// Said before they give a key: what goes where, and who may read it.
pub const WHAT_GOES: &str = "Google gets the words of your meetings, their titles, who was invited, the notes you \
                             type and, when a meeting comes again, the last one's summary. Never the sound. With a free key, Google may use them and people there may read them. Use a \
                             paid key for private meetings, and in the UK, EU and Switzerland, where Google asks for \
                             one. What you dictate isn’t sent, unless you choose Gemini to tidy it, under Dictation.";

/// Adding a key, as setup and Settings show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Adding {
    #[default]
    No,
    /// Asked for one.
    Asked,
    /// Google is being asked whether it works.
    Checking,
    Problem(String),
}

fn path() -> Option<PathBuf> {
    match std::env::var_os("LOUDPAPER_SETTINGS") {
        Some(settings) => Some(Path::new(&settings).with_file_name("gemini-key.txt")),
        None => Some(settings::folder()?.join("gemini-key.txt")),
    }
}

pub fn key() -> Option<Key> {
    Key::new(&fs::read_to_string(path()?).ok()?)
}

/// When the key was given: meetings from before that aren't sent by themselves.
pub fn since() -> Option<SystemTime> {
    fs::metadata(path()?).ok()?.modified().ok()
}

/// Whether summaries and Ask are Gemini's. Read from the file only when it's been saved since: asked at each drawing.
pub fn chosen() -> bool {
    static LAST: Mutex<Option<(u64, bool)>> = Mutex::new(None);
    let saved = settings::saved();
    let Ok(mut last) = LAST.lock() else { return settings::load().by_gemini };
    match *last {
        Some((at, chosen)) if at == saved => chosen,
        _ => {
            let chosen = settings::load().by_gemini;
            *last = Some((saved, chosen));
            chosen
        }
    }
}

/// Gemini with their key, or why not.
/// `patient`: for a summary, which can wait a minute when the key is asking too fast.
pub fn start(patient: bool) -> Result<Gemini, String> {
    key()
        .map(|key| with(key).patient(patient))
        .ok_or_else(|| "Your Gemini key is missing. Add it again in Settings, under Meetings.".into())
}

fn with(key: Key) -> Gemini {
    let gemini = Gemini::new(key, settings::load().gemini_model);
    // a stand-in for Google, to try it: in builds for development only
    match std::env::var("LOUDPAPER_GEMINI").ok().filter(|_| cfg!(debug_assertions)) {
        Some(address) => gemini.at(address),
        None => gemini,
    }
}

/// Tries what was pasted and, if it works, keeps it and has Gemini write the summaries. Takes a few seconds: call it
/// off the app's own thread.
pub fn add(pasted: &str) -> Result<(), String> {
    let key = Key::new(pasted).ok_or("What you copied isn’t a Gemini key. Copy the key, then paste it here")?;
    with(key.clone()).check().map_err(|error| error.to_string())?;
    keep(&key).map_err(|error| format!("Couldn’t save the key: {error}"))?;
    let mut saved = settings::load();
    (saved.summaries, saved.by_gemini, saved.summaries_by) = (Some(true), true, None);
    settings::save(&saved).map_err(|error| format!("Couldn’t save it: {error}"))?;
    eprintln!("gemini: a key was added");
    Ok(())
}

/// Has Gemini write the summaries again, with the key that's here. What was said until now isn't sent by itself.
pub fn choose() -> Result<(), String> {
    let couldnt = |error: io::Error| format!("Couldn’t save it: {error}");
    let key = key().ok_or("There’s no Gemini key here")?;
    // the file's time is since when
    keep(&key).map_err(couldnt)?;
    let mut saved = settings::load();
    (saved.summaries, saved.by_gemini, saved.summaries_by) = (Some(true), true, None);
    settings::save(&saved).map_err(couldnt)
}

fn keep(key: &Key) -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::other("no folder for it"))?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // written whole, then swapped in, and nobody else's to read from the first
    let new = path.with_extension("new");
    let _ = fs::remove_file(&new);
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(key.secret().as_bytes())?;
    fs::rename(new, path)
}

/// Throws the key away; the model on this Mac writes the summaries, if they're on.
pub fn remove() -> Result<(), String> {
    // the key last: if the settings can't be saved, nothing has changed
    let mut saved = settings::load();
    saved.by_gemini = false;
    if saved.tidy == Tidy::Gemini {
        saved.tidy = Tidy::Off;
    }
    settings::save(&saved).map_err(|error| format!("Couldn’t save it: {error}"))?;
    match path().map(fs::remove_file) {
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => Err(format!("Couldn’t delete the key: {error}")),
        _ => {
            eprintln!("gemini: the key was removed");
            Ok(())
        }
    }
}
