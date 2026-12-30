// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether they're dictating and how loud, for the face in setup.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

static DICTATING: AtomicBool = AtomicBool::new(false);
static LEVEL: Mutex<Option<(f32, Instant)>> = Mutex::new(None);

/// Said by the app at every look.
pub fn set_dictating(on: bool) {
    DICTATING.store(on, Ordering::Relaxed);
}

pub fn is_dictating() -> bool {
    DICTATING.load(Ordering::Relaxed)
}

/// How loud it is, while it listens.
pub fn heard(samples: &[f32]) {
    let loud = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    if let Ok(mut held) = LEVEL.lock() {
        // up at once and down slowly, as a voice sounds
        let before = held.map_or(0., |(level, _)| level * 0.86);
        *held = Some(((loud * 9.).min(1.).max(before), Instant::now()));
    }
}

pub fn level() -> f32 {
    LEVEL
        .lock()
        .ok()
        .and_then(|held| *held)
        .filter(|(_, at)| at.elapsed().as_millis() < 400)
        .map_or(0., |(level, _)| level)
}
