// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Reads recordings with the English model, as the app does, and says how long each took. For trying the speech engine on
//! another kind of computer.
//!
//!     cargo run --release -p voice-speech --example read_english -- FILE.wav...

use std::time::Instant;
use voice_speech::{Models, Parakeet, Transcriber, read_wav};

fn main() {
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let started = Instant::now();
    let english = Transcriber::parakeet(&models, Parakeet::V2English).expect("the English model");
    println!("loaded in {:.1?}", started.elapsed());
    for path in std::env::args().skip(1) {
        let Some(samples) = read_wav(&path) else {
            eprintln!("can't read {path}");
            std::process::exit(1);
        };
        let started = Instant::now();
        let text = english.read(&samples, &[]);
        println!(
            "{path}: {:.1} s of sound, read in {:.1?}\n  {text}",
            samples.len() as f32 / 16_000.,
            started.elapsed()
        );
        assert!(!text.trim().is_empty(), "it heard nothing");
    }
}
