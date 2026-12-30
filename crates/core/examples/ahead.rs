// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Where a dictation is cut to be read while it's being said, and the pieces' texts as one: for replays of recordings
//! with other lengths than the app's.
//! `ahead cuts LEAST MOST FILE...` (seconds): per 16 kHz mono 16-bit WAV, each piece's end, how much had been
//! said when it was cut, in samples, and `p` if the speaker paused there. `ahead join`: per line of stdin, texts and `p` or `-`, with tabs between.

use std::io::BufRead;
use voice_core::{
    ahead::{Lengths, cut, join},
    session::SAMPLE_RATE,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|mode| mode == "join") {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let fields: Vec<&str> = line.split('\t').collect();
            println!("{}", join(fields.as_chunks().0.iter().map(|[text, pause]| (*text, *pause == "p"))));
        }
        return;
    }
    let seconds = |at: usize| (args[at].parse::<f32>().expect("seconds") * SAMPLE_RATE as f32) as usize;
    let lengths = Lengths { least: seconds(1), most: seconds(2) };
    for file in &args[3..] {
        let bytes = std::fs::read(file).expect("a WAV file");
        let data = bytes.windows(4).position(|at| at == b"data").expect("sound in it") + 8;
        let said: Vec<f32> =
            bytes[data..].as_chunks().0.iter().map(|s| f32::from(i16::from_le_bytes(*s)) / 32_768.).collect();
        let (mut from, mut heard) = (0, 0);
        let mut pieces = Vec::new();
        while heard < said.len() {
            heard = (heard + SAMPLE_RATE / 4).min(said.len());
            if let Some((len, paused)) = cut(&said[from..heard], lengths) {
                from += len;
                pieces.push(format!("{from}:{heard}:{}", if paused { "p" } else { "-" }));
            }
        }
        pieces.push(format!("{0}:{0}:p", said.len()));
        println!("{file}\t{}", pieces.join(" "));
    }
}
