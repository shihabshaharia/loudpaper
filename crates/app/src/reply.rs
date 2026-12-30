// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A reply said on the Action items page: what's said there isn't typed anywhere, but written up as a message to change,
//! copy and send themselves. By the notes model on this Mac, never by Gemini: what's dictated doesn't leave the Mac.
//! With no model here, or one that's busy, their own words are there to change.

use crate::local_notes;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use voice_notes::yours;

/// How what's being said for a reply is getting on.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Now {
    /// Nothing is being said for one.
    #[default]
    None,
    Listening,
    /// Its words are being read.
    Reading,
    /// What was said; None when it was nothing, or was stopped.
    Said(Option<String>),
}

static NOW: Mutex<(Now, Option<(f32, Instant)>)> = Mutex::new((Now::None, None));

/// Return ended it, so it's to be sent and not only kept.
static SENT: AtomicBool = AtomicBool::new(false);
/// The microphone has a dictation for another app.
static DICTATING: AtomicBool = AtomicBool::new(false);

/// Said by the app before it tells the words: Return ended it.
pub fn sent() {
    SENT.store(true, Ordering::Relaxed);
}

/// Whether Return ended it, once: after it, it's as if it hadn't.
pub fn take_sent() -> bool {
    SENT.swap(false, Ordering::Relaxed)
}

/// Said by the app at every look.
pub fn set_dictating(on: bool) {
    DICTATING.store(on, Ordering::Relaxed);
}

pub fn is_dictating() -> bool {
    DICTATING.load(Ordering::Relaxed)
}

/// Said by the app, which listens.
pub fn tell(now: Now) {
    if let Ok(mut held) = NOW.lock() {
        held.0 = now;
    }
}

/// How loud it is, while it listens.
pub fn heard(samples: &[f32]) {
    let loud = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    if let Ok(mut held) = NOW.lock() {
        // up at once and down slowly, as a voice sounds
        let before = held.1.map_or(0., |(level, _)| level * 0.86);
        held.1 = Some(((loud * 9.).min(1.).max(before), Instant::now()));
    }
}

pub fn level() -> f32 {
    NOW.lock()
        .ok()
        .and_then(|held| held.1)
        .filter(|(_, at)| at.elapsed().as_millis() < 400)
        .map_or(0., |(level, _)| level)
}

pub fn now() -> Now {
    NOW.lock().map(|held| held.0.clone()).unwrap_or_default()
}

/// What was said, once: after it there's nothing.
pub fn take() -> Option<Option<String>> {
    let mut held = NOW.lock().ok()?;
    match std::mem::take(&mut held.0) {
        Now::Said(said) => Some(said),
        other => {
            held.0 = other;
            None
        }
    }
}

/// The message to `to` about `what`, from what was said. Takes a few seconds: not on the app's own thread.
pub fn write(to: Option<&str>, what: &str, waits: bool, said: &str) -> String {
    match local_notes::on_this_mac(|engine| yours::reply(engine, to, what, waits, said)) {
        Ok(Some(message)) => message,
        Ok(None) => said.trim().to_string(),
        Err(error) => {
            eprintln!("reply: as it was said: {error}");
            said.trim().to_string()
        }
    }
}

/// What was said to put on the list, as one line or several. May take a few seconds, as [`write`] does.
pub fn things_to_do(said: &str) -> Vec<String> {
    if yours::may_be_several(said)
        && let Ok(all) = local_notes::on_this_mac(|engine| Ok(yours::spoken(engine, said)))
    {
        return all;
    }
    vec![said.trim().trim_end_matches(['.', '।']).to_string()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_is_taken_once() {
        tell(Now::Listening);
        assert_eq!(take(), None);
        assert_eq!(now(), Now::Listening, "still");
        tell(Now::Said(Some("it's ready".into())));
        assert_eq!(take(), Some(Some("it's ready".into())));
        assert_eq!((take(), now()), (None, Now::None));
        // Return is told apart from Stop, and only for the one it ended
        sent();
        assert!(take_sent() && !take_sent());
        heard(&[0.2; 160]);
        assert!(level() > 0.9);
    }
}
