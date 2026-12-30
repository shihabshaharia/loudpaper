// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Cleans each line of stdin as a dictation in the language given (en, bn or hi), to measure the cleanup on a test
//! set's output.
//!
//!     cut -f11 bench.tsv | cargo run -q -p voice-core --example clean -- bn

use std::io::BufRead;
use voice_core::{Language, clean::clean_spoken};

fn main() {
    let language = match std::env::args().nth(1).as_deref() {
        Some("bn") => Language::Bangla,
        Some("hi") => Language::Hindi,
        _ => Language::English,
    };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        println!("{}", clean_spoken(&line, language));
    }
}
