// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Reads the same recordings with each English model and counts the mistakes.
//!
//!     cargo run -p voice-speech --example compare -- FOLDER_OF_WAVS scripts/voice-test.txt
//!
//! Recordings can be in any order: each is matched to the sentence it sounds most like. If a sentence was read twice, the
//! last recording counts.

use std::{collections::BTreeMap, error::Error, time::Instant};
use voice_speech::{Models, Parakeet, Transcriber, read_wav};

const MODELS: [(&str, Parakeet); 2] = [("v3", Parakeet::V3), ("v2", Parakeet::V2English)];

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Words missing, added or wrong.
fn mistakes(said: &[String], read: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=read.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, r) in read.iter().enumerate() {
            let best = (corner + usize::from(s != r)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[read.len()]
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(folder), Some(script)) = (args.next(), args.next()) else {
        return Err("usage: compare FOLDER_OF_WAVS SENTENCES.txt".into());
    };
    let script: Vec<String> = std::fs::read_to_string(script)?.lines().map(String::from).collect();
    let mut files: Vec<_> = std::fs::read_dir(folder)?.filter_map(|f| Some(f.ok()?.path())).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "wav"));
    files.sort();
    let takes: Vec<Vec<f32>> = files.iter().filter_map(|f| read_wav(f.to_str()?)).collect();

    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let mut texts = Vec::new();
    for (name, which) in MODELS {
        let transcriber = Transcriber::parakeet(&models, which)?;
        let at = Instant::now();
        texts.push(takes.iter().map(|t| transcriber.read(t, &[])).collect::<Vec<_>>());
        println!("{name}: read {} recordings in {:.1?}", takes.len(), at.elapsed());
    }

    let mut matched = BTreeMap::new();
    for take in 0..takes.len() {
        let off = |line: usize| {
            let said = words(&script[line]);
            texts.iter().map(|t| mistakes(&said, &words(&t[take]))).min().map_or(1., |m| m as f32 / said.len() as f32)
        };
        match (0..script.len()).min_by(|a, b| off(*a).total_cmp(&off(*b))) {
            Some(line) if off(line) < 0.6 => {
                matched.insert(line, take);
            }
            _ => println!("not one of the sentences: {:?}", texts[0][take]),
        }
    }

    let mut wrong = [0; MODELS.len()];
    let mut total = 0;
    for (&line, &take) in &matched {
        let said = words(&script[line]);
        total += said.len();
        println!("\n{:2}. {}", line + 1, script[line]);
        for (n, (name, _)) in MODELS.iter().enumerate() {
            let off = mistakes(&said, &words(&texts[n][take]));
            wrong[n] += off;
            println!("    {name}: {off} wrong  {}", if off == 0 { "" } else { &texts[n][take] });
        }
    }
    println!("\n{} of {} sentences, {total} words", matched.len(), script.len());
    for (n, (name, _)) in MODELS.iter().enumerate() {
        println!("{name}: {} wrong, {:.1}%", wrong[n], 100. * wrong[n] as f32 / total.max(1) as f32);
    }
    Ok(())
}
