// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Wake word, silence filter and speech to text through sherpa-onnx. Nothing here talks to the network.
//!
//! All audio is 16 kHz mono, samples from -1 to 1.

mod cohere;
mod language_id;
mod listener;
mod models;
mod pieces;
pub mod regroup;
mod spotter;
mod threads;
mod transcriber;
mod voiceprint;

pub use language_id::LanguageId;
pub use listener::{Eagerness, Heard, Listener};
pub use models::{English, Models, Parakeet, runs_cohere};
pub use spotter::Spotter;
pub use threads::threads;
pub use transcriber::Transcriber;
pub use voiceprint::Voiceprints;

pub const SAMPLE_RATE: i32 = 16_000;

/// Turns a microphone's own rate into [`SAMPLE_RATE`], a piece at a time.
pub struct Resampler(Option<sherpa_onnx::LinearResampler>);

impl Resampler {
    pub fn new(from: u32) -> Option<Self> {
        let from = i32::try_from(from).ok()?;
        if from == SAMPLE_RATE {
            return Some(Self(None));
        }
        sherpa_onnx::LinearResampler::create(from, SAMPLE_RATE).map(|r| Self(Some(r)))
    }

    /// A sample that isn't a number (a device's NaN or infinity) comes out as silence: the models abort on one.
    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        let samples: Vec<f32> = samples.iter().map(|s| if s.is_finite() { *s } else { 0. }).collect();
        match &self.0 {
            Some(r) => r.resample(&samples, false),
            None => samples,
        }
    }
}

/// `None` unless it is a WAV file at [`SAMPLE_RATE`].
pub fn read_wav(path: &str) -> Option<Vec<f32>> {
    let wave = std::path::Path::new(path).is_file().then(|| sherpa_onnx::Wave::read(path))??;
    (wave.sample_rate() == SAMPLE_RATE).then(|| wave.samples().to_vec())
}

/// Writes a WAV file at [`SAMPLE_RATE`]. False when it couldn't.
pub fn write_wav(path: &str, samples: &[f32]) -> bool {
    sherpa_onnx::write(path, samples, SAMPLE_RATE)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A model file isn't on this computer yet.
    ModelMissing(std::path::PathBuf),
    /// The files are there but sherpa-onnx wouldn't load them. Its own message goes to stderr.
    ModelRejected(&'static str),
    /// The wake word can't be spelled with the letters the keyword model knows.
    WakeWordUnsupported(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ModelMissing(path) => write!(f, "model file missing: {}", path.display()),
            Self::ModelRejected(which) => write!(f, "the {which} model could not be loaded"),
            Self::WakeWordUnsupported(word) => {
                write!(f, "\"{word}\" can't be used as a wake word: English letters only")
            }
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_that_isnt_a_number_comes_out_as_silence() {
        let odd = [f32::NAN, 0.5, f32::INFINITY, f32::NEG_INFINITY];
        assert_eq!(Resampler::new(16_000).unwrap().push(&odd), [0., 0.5, 0., 0.]);
        let resampled = Resampler::new(48_000).unwrap().push(&odd.repeat(300));
        assert!(!resampled.is_empty() && resampled.iter().all(|s| s.is_finite()));
    }
}
