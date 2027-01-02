// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Cohere Transcribe 2.0 Nano, for English, through transcribe.cpp. Loudpaper's copy of that, in `vendor`, lets it
//! listen for names, says how sure it was, and stops it when it repeats itself.

use crate::{Error, SAMPLE_RATE};
use std::cell::{Cell, RefCell};
use transcribe_cpp::{Error as Failed, Model, RunOptions, Session, SessionOptions, TimestampKind, Transcript};

/// A recording it gets stuck on is read in halves, and those once more in halves, before what it has is kept.
const HALVES: u32 = 2;
/// Only as long as this, 2 s: shorter, there's nothing to gain.
const HALVE_FROM: usize = 2 * SAMPLE_RATE as usize;

pub struct Cohere {
    session: RefCell<Session>,
    /// How sure it was of what it last wrote without hints.
    sure: Cell<Option<f32>>,
}

impl Cohere {
    pub fn load(file: &str, threads: i32) -> Result<Self, Error> {
        let rejected = |error: Failed| {
            eprintln!("speech: Cohere: {error}");
            Error::ModelRejected("speech")
        };
        if !crate::runs_cohere() {
            eprintln!("speech: this processor is too old for Cohere's engine");
            return Err(Error::ModelRejected("speech"));
        }
        let model = Model::load(file).map_err(rejected)?;
        let options = SessionOptions { n_threads: threads, ..Default::default() };
        Ok(Self { session: RefCell::new(model.session_with(&options).map_err(rejected)?), sure: Cell::new(None) })
    }

    /// What was said, and how sure it was: the mean log chance of what it wrote. `hints` are names and words to listen
    /// for, spelled as they should come out.
    pub fn read(&self, samples: &[f32], hints: &[String]) -> (String, Option<f32>) {
        if samples.len() < crate::transcriber::LEAST {
            return (String::new(), None);
        }
        let options = RunOptions {
            language: Some("en".into()),
            timestamps: TimestampKind::None,
            vocabulary: hints.to_vec(),
            ..Default::default()
        };
        let mut heard = Vec::new();
        self.read_part(&with_faint_noise(samples), &options, HALVES, &mut heard);
        let text: Vec<&str> = heard.iter().map(|part| part.text.trim()).filter(|text| !text.is_empty()).collect();
        let sure: Vec<f32> = heard.iter().flat_map(|part| &part.tokens).map(|token| token.p.max(1e-6).ln()).collect();
        let mean = (!sure.is_empty()).then(|| sure.iter().sum::<f32>() / sure.len() as f32);
        if hints.is_empty() {
            self.sure.set(mean);
        }
        (text.join(" "), mean)
    }

    /// How sure it was of what it last wrote without hints, as [`Self::read`] gives it.
    pub fn sureness(&self) -> Option<f32> {
        self.sure.get()
    }

    fn read_part(&self, samples: &[f32], options: &RunOptions, halves: u32, heard: &mut Vec<Transcript>) {
        let read = self.session.borrow_mut().run(samples, options);
        let partly = match read {
            Ok(whole) => return heard.push(whole),
            // it repeated itself, or never came to an end: what it did write, without the repeats
            Err(Failed::OutputTruncated { partial, .. } | Failed::OutputRepetition { partial, .. }) => partial,
            Err(error) => {
                eprintln!("speech: Cohere: {error}");
                None
            }
        };
        if halves > 0 && samples.len() >= HALVE_FROM {
            eprintln!("speech: Cohere got stuck, so it's read in halves");
            let (first, second) = samples.split_at(quietest(samples));
            self.read_part(first, options, halves - 1, heard);
            self.read_part(second, options, halves - 1, heard);
        } else if let Some(partial) = partly {
            heard.push(*partial);
        }
    }
}

/// The quietest moment in the middle third.
fn quietest(samples: &[f32]) -> usize {
    const FRAME: usize = SAMPLE_RATE as usize / 20;
    let third = samples.len() / 3;
    let loud = |at: usize| samples[at..(at + FRAME).min(samples.len())].iter().map(|s| s * s).sum::<f32>();
    (third..2 * third)
        .step_by(FRAME / 2)
        .min_by(|a, b| loud(*a).total_cmp(&loud(*b)))
        .map_or(samples.len() / 2, |at| at + FRAME / 2)
}

/// Given pure digital silence, which no microphone makes, the model writes a sentence nobody said: noise far too faint
/// to hear (0.00001, a hundred thousandth of full volume) in its place, and it writes nothing. The same each time.
fn with_faint_noise(samples: &[f32]) -> Vec<f32> {
    const FAINT: f32 = 1e-5;
    let mut state = 0x2545_f491_u32;
    samples
        .iter()
        .map(|&sample| {
            // xorshift
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if sample.abs() < FAINT / 10. { (state as f32 / u32::MAX as f32 * 2. - 1.) * FAINT } else { sample }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_silence_gets_faint_noise() {
        let heard = with_faint_noise(&[0., 0.25, 0., -0.5, 0.]);
        assert_eq!((heard[1], heard[3]), (0.25, -0.5));
        assert!([0, 2, 4].iter().all(|&n| heard[n] != 0. && heard[n].abs() <= 1e-5));
    }

    #[test]
    fn a_recording_is_halved_where_its_quiet() {
        let mut samples = vec![0.3; 48_000];
        samples[20_000..22_000].fill(0.);
        assert!((20_000..22_000).contains(&quietest(&samples)));
    }
}
