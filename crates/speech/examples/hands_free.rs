// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Plays a 16 kHz mono WAV file through hands-free mode and prints what the app would do.
//!
//!     cargo run --release -p voice-speech --example hands_free -- Benji recording.wav

use std::{error::Error, time::Instant};
use voice_core::{Language, handsfree::HandsFree, router::AppCatalog};
use voice_speech::{Heard, Listener, Models, Parakeet, SAMPLE_RATE, Transcriber};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(wake_word), Some(path)) = (args.next(), args.next()) else {
        return Err("usage: hands_free WAKE_WORD FILE.wav".into());
    };
    let wave = sherpa_onnx::Wave::read(&path).ok_or("can't read that WAV file")?;
    if wave.sample_rate() != SAMPLE_RATE {
        return Err("the WAV file must be 16 kHz".into());
    }

    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let loading = Instant::now();
    let mut listener = Listener::new(&models, None)?;
    let transcriber = Transcriber::parakeet(&models, Parakeet::V2English)?;
    println!("models loaded in {:?}", loading.elapsed());

    let apps = AppCatalog::new(["Slack", "Google Chrome", "Notes"].map(String::from));
    let mut hands_free = HandsFree::new(&wake_word, Language::ALL.to_vec(), Vec::new()).ok_or("empty wake word")?;
    hands_free.toggle();
    let hints = [wake_word.clone()];

    let mut handle = |heard: Vec<Heard>| {
        for h in heard {
            if let Heard::Sentence { start, samples } = h {
                let reading = Instant::now();
                let text = transcriber.read(&samples, &hints);
                let took = reading.elapsed();
                let end = start + samples.len() as u64;
                let reply = hands_free.heard(&text, start / 16, end / 16, &apps);
                let seconds = |at: u64| at as f32 / SAMPLE_RATE as f32;
                println!(
                    "{:6.2}s  {text:?} → {reply:?}, now {:?}  (read {:.1}s in {took:.0?})",
                    seconds(start),
                    hands_free.state(),
                    seconds(end - start)
                );
            }
        }
    };
    // 100 ms at a time, as a microphone would
    for chunk in wave.samples().chunks(1_600) {
        handle(listener.push(chunk));
    }
    handle(listener.finish());
    Ok(())
}
