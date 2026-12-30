// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What's to do after each meeting, by the person and by others for them, found by the model on this computer, with the words they said it in:
//!
//! ```sh
//! cargo run -p voice-notes --example yours -- crates/notes/tests/fixtures/Meetings/*/*.md
//! ```

use std::path::Path;
use voice_notes::{Server, meeting::Meeting, yours};

fn main() -> Result<(), voice_notes::Error> {
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/gemma-4-E2B_q4_0-it.gguf");
    let seed = std::env::var("NOTES_SEED").ok().and_then(|seed| seed.parse().ok());
    let mut engine = Server::start(&model, voice_notes::server::Options { seed, ..Default::default() })?;
    // messages from what was said: REPLY=1, then a promise and what's said of it, in turn
    if std::env::var_os("REPLY").is_some() {
        let given: Vec<String> = std::env::args().skip(1).collect();
        for pair in given.as_chunks::<2>().0 {
            let message = yours::reply(&mut engine, Some("Riley"), &pair[0], false, &pair[1])?;
            println!("{}", message.unwrap_or_else(|| "(as they said it)".into()));
        }
        return Ok(());
    }
    // what's said to put on the list: SPOKEN=1, then each thing said
    if std::env::var_os("SPOKEN").is_some() {
        for said in std::env::args().skip(1) {
            println!("{said}\n  {}", yours::spoken(&mut engine, &said).join("\n  "));
        }
        return Ok(());
    }
    for path in std::env::args().skip(1) {
        let meeting = Meeting::read(Path::new(&path))?;
        println!("{}: {} to look at", meeting.title, yours::maybes(&meeting).len());
        for promise in yours::promised(&mut engine, &meeting) {
            println!(
                "  {:?} {}: {}\n    {} s: \"{}\"",
                promise.kind,
                promise.who,
                promise.what,
                promise.at_ms / 1000,
                promise.said
            );
        }
    }
    Ok(())
}
