// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether the microphone in use sends nothing at all: muted, or shut off with the laptop's lid. A quiet room is never
//! that quiet.

use crate::Millis;

/// The loudest sample a switched-off microphone sends. A working one's own hiss is well over this.
const NOTHING: f32 = 1e-4;
/// Bluetooth ones send silence for their first second or two.
const FOR_MS: Millis = 2_500;

#[derive(Clone, Copy, Debug)]
pub struct SilentMic {
    heard_at: Millis,
}

impl SilentMic {
    /// When the microphone was opened.
    pub fn new(now: Millis) -> Self {
        Self { heard_at: now }
    }

    /// What came in since the last call, which may be nothing. True while it has been silent too long.
    pub fn heard(&mut self, samples: &[f32], now: Millis) -> bool {
        if samples.iter().any(|s| s.abs() > NOTHING) {
            self.heard_at = now;
        }
        now.saturating_sub(self.heard_at) >= FOR_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_so_once_nothing_came_for_a_while() {
        let mut mic = SilentMic::new(1_000);
        assert!(!mic.heard(&[0.; 160], 1_000 + FOR_MS - 1));
        assert!(mic.heard(&[0.; 160], 1_000 + FOR_MS));
        assert!(mic.heard(&[], 1_000 + FOR_MS * 2), "no sound at all counts too");
    }

    #[test]
    fn a_quiet_room_is_not_silence() {
        let mut mic = SilentMic::new(0);
        for at in 1..100 {
            assert!(!mic.heard(&[0., 0.0004, -0.0003], at * 100));
        }
    }

    #[test]
    fn turned_back_on_it_is_fine_again() {
        let mut mic = SilentMic::new(0);
        assert!(mic.heard(&[0.; 4], FOR_MS));
        assert!(!mic.heard(&[0.02], FOR_MS + 100));
    }
}
