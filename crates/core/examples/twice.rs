// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which of the microphone's lines in a saved meeting are copies of the other side, by the words alone.
//!
//!     cargo run -p voice-core --example twice -- MEETING.md [--show]
//!
//! The notes keep only each turn's time, to the second, so a line's own is guessed from how many words came before it:
//! what the app leaves out, with the real times, differs a little. Nor do they show which side began first: from a call
//! with a phone in the same room, the lines listed may be the person's own, which the app keeps.

use voice_core::{
    echo::{Seg, plain_copies},
    transcript::Track,
};

const MS_A_WORD: i64 = 400;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&args[0]).expect("a meeting's notes");
    let said = text.split("## Heard twice").next().unwrap_or(&text);
    let (mut lines, mut at, mut track) = (Vec::new(), 0, Track::Me);
    for line in said.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some((who, time)) = line.strip_prefix("**").and_then(|rest| rest.split_once("** · ")) {
            at = time.split(':').fold(0, |all, n| all * 60 + n.parse::<i64>().unwrap_or(0)) * 1_000;
            track = if who == "You" { Track::Me } else { Track::Them };
            continue;
        }
        let long = (line.split_whitespace().count() as i64 * MS_A_WORD).max(600);
        lines.push((track, Seg { start_ms: at, end_ms: at + long, text: line.to_string() }));
        at += long;
    }
    let copies = plain_copies(&lines);
    let yours = lines.iter().filter(|(track, _)| *track == Track::Me).count();
    println!("{} of your {yours} lines are theirs, heard twice", copies.len());
    if args.iter().any(|a| a == "--show") {
        for i in copies {
            println!("{}\t{}", voice_core::transcript::clock(lines[i].1.start_ms.max(0) as u64), lines[i].1.text);
        }
    }
}
