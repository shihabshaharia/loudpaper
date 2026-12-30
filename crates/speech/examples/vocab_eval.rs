// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Says which words of a vocabulary the speech model gets wrong, even after the app's spelling fixes, and whether a
//! hint fixes them. `scripts/vocabulary/build.py REPORT` turns those into hints.
//!
//!     cargo run --release -p voice-speech --example vocab_eval -- CLIPS_FOLDER VOCAB.txt... > report.tsv
//!
//! The clips are made by `scripts/vocab-clips.sh`: `<line>-<voice>.wav`, line counted from 0 across the vocabulary
//! files in the order given, each saying "I was talking about <word> yesterday."

use std::{error::Error, fs, time::Instant};
use voice_core::words::{hints, parse_words, spell_words};
use voice_speech::{Models, Parakeet, Transcriber, read_wav};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let clips = args.next().ok_or("usage: vocab_eval CLIPS VOCAB.txt...")?;
    let mut entries = Vec::new();
    for file in args {
        for line in fs::read_to_string(file)?.lines() {
            let mut parts = line.split('|').map(str::trim);
            let (Some(spelling), Some(category)) = (parts.next(), parts.next()) else { continue };
            let heard = parts.next().unwrap_or("");
            entries.push((spelling.to_string(), category.to_string(), heard.to_string()));
        }
    }
    let transcriber = Transcriber::parakeet(&Models::new("models"), Parakeet::V2English)?;
    let started = Instant::now();
    let words = |t: &str| {
        let bare = t.split_whitespace().map(|w| w.trim_matches(|c: char| ",.?!".contains(c)));
        bare.collect::<Vec<_>>().join(" ")
    };
    let got = |text: &str, spelling: &str| format!(" {} ", words(text)).contains(&format!(" {} ", words(spelling)));
    println!("spelling\tcategory\tvoice\traw\tspelled\twith own hint\theard");
    for (n, (spelling, category, heard)) in entries.iter().enumerate() {
        let own = parse_words(&if heard.is_empty() { spelling.clone() } else { format!("{spelling}: {heard}") });
        for voice in ["Samantha", "Rishi"] {
            let Some(samples) = read_wav(&format!("{clips}/{n}-{voice}.wav")) else { continue };
            let raw = transcriber.read(&samples, &[]);
            // the app's own spelling: built-in vocabulary, nothing else
            let spelled = got(&spell_words(&raw, &[]), spelling);
            // only words it gets wrong are tried with a hint
            let hinted = spelled || got(&spell_words(&transcriber.read(&samples, &hints(&own)), &[]), spelling);
            let mark = |ok: bool| if ok { "1" } else { "0" };
            println!(
                "{spelling}\t{category}\t{voice}\t{}\t{}\t{}\t{raw}",
                mark(got(&raw, spelling)),
                mark(spelled),
                mark(hinted)
            );
        }
        if n % 200 == 199 {
            eprintln!("{} of {} in {:.0?}", n + 1, entries.len(), started.elapsed());
        }
    }
    Ok(())
}
