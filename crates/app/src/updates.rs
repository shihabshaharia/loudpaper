// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether a newer Loudpaper is out. Once a day it asks for the list of releases on GitHub, unless that's turned off in
//! Settings; nothing about the person or their Mac is put in the request. Only a version number is taken from the
//! answer. The new one is then fetched too, unless they'd rather say when, and [`place`] puts it in place the next time
//! Loudpaper closes. Where it can't, its page opens in the browser, and they do it by hand.

#[cfg_attr(not(target_os = "macos"), path = "updates/place_elsewhere.rs")]
pub mod place;

use crate::{meetings_window::notes::When, settings, store};
use std::{
    process::Stdio,
    sync::Mutex,
    thread,
    time::{Duration, SystemTime},
};
use voice_core::versions::{Version, newest};

/// Where Loudpaper is given out.
pub const VERSIONS: &str = "https://github.com/shihabshaharia/loudpaper/releases";
/// The same list for programs. Unlike what GitHub calls the latest release, it has the ones marked as pre-releases.
const FEED: &str = "https://github.com/shihabshaharia/loudpaper/releases.atom";
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// After one that got no answer: the Mac may have been offline.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// What's known of newer versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// Not looked yet, or it couldn't by itself.
    Unknown,
    Looking,
    /// This is the newest.
    Current,
    /// One is out, and theirs to get.
    New(Version),
    /// It's being fetched.
    Getting(Version),
    /// It's here, and goes in place when Loudpaper restarts.
    Ready(Version),
    /// They asked, and there was no answer.
    NoAnswer,
}

struct State {
    news: News,
    next: Option<SystemTime>,
}

static STATE: Mutex<State> = Mutex::new(State { news: News::Unknown, next: None });

pub fn news() -> News {
    STATE.lock().map_or(News::Unknown, |state| state.news)
}

/// Called often: looks when it's time to, if they let it. Never for the Store's copy, which the Store looks after.
pub fn tend(allowed: bool) {
    if store::is_from_store() {
        return;
    }
    // by the clock on the wall: a Mac asleep most of the day still looks each day
    let due = STATE.lock().is_ok_and(|state| {
        let now = SystemTime::now();
        // one far ahead is from a clock set back since
        state.next.is_none_or(|next| now >= next || next.duration_since(now).is_ok_and(|left| left > EVERY))
    });
    if allowed && due {
        look(false);
    }
}

/// Looks now, in the background. `asked` by a click, it says when there's no answer.
pub fn look(asked: bool) {
    let before = {
        let Ok(mut state) = STATE.lock() else { return };
        if state.news == News::Looking {
            return;
        }
        if matches!(state.news, News::Getting(_)) {
            return;
        }
        state.next = Some(SystemTime::now() + AGAIN);
        // one that's ready stays so while a newer one is looked for
        if matches!(state.news, News::Ready(_)) {
            state.news
        } else {
            std::mem::replace(&mut state.news, News::Looking)
        }
    };
    thread::spawn(move || {
        place::tidy();
        let found = ask();
        let waiting = place::waiting();
        let news = match found {
            Some(version) if waiting == Some(version) => News::Ready(version),
            Some(version) if place::own().is_some_and(|own| version > own) => News::New(version),
            Some(_) => News::Current,
            // one found before is still out
            None if asked && !matches!(before, News::New(_) | News::Ready(_)) => News::NoAnswer,
            None => before,
        };
        if found.is_some()
            && let Ok(mut state) = STATE.lock()
        {
            state.next = Some(SystemTime::now() + EVERY);
        }
        count();
        say(news);
        if let News::New(version) = news
            && settings::load().updates_itself()
            && place::can_get(version)
        {
            fetch(version);
        }
    });
}

fn say(news: News) {
    let Ok(mut state) = STATE.lock() else { return };
    if state.news != news {
        state.news = news;
        eprintln!("updates: {news:?}");
    }
}

/// They want it: fetches it in the background, or opens its page where that can't be.
pub fn get(version: Version) {
    if !matches!(news(), News::New(_)) {
        return;
    }
    if !place::can_get(version) {
        return crate::onboarding::open_settings(VERSIONS);
    }
    say(News::Getting(version));
    thread::spawn(move || fetch(version));
}

fn fetch(version: Version) {
    say(News::Getting(version));
    let got = place::fetch(version);
    if got == Err(place::Trouble::Offline) {
        eprintln!("updates: {version} didn't come");
        // looked for again soon, and with that fetched
        if let Ok(mut state) = STATE.lock() {
            state.next = Some(SystemTime::now() + AGAIN);
        }
    }
    say(if got.is_ok() { News::Ready(version) } else { News::New(version) });
}

/// They'd rather say when, from now on: one that came by itself isn't put in place.
pub fn not_by_itself() {
    place::drop_waiting();
    if let News::Ready(version) = news() {
        say(News::New(version));
    }
}

/// The newest version there is, or None with no answer, or none out.
fn ask() -> Option<Version> {
    // a made-up list, to try it: in builds for development only
    let other = std::env::var("LOUDPAPER_RELEASES").ok().filter(|_| cfg!(debug_assertions));
    let out = crate::helper(crate::fetch::CURL)
        .args(["--fail", "--location", "--silent", "--max-time", "20", "--max-filesize", "5000000"])
        .args(["--proto", if other.is_some() { "=http,https" } else { "=https" }])
        .arg(other.as_deref().unwrap_or(FEED))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| newest(&String::from_utf8_lossy(&out.stdout))).flatten()
}

/// How many Macs Loudpaper is used on, about, without knowing whose: each fetches this small file of its own version once
/// a day, along with looking for a new one, and GitHub counts how often a file is fetched. Nothing is sent but the
/// asking, there's no number to know a Mac by, and it goes with "Look for new versions".
fn count() {
    let Some(today) = When::now().map(|now| format!("{}-{:02}-{:02}", now.year, now.month, now.day)) else { return };
    let Some(counted) = settings::beside("Counted.txt") else { return };
    // builds for development aren't anyone's
    if cfg!(debug_assertions)
        || settings::is_test_copy()
        || std::fs::read_to_string(&counted).is_ok_and(|day| day.trim() == today)
    {
        return;
    }
    let file = format!("{VERSIONS}/download/v{}/daily-count.txt", env!("CARGO_PKG_VERSION"));
    let fetched = crate::helper(crate::fetch::CURL)
        .args(["--fail", "--location", "--silent", "--max-time", "20", "--max-filesize", "10000", "--proto", "=https"])
        .arg(file)
        .stdin(Stdio::null())
        .output();
    if fetched.is_ok_and(|out| out.status.success())
        && let Err(error) = std::fs::write(&counted, today)
    {
        eprintln!("updates: {error}");
    }
}

/// Whether to say on Home that `version` is out: not once they've said not now to it.
pub fn is_told(version: Version) -> bool {
    settings::load().not_now_to.as_deref().and_then(Version::parse).is_none_or(|not_now| version > not_now)
}
