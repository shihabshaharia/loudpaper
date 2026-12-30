// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Each line of stdin with English words the Hindi and Bangla models spelled in their own letters back in English, and
//! the rest of its Hindi and Bangla in English letters.
//!
//!     cargo run -p voice-core --example roman [-- --english | --roman] < lines.txt
//!
//! `--english` only brings English words back, `--roman` only changes letters. `--merge` takes lines of the Hindi
//! model's reading and the Hinglish model's, a tab between, and writes them merged (English words back, letters as
//! they were) after "ask" if the app would read that one again, "-" if not.

use std::io::BufRead;
use voice_core::{roman::romanize, spelled_english::in_english};

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if only == "--merge" || only == "--merge-en" {
            let (hindi, hinglish) = line.split_once('\t').unwrap_or((&line, ""));
            let worth = voice_core::spelled_english::worth_reading_hinglish(hindi);
            let merged = if only == "--merge" {
                voice_core::spelled_english::with_english_from(hindi, hinglish)
            } else {
                voice_core::spelled_english::with_english_from_english_model(hindi, hinglish)
            };
            println!("{}\t{}", if worth { "ask" } else { "-" }, in_english(&merged));
            continue;
        }
        let line = if only == "--roman" { line } else { in_english(&line) };
        let line = if only == "--english" { line } else { romanize(&line, true, true) };
        println!("{line}");
    }
}
