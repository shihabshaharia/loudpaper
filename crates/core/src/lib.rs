// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Everything the app decides without touching the microphone, the screen or the keyboard. Time is passed in as
//! milliseconds and work comes back as values, so all of it can be tested without any of those.

pub mod ahead;
pub mod calendar;
pub mod calls;
pub mod clean;
pub mod common_words;
pub mod echo;
pub mod echo_detect;
pub mod feedback;
pub mod fixes;
pub mod handsfree;
pub mod hold;
pub mod known_voices;
pub mod lang;
pub mod names;
pub mod numbers;
pub mod onboarding;
pub mod output;
pub mod quieter;
pub mod roman;
pub mod router;
pub mod session;
pub mod settings;
pub mod silent_mic;
pub mod sounds_like;
pub mod spelled_english;
pub mod talk_key;
pub mod transcript;
pub mod versions;
pub mod voices;
pub mod words;
pub mod work_words;

pub use lang::Language;

/// Milliseconds on any clock that only goes forward.
pub type Millis = u64;
