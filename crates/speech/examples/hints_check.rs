// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether a list of hints changes what's heard in recordings that don't need them, and how much slower it reads.
//!
//!     cargo run --release -p voice-speech --example hints_check -- HINTS.txt FILE.wav [FILE.wav ...]
//!
//! Prints each recording read without hints and with them, when they differ, then the time each way. Also reads ten
//! seconds of silence and of faint noise, which must stay empty.

use std::{error::Error, time::Instant};
use voice_speech::{Models, Parakeet, SAMPLE_RATE, Transcriber, read_wav};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let list = std::fs::read_to_string(args.next().ok_or("usage: hints_check HINTS.txt FILE.wav ...")?)?;
    let hints: Vec<String> =
        list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let transcriber = Transcriber::parakeet(&models, Parakeet::V2English)?;
    let mut recordings: Vec<(String, Vec<f32>)> =
        args.filter_map(|path| Some((path.clone(), read_wav(&path)?))).collect();
    let ten = 10 * SAMPLE_RATE as usize;
    recordings.push(("silence".into(), vec![0.0; ten]));
    // a fan or a hum: quiet, steady noise
    let noise = (0..ten).map(|n| 0.003 * ((n as f32 * 12.9898).sin() * 43_758.547).fract()).collect();
    recordings.push(("faint noise".into(), noise));
    let (mut plain_time, mut hinted_time, mut changed) = (0.0, 0.0, 0);
    for (name, samples) in &recordings {
        let started = Instant::now();
        let plain = transcriber.read(samples, &[]);
        plain_time += started.elapsed().as_secs_f32();
        let started = Instant::now();
        let hinted = transcriber.read(samples, &hints);
        hinted_time += started.elapsed().as_secs_f32();
        if plain != hinted {
            changed += 1;
            println!("{name}\n  without: {plain}\n  with:    {hinted}");
        }
    }
    println!(
        "{} hints, {} recordings, {changed} changed; {plain_time:.1} s without hints, {hinted_time:.1} s with",
        hints.len(),
        recordings.len()
    );
    Ok(())
}
