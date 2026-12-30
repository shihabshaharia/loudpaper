// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How often Whisper names the language of each recording, as the app's spotter does.
//!
//!     cargo run --release -p voice-speech --example detect -- recordings [tiny|base|small...]
//!
//! Recordings are 16 kHz mono WAV files in one folder per language, named by Whisper's code: recordings/en,
//! recordings/bn, recordings/hi. For each choice of languages, it counts how often the likeliest of them is the right
//! one, for all recordings and for those of 2 s and more. `--each` prints every recording's top guesses.
//! `scripts/detect-voxlingua.py` does the same for VoxLingua107.

use std::{collections::BTreeMap, error::Error, fs, path::PathBuf, time::Instant};
use voice_speech::{Models, Spotter, read_wav};

const MODELS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../models");
const RATE: usize = 16_000;
/// Other folders (mixed, other) aren't one language.
const LANGUAGES: [&str; 3] = ["en", "bn", "hi"];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let each = args.iter().any(|a| a == "--each");
    let args: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let root = PathBuf::from(args.first().map_or("recordings", |a| a.as_str()));
    let sizes: Vec<&str> =
        if args.len() > 1 { args[1..].iter().map(|a| a.as_str()).collect() } else { vec!["tiny", "base", "small"] };

    let mut takes = Vec::new(); // (said, name, samples)
    let mut folders: Vec<PathBuf> = fs::read_dir(&root)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() && LANGUAGES.iter().any(|l| p.ends_with(l)))
        .collect();
    folders.sort();
    for folder in &folders {
        let said = folder.file_name().unwrap_or_default().to_string_lossy().to_string();
        let mut files: Vec<PathBuf> = fs::read_dir(folder)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "wav"))
            .collect();
        files.sort();
        for file in files {
            let Some(samples) = read_wav(&file.to_string_lossy()) else { continue };
            if samples.len() >= RATE / 2 {
                takes.push((said.clone(), file.file_name().unwrap_or_default().to_string_lossy().to_string(), samples));
            }
        }
    }
    let spoken: Vec<String> = {
        let mut s: Vec<String> = takes.iter().map(|t| t.0.clone()).collect();
        s.sort();
        s.dedup();
        s
    };

    for size in sizes {
        let at = Instant::now();
        let Ok(spotter) = Spotter::whisper(&Models::new(MODELS), size) else {
            eprintln!("skipped {size}: not downloaded");
            continue;
        };
        let load = at.elapsed().as_secs_f64();
        let mut slowest = 0f64;
        let mut heard = Vec::new(); // (said, seconds, chances)
        for (said, name, samples) in &takes {
            let at = Instant::now();
            let chances: BTreeMap<String, f32> = spotter.chances(samples).into_iter().collect();
            slowest = slowest.max(at.elapsed().as_secs_f64());
            if each {
                let mut top: Vec<_> = chances.iter().collect();
                top.sort_by(|a, b| b.1.total_cmp(a.1));
                let top: Vec<String> = top.iter().take(3).map(|(c, p)| format!("{c} {p:.2}")).collect();
                println!("{size} {said}/{name:<22} {:5.1} s  {}", samples.len() as f64 / RATE as f64, top.join(", "));
            }
            heard.push((said.clone(), samples.len() as f64 / RATE as f64, chances));
        }
        println!("Whisper {size}, {} recordings; loaded in {load:.1} s, slowest {slowest:.2} s", heard.len());
        for n in (2..=spoken.len()).rev() {
            for chosen in combinations(&spoken, n) {
                for (label, least) in [("all", 0.0), ("2 s and more", 2.0)] {
                    let mut right = 0;
                    let mut all = 0;
                    let mut wrong: BTreeMap<String, usize> = BTreeMap::new();
                    for (said, secs, chances) in
                        heard.iter().filter(|(s, secs, _)| chosen.contains(s) && *secs >= least)
                    {
                        let _ = secs;
                        all += 1;
                        let chance = |c: &String| chances.get(c).copied().unwrap_or(0.);
                        let pick = chosen.iter().max_by(|a, b| chance(a).total_cmp(&chance(b))).expect("chosen");
                        if pick == said {
                            right += 1
                        } else {
                            *wrong.entry(format!("{said}→{pick}")).or_default() += 1
                        }
                    }
                    let misses: Vec<String> = wrong.iter().map(|(k, v)| format!("{k} {v}")).collect();
                    println!(
                        "  among {:<9} {label:<13} {right:3} of {all:3}  {}",
                        chosen.iter().map(String::as_str).collect::<Vec<_>>().join("+"),
                        misses.join(", ")
                    );
                }
            }
        }
    }
    Ok(())
}

/// Every way to choose `n` of `items`, in order.
fn combinations(items: &[String], n: usize) -> Vec<Vec<String>> {
    if n == 0 {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for (i, first) in items.iter().enumerate() {
        for mut rest in combinations(&items[i + 1..], n - 1) {
            rest.insert(0, first.clone());
            out.push(rest);
        }
    }
    out
}
