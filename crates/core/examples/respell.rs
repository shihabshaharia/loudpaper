// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! For measuring how names come out: each line `id<tab>text` of standard input with the words of a list spelled as a
//! dictation's are.
//!
//! ```text
//! cargo run --release -p voice-core --example respell -- words.txt < read.tsv > spelled.tsv
//! ```

use std::io::{BufRead, stdin};
use voice_core::words::{parse_words, spell_words};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let words = parse_words(&std::fs::read_to_string(std::env::args().nth(1).ok_or("a list of words")?)?);
    for line in stdin().lock().lines() {
        let line = line?;
        let (id, text) = line.split_once('\t').ok_or("id<tab>text")?;
        println!("{id}\t{}", spell_words(text, &words));
    }
    Ok(())
}
