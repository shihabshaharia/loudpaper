// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How sure TinyASR was of each recording it's given, one "language, path" a line: `cargo run --example tiny_sure`.
//! The sound is raw 16 kHz f32. Prints the mean and the lowest log chance of its words, the seconds, and the words.

use std::io::BufRead;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("the folder of its models"));
    let load = |file: &str| tinyasr::Models::load_file(dir.join(file), dir.join("silero_vad.onnx")).expect("a model");
    let (bn, hi) = (load(&std::env::args().nth(2).unwrap()), load(&std::env::args().nth(3).unwrap()));
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Some((language, path)) = line.split_once('\t') else { continue };
        let bytes = std::fs::read(path).unwrap();
        let samples: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let mut reading = tinyasr::Transcription::new(if language == "bn" { &bn } else { &hi }, language, 1).unwrap();
        reading.push(&samples);
        reading.finish();
        let words: Vec<_> = reading.by_ref().flatten().collect();
        let mean = words.iter().map(|word| word.logp).sum::<f32>() / words.len().max(1) as f32;
        let low = words.iter().map(|word| word.logp).fold(0., f32::min);
        let text = words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ");
        println!("{language}\t{path}\t{mean:.3}\t{low:.3}\t{:.2}\t{text}", samples.len() as f32 / 16_000.);
    }
}
