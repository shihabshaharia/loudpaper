// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Tries reading recordings in pieces cut at pauses, each in the language it sounds like, with the rule the app uses for
//! a whole dictation: English if the English model writes a word a second (or a word, where VoxLingua agrees), else
//! VoxLingua between Bangla and Hindi. Pieces too short to tell take a neighbour's language; neighbours in the same
//! language are read together.
//!
//!     cargo run --release -p voice-speech --example switching -- FILE.wav ...

use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::error::Error;
use voice_speech::{LanguageId, Models, Parakeet, Transcriber, read_wav};

const MODELS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../models");
const RATE: usize = 16_000;
/// Shorter pieces are too short to tell, and take their neighbour's language.
const TELLS_FROM: usize = RATE;

fn main() -> Result<(), Box<dyn Error>> {
    let models = Models::new(MODELS);
    let vad = VoiceActivityDetector::create(
        &VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(format!("{MODELS}/silero_vad.onnx")),
                threshold: 0.4,
                min_silence_duration: 0.25,
                min_speech_duration: 0.25,
                window_size: 512,
                max_speech_duration: 20.0,
            },
            sample_rate: RATE as i32,
            num_threads: 1,
            ..Default::default()
        },
        60.0,
    )
    .ok_or("vad")?;
    let id = LanguageId::new(&models)?;
    let english = Transcriber::parakeet(&models, Parakeet::V2English)?;
    let bangla = Transcriber::bangla(&models)?;
    let hindi = Transcriber::hindi(&models)?;
    for file in std::env::args().skip(1) {
        let samples = read_wav(&file).ok_or("needs a 16 kHz WAV")?;
        vad.reset();
        vad.clear();
        let mut spans = Vec::new();
        let mut take = |vad: &VoiceActivityDetector| {
            while let Some(s) = vad.front() {
                let start = s.start() as usize;
                spans.push((start, start + s.samples().len()));
                vad.pop();
            }
        };
        for w in samples.chunks(512) {
            vad.accept_waveform(w);
            take(&vad);
        }
        vad.flush();
        take(&vad);
        println!("##### {file} {:.1} s, {} pieces", samples.len() as f64 / RATE as f64, spans.len());
        // each piece's language, or None when too short to tell
        let mut said: Vec<Option<&str>> = spans
            .iter()
            .map(|&(from, to)| {
                let piece = &samples[from.saturating_sub(RATE / 10)..(to + RATE / 10).min(samples.len())];
                if to - from < TELLS_FROM {
                    return None;
                }
                let chances = id.chances(piece);
                let chance = |code: &str| chances.iter().find(|(c, _)| c == code).map_or(0., |(_, p)| *p);
                let (heard, sure) = english.read_with_sureness(piece);
                let words = heard.split_whitespace().count();
                println!("      English model: {heard:?}, sureness {sure:?}");
                let seconds = piece.len() as f32 / RATE as f32;
                let is_english =
                    words >= 1 && (words as f32 >= seconds || chance("en") >= chance("bn").max(chance("hi")));
                let language = if is_english {
                    "en"
                } else if chance("bn") >= chance("hi") {
                    "bn"
                } else {
                    "hi"
                };
                println!(
                    "  {:5.1}–{:5.1} s  English model {words} words, VoxLingua en {:.2} bn {:.2} hi {:.2} → {language}",
                    from as f64 / RATE as f64,
                    to as f64 / RATE as f64,
                    chance("en"),
                    chance("bn"),
                    chance("hi")
                );
                Some(language)
            })
            .collect();
        // too short to tell: the language before, or after at the start
        for n in 0..said.len() {
            if said[n].is_none() {
                said[n] = said[..n].iter().rev().chain(said[n + 1..].iter()).flatten().next().copied();
            }
        }
        // neighbours in the same language, read together
        let mut runs: Vec<(&str, usize, usize)> = Vec::new();
        for (&(from, to), language) in spans.iter().zip(&said) {
            let language = language.unwrap_or("en");
            match runs.last_mut() {
                Some(run) if run.0 == language => run.2 = to,
                _ => runs.push((language, from, to)),
            }
        }
        let mut whole = Vec::new();
        for (language, from, to) in runs {
            let piece = &samples[from.saturating_sub(RATE / 10)..(to + RATE / 10).min(samples.len())];
            let text = match language {
                "bn" => bangla.read(piece, &[]),
                "hi" => hindi.read(piece, &[]),
                _ => english.read(piece, &[]),
            };
            println!("  [{language}] {text}");
            whole.push(text);
        }
        println!("  = {}", whole.join(" "));
    }
    Ok(())
}
