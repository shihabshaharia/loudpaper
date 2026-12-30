// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! For each recording in recordings/<code>/, prints what each cheap signal says, as tab-separated lines, to try ways of
//! combining them: Whisper tiny's and base's chances of en, bn and hi, and how many words Parakeet heard per second of
//! speech, and VoxLingua's chances of en, bn and hi.
//!
//!     cargo run --release -p voice-speech --example features -- recordings > features.tsv

use std::{fs, path::PathBuf};
use voice_speech::{LanguageId, Models, Parakeet, Spotter, Transcriber, read_wav};

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or("recordings".into()));
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let tiny = Spotter::whisper(&models, "tiny").expect("tiny");
    let base = Spotter::whisper(&models, "base").expect("base");
    let english = Transcriber::parakeet(&models, Parakeet::V2English).expect("parakeet");
    let vox = LanguageId::new(&models).expect("voxlingua");
    println!(
        "said\tfile\tseconds\ttiny_en\ttiny_bn\ttiny_hi\tbase_en\tbase_bn\tbase_hi\tparakeet_words\tvox_en\tvox_bn\tvox_hi\tsureness"
    );
    for said in ["en", "bn", "hi", "mixed"] {
        let Ok(dir) = fs::read_dir(root.join(said)) else { continue };
        let mut files: Vec<PathBuf> = dir.filter_map(Result::ok).map(|e| e.path()).collect();
        files.sort();
        for file in files {
            let Some(samples) = read_wav(&file.to_string_lossy()) else { continue };
            let chance = |s: &Spotter| {
                let c = s.chances(&samples);
                ["en", "bn", "hi"].map(|code| c.iter().find(|(l, _)| l == code).map_or(0., |(_, p)| *p))
            };
            let (t, b) = (chance(&tiny), chance(&base));
            let (heard, sure) = english.read_with_sureness(&samples);
            let (words, sure) = (heard.split_whitespace().count(), sure.unwrap_or(-9.));
            let v = vox.chances(&samples);
            let v = ["en", "bn", "hi"].map(|code| v.iter().find(|(l, _)| l == code).map_or(0., |(_, p)| *p));
            println!(
                "{said}\t{}\t{:.1}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{words}\t{:.4}\t{:.4}\t{:.4}\t{sure:.3}",
                file.file_name().unwrap_or_default().to_string_lossy(),
                samples.len() as f64 / 16_000.0,
                t[0],
                t[1],
                t[2],
                b[0],
                b[1],
                b[2],
                v[0],
                v[1],
                v[2]
            );
        }
    }
}
