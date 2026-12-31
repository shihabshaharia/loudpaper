// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Short sounds for what the person can't always see: a dictation has begun, it's over, a meeting's summary is ready.
//! And for what's good to hear: something is ticked off, or everything is. Soft kalimba notes, made for Loudpaper with earshot, which leaves them free to use.

use crate::settings;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// The microphone is open: talk.
    Start,
    /// Heard, and being written.
    Stop,
    /// A meeting's summary is there to read.
    Ready,
    /// Something is ticked off.
    Done,
    /// The last of what they had to do is.
    AllDone,
}

impl Sound {
    fn wav(self) -> &'static [u8] {
        match self {
            Self::Start => include_bytes!("../sounds/start.wav"),
            Self::Stop => include_bytes!("../sounds/stop.wav"),
            Self::Ready => include_bytes!("../sounds/ready.wav"),
            Self::Done => include_bytes!("../sounds/done.wav"),
            Self::AllDone => include_bytes!("../sounds/all-done.wav"),
        }
    }
}

static HUSHED: AtomicBool = AtomicBool::new(false);

/// No sounds while a meeting is being recorded: from the speakers they'd go into the call, and into its notes.
pub fn hush(on: bool) {
    HUSHED.store(on, Ordering::Relaxed);
}

/// Whether a meeting is being recorded, when nothing is played.
pub fn hushed() -> bool {
    HUSHED.load(Ordering::Relaxed)
}

/// Plays it, unless sounds are turned off in Settings. Returns at once.
pub fn play(sound: Sound) {
    if !HUSHED.load(Ordering::Relaxed) && settings::load().sounds {
        system::play(sound.wav());
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::AllocAnyThread;
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSData;

    pub fn play(wav: &'static [u8]) {
        // a new one each time, so one still ringing doesn't keep the next from playing; AppKit holds it until it ends
        match NSSound::initWithData(NSSound::alloc(), &NSData::with_bytes(wav)) {
            Some(sound) if sound.play() => {}
            _ => eprintln!("sounds: couldn't play one"),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use windows::{
        Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT},
        core::PCWSTR,
    };

    pub fn play(wav: &'static [u8]) {
        // SAFETY: with SND_MEMORY it's the sound itself, which is part of the program and so there until it has played
        let played = unsafe { PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
        if !played.as_bool() {
            eprintln!("sounds: couldn't play one");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_short_quiet_and_its_own() {
        let all = [Sound::Start, Sound::Stop, Sound::Ready, Sound::Done, Sound::AllDone].map(Sound::wav);
        for wav in all {
            assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
            // 16-bit mono at 48 kHz
            let seconds = wav.len() as f32 / 96_000.;
            assert!((0.2..0.9).contains(&seconds), "{seconds} s");
            let loudest = wav[44..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s).unsigned_abs()).max();
            assert!((2_000..20_000).contains(&loudest.unwrap()), "{loudest:?}");
        }
        assert!((1..all.len()).all(|n| !all[..n].contains(&all[n])));
    }
}
