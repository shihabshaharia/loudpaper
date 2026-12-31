// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How well a wake word is heard, and how often ordinary speech sets it off, at several eagerness settings.
//!
//!     cargo run --release -p voice-speech --example wake_eval -- Benji POSITIVES/ NEGATIVES/ [MORE.wav ...]
//!
//! Every WAV in POSITIVES should wake it once; nothing in NEGATIVES, or in the extra recordings, should. Each clip is
//! fed as a microphone would, with quiet after.

use std::{error::Error, fs};
use voice_speech::{Eagerness, Heard, Listener, Models, SAMPLE_RATE, read_wav};

fn clips(folder: &str) -> (Vec<String>, Vec<Vec<f32>>) {
    let mut paths: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    paths.sort();
    let wavs = paths.iter().filter(|p| p.extension().is_some_and(|e| e == "wav"));
    wavs.filter_map(|p| Some((p.file_name()?.to_str()?.to_string(), read_wav(p.to_str()?)?))).unzip()
}

/// Wakes heard in each clip, fed one after another to one listener with quiet between, as a microphone would.
fn wakes(models: &Models, word: &str, eagerness: Eagerness, clips: &[Vec<f32>]) -> Vec<usize> {
    let mut listener = Listener::tuned(models, Some(word), eagerness).expect("a listener");
    // a real room is never quite silent: faint noise, as a microphone hears it
    let quiet: Vec<f32> = (0..SAMPLE_RATE as usize * 3 / 2)
        .map(|n| 0.002 * (((n as f32) * 12.9898).sin() * 43_758.547).fract())
        .collect();
    clips
        .iter()
        .map(|clip| {
            let fed: Vec<f32> = clip.iter().chain(&quiet).copied().collect();
            let heard = fed.chunks(1_600).flat_map(|chunk| listener.push(chunk));
            heard.filter(|h| matches!(h, Heard::WakeWord { .. })).count()
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [word, positives, negatives, more @ ..] = args.as_slice() else {
        return Err("usage: wake_eval WORD POSITIVES/ NEGATIVES/ [MORE.wav ...]".into());
    };
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let ((positive_names, positives), (negative_names, negatives)) = (clips(positives), clips(negatives));
    // WAKE_DETAIL=boost,threshold: which clips it missed and which set it off
    if let Some((boost, threshold)) = std::env::var("WAKE_DETAIL").ok().and_then(|d| {
        let (b, t) = d.split_once(',')?;
        Some((b.parse().ok()?, t.parse().ok()?))
    }) {
        let eagerness = Eagerness { boost, threshold };
        let missed = wakes(&models, word, eagerness, &positives)
            .iter()
            .zip(&positive_names)
            .filter(|(n, _)| **n == 0)
            .map(|(_, name)| name.clone())
            .collect::<Vec<_>>();
        println!("missed: {}", missed.join(" "));
        let fooled = wakes(&models, word, eagerness, &negatives)
            .iter()
            .zip(&negative_names)
            .filter(|(n, _)| **n > 0)
            .map(|(_, name)| name.clone())
            .collect::<Vec<_>>();
        println!("set off by: {}", fooled.join(" "));
        return Ok(());
    }
    let long: Vec<Vec<f32>> = more.iter().filter_map(|p| read_wav(p)).collect();
    let minutes = |c: &[Vec<f32>]| c.iter().map(Vec::len).sum::<usize>() as f32 / SAMPLE_RATE as f32 / 60.0;
    println!(
        "{} positives, {} negatives ({:.1} min), {:.1} min of other recordings",
        positives.len(),
        negatives.len(),
        minutes(&negatives),
        minutes(&long)
    );
    println!("boost\tthreshold\theard\tfalse\tfalse per hour");
    let others: Vec<Vec<f32>> = negatives.iter().chain(&long).cloned().collect();
    let hours = (minutes(&negatives) + minutes(&long)) / 60.0;
    let settings: Vec<Eagerness> = [0.5, 1.0, 1.5, 2.0, 3.0]
        .into_iter()
        .flat_map(|boost| [0.1, 0.15, 0.2, 0.25, 0.3, 0.4].map(|threshold| Eagerness { boost, threshold }))
        .collect();
    let results: Vec<(Eagerness, usize, usize)> = std::thread::scope(|scope| {
        let runs: Vec<_> = settings
            .chunks(settings.len().div_ceil(6))
            .map(|some| {
                let (models, positives, others) = (&models, &positives, &others);
                scope.spawn(move || {
                    some.iter()
                        .map(|&e| {
                            let heard = wakes(models, word, e, positives).iter().filter(|&&n| n > 0).count();
                            (e, heard, wakes(models, word, e, others).iter().sum())
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        runs.into_iter().flat_map(|run| run.join().expect("a run")).collect()
    });
    for (e, heard, false_wakes) in results {
        println!(
            "{}\t{}\t{heard}/{}\t{false_wakes}\t{:.0}",
            e.boost,
            e.threshold,
            positives.len(),
            false_wakes as f32 / hours
        );
    }
    Ok(())
}
