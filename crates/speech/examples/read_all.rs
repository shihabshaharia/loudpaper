// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Reads each recording with every language's model, to see what was said.
//!
//!     cargo run --release -p voice-speech --example read_all -- FILE.wav...

use voice_speech::{Models, Parakeet, Transcriber, read_wav};

/// PIECE_BN=10 reads Bangla in pieces of up to 10 s; 40 by default, as English.
fn piece(code: &str) -> f32 {
    std::env::var(format!("PIECE_{}", code.to_uppercase())).ok().and_then(|s| s.parse().ok()).unwrap_or(40.)
}

fn main() {
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let readers = [
        ("en", Transcriber::parakeet(&models, Parakeet::V2English).expect("english")),
        ("bn", Transcriber::bangla(&models).expect("bangla").in_pieces_of(piece("bn"))),
        ("hi", Transcriber::hindi(&models).expect("hindi").in_pieces_of(piece("hi"))),
    ];
    let only = std::env::var("ONLY").ok();
    for path in std::env::args().skip(1) {
        let Some(samples) = read_wav(&path) else { continue };
        println!("##### {path} {:.1} s", samples.len() as f64 / 16_000.0);
        for (code, reader) in readers.iter().filter(|(c, _)| only.as_deref().is_none_or(|o| o == *c)) {
            println!("{code}: {}", reader.read(&samples, &[]));
        }
    }
}
