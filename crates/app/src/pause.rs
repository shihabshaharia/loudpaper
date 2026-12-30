// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A dictation started by the wake word has no key to let go of: it ends when the speaker stops talking.

use voice_core::Millis;
use voice_speech::{Listener, Models};

/// Quiet this long after speaking ends it, on top of the half second the silence filter waits.
const END_AFTER_MS: Millis = 900;
/// Nothing said this long after the wake word: it was a false start.
const NOTHING_SAID_MS: Millis = voice_core::handsfree::AWAKE_MS;

#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    /// They spoke and stopped: read it.
    Finished,
    /// They never spoke: throw it away.
    NothingSaid,
}

pub struct EndOnPause {
    listener: Listener,
    began: Millis,
    spoke: bool,
    quiet_since: Option<Millis>,
}

impl EndOnPause {
    pub fn new(models: &Models, now: Millis) -> Option<Self> {
        let listener = Listener::new(models, None).map_err(|error| eprintln!("wake word: {error}")).ok()?;
        Some(Self { listener, began: now, spoke: false, quiet_since: None })
    }

    /// The dictation's latest sound: whether it's over.
    pub fn heard(&mut self, samples: &[f32], now: Millis) -> Option<Ending> {
        drop(self.listener.push(samples));
        if self.listener.speaking() {
            self.spoke = true;
            self.quiet_since = None;
            return None;
        }
        if !self.spoke {
            return (now.saturating_sub(self.began) >= NOTHING_SAID_MS).then_some(Ending::NothingSaid);
        }
        let since = *self.quiet_since.get_or_insert(now);
        (now.saturating_sub(since) >= END_AFTER_MS).then_some(Ending::Finished)
    }
}
