// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How well voices are told apart, for picking how alike one person's sentences must be. Clips are named
//! VOICE-N.wav; groups of 2, 3 and 4 voices take turns, as in a call, and each guess is scored.
//!
//!     cargo run --release -p voice-speech --example speakers_eval -- FOLDER/

use std::{collections::BTreeMap, error::Error, fs};
use voice_core::voices::Voices;
use voice_speech::{Models, Voiceprints, read_wav};

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).ok_or("usage: speakers_eval FOLDER/")?;
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let prints = Voiceprints::new(&models)?;
    let mut by_voice: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
    let mut paths: Vec<_> = fs::read_dir(&folder)?.flatten().map(|e| e.path()).collect();
    paths.sort();
    let started = std::time::Instant::now();
    for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "wav")) {
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let voice = name.split('-').next().unwrap_or_default().to_string();
        let Some(samples) = read_wav(path.to_str().unwrap_or_default()) else { continue };
        if let Some(print) = prints.of(&samples) {
            by_voice.entry(voice).or_default().push(print);
        }
    }
    let clips: usize = by_voice.values().map(Vec::len).sum();
    println!("{} voices, {clips} clips, prints in {:.1?}", by_voice.len(), started.elapsed());
    let voices: Vec<&Vec<Vec<f32>>> = by_voice.values().collect();

    println!("same person\tgroups with the right count\tsentences put right");
    for same in [0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7] {
        let (mut right_count, mut groups, mut right, mut total) = (0, 0, 0, 0);
        for size in 2..=4 {
            for first in 0..voices.len() {
                let group: Vec<usize> = (0..size).map(|k| (first + k * 5) % voices.len()).collect();
                let mut found = Voices::default();
                // who said what, as guessed: true voice -> guessed voice -> sentences
                let mut guessed: BTreeMap<(usize, usize), usize> = BTreeMap::new();
                let turns = group.iter().map(|&v| voices[v].len()).min().unwrap_or(0);
                #[allow(clippy::needless_range_loop)] // one turn reads every voice in the group
                for turn in 0..turns {
                    for &v in &group {
                        let guess = found.add(&voices[v][turn], same);
                        *guessed.entry((v, guess)).or_default() += 1;
                        total += 1;
                    }
                }
                // each true voice scored on the guess it got most; each guess counted for one voice only
                let mut taken = Vec::new();
                for &v in &group {
                    let best =
                        guessed.iter().filter(|((t, g), _)| *t == v && !taken.contains(g)).max_by_key(|(_, n)| **n);
                    if let Some(((_, g), n)) = best {
                        taken.push(*g);
                        right += n;
                    }
                }
                groups += 1;
                right_count += usize::from(found.count() == size);
            }
        }
        println!("{same}\t{right_count}/{groups}\t{right}/{total} ({:.0}%)", 100. * right as f32 / total as f32);
    }
    Ok(())
}
