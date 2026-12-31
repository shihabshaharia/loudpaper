// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The wake word found in text: each clip read by the speech model, with the wake word as a hint, then looked for.
//!
//!     cargo run --release -p voice-speech --example wake_text -- Benji POSITIVES/ NEGATIVES/

use std::{error::Error, fs, time::Instant};
use voice_core::{
    Language,
    handsfree::{HandsFree, starts_with_wake_word},
    router::AppCatalog,
};
use voice_speech::{Models, Parakeet, Transcriber, read_wav};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [word, positives, negatives] = args.as_slice() else {
        return Err("usage: wake_text WORD POSITIVES/ NEGATIVES/".into());
    };
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let transcriber = Transcriber::parakeet(&models, Parakeet::V2English)?;
    let hints = [word.to_string()];
    let started = Instant::now();
    let mut seconds = 0.0;
    for (folder, should) in [(positives, true), (negatives, false)] {
        let mut paths: Vec<_> = fs::read_dir(folder)?.flatten().map(|e| e.path()).collect();
        paths.sort();
        let (mut right, mut total, mut acted) = (0, 0, 0);
        let apps = AppCatalog::new(["Slack", "Notes", "Google Chrome", "Calendar"].map(String::from));
        for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "wav")) {
            let Some(samples) = read_wav(path.to_str().unwrap_or_default()) else { continue };
            seconds += samples.len() as f32 / 16_000.0;
            let text = transcriber.read(&samples, &hints);
            let found = starts_with_wake_word(&text, word).is_some();
            // what the whole hands-free flow does with it, waiting: commands that need no wake word count too
            let mut hands_free = HandsFree::new(word, Language::ALL.to_vec(), Vec::new()).ok_or("empty wake word")?;
            hands_free.toggle();
            let reply = hands_free.heard(&text, 0, 1_000, &apps);
            if !should && reply.is_some() {
                acted += 1;
                println!(
                    "  acted on {}: {text} → {reply:?}",
                    path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
                );
            }
            total += 1;
            if found == should {
                right += 1;
            } else {
                println!("{}: {text}", path.file_name().and_then(|n| n.to_str()).unwrap_or_default());
            }
        }
        println!("{}: {right}/{total} right", if should { "positives" } else { "negatives" });
        if !should {
            println!("negatives acted on by the whole flow: {acted}/{total}");
        }
    }
    println!("{seconds:.0} s of sound read in {:.0?}", started.elapsed());
    Ok(())
}
