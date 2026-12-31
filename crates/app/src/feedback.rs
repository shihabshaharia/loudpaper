// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Asking how a dictation or a summary was. A thumb up stays on this Mac; one down leads to GitHub, where they write
//! what went wrong themselves.

use crate::{app_log, onboarding::open_settings, settings};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use voice_core::feedback::{self, AGAIN_DAYS, AGAIN_GOOD_DAYS, About, Wrong};

/// The oldest go first.
const KEPT: usize = 500;

fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() / 86_400)
}

/// Whether to ask how the dictation just typed was, the `typed`th since the app opened.
pub fn is_due(typed: u32) -> bool {
    // the file isn't read after each dictation
    if typed < feedback::AFTER {
        return false;
    }
    let saved = settings::load();
    saved.ask_feedback && feedback::is_due(typed, today(), saved.feedback_after)
}

fn not_for(days: u64) {
    let mut saved = settings::load();
    saved.feedback_after = Some(today() + days);
    if let Err(error) = settings::save(&saved) {
        eprintln!("feedback: {error}");
    }
}

pub fn asked() {
    eprintln!("feedback: asked how a dictation was");
    not_for(AGAIN_DAYS);
}

pub fn was_good() {
    not_for(AGAIN_GOOD_DAYS);
}

/// Opens the page to say more on, in the browser. Off the app's own thread, which has the shortcut to watch.
pub fn report(about: About, wrong: Wrong) {
    thread::spawn(move || {
        let macos = Command::new("/usr/bin/sw_vers").arg("-productVersion").output();
        let macos = macos.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default();
        open_settings(&feedback::link(about, wrong, env!("CARGO_PKG_VERSION"), &macos));
    });
}

/// The meetings whose summary they've said something about, by file name: not asked about again. Read once.
static TOLD: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// Whether to ask at all, and `settings::saved()` as of when that was read: it's looked at with each drawing.
static WANTED: Mutex<Option<(u64, bool)>> = Mutex::new(None);

fn path() -> Option<PathBuf> {
    Some(settings::folder()?.join("Summaries rated.txt"))
}

fn read() -> Vec<String> {
    let text = path().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

/// Whether to ask how this meeting's summary is.
pub fn asks_about(meeting: &Path) -> bool {
    let now = settings::saved();
    let wanted = WANTED.lock().is_ok_and(|mut wanted| match *wanted {
        Some((at, yes)) if at == now => yes,
        _ => wanted.insert((now, settings::load().ask_feedback)).1,
    });
    let name = app_log::file_name(meeting);
    wanted && TOLD.lock().is_ok_and(|mut told| !told.get_or_insert_with(read).contains(&name))
}

/// They've said how it is.
pub fn told_about(meeting: &Path) {
    let Ok(mut told) = TOLD.lock() else { return };
    let told = told.get_or_insert_with(read);
    told.push(app_log::file_name(meeting));
    let extra = told.len().saturating_sub(KEPT);
    told.drain(..extra);
    if let Some(path) = path()
        && let Err(error) = fs::write(path, told.join("\n") + "\n")
    {
        eprintln!("feedback: {error}");
    }
}
