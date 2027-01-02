// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Each line of stdin with English words the Hindi and Bangla models spelled in their own letters back in English, and
//! the rest of its Hindi and Bangla in English letters.
//!
//!     cargo run -p voice-core --example roman [-- --english | --roman] < lines.txt
//!
//! `--english` only brings English words back, `--roman` only changes letters.

use std::io::BufRead;
use voice_core::{roman::romanize, spelled_english::in_english};

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let line = if only == "--roman" { line } else { in_english(&line) };
        let line = if only == "--english" { line } else { romanize(&line, true, true) };
        println!("{line}");
    }
}
