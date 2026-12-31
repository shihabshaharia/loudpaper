// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How a kept meeting's other side is told apart into voices, as the app does once a meeting ends: from its
//! `lines.tsv` and `them.wav`. Only numbers are printed. For each voice: its lines, its time, how alike its lines are
//! to their average (one person's sit at 0.6 to 0.75, a mix lower) and its two halves to each other.
//!
//!     cargo run --release -p voice-speech --example regroup_eval -- "AUDIO FOLDER" [--whole] [ONE-PERSON FOLDER]
//!
//! `--whole`: one print a line, as before long lines were taken in pieces. With the folder of a meeting whose other
//! side was one person, each voice's likeness to that person: exactly one should be high.

use std::{error::Error, fs};
use voice_speech::{
    Models, Voiceprints, read_wav,
    regroup::{pieces, regroup_lines},
};

fn cos(a: &[f32], b: &[f32]) -> f32 {
    let (ab, aa, bb) = a.iter().zip(b).fold((0., 0., 0.), |(s, x, y), (p, q)| (s + p * q, x + p * p, y + q * q));
    ab / (aa * bb).sqrt().max(1e-9)
}

fn sum<'a>(prints: impl Iterator<Item = &'a Vec<f32>>) -> Vec<f32> {
    let mut total: Vec<f32> = Vec::new();
    for print in prints {
        total.resize(print.len(), 0.);
        total.iter_mut().zip(print).for_each(|(s, x)| *s += x);
    }
    total
}

/// The other side's lines: the whole line's print, and its prints piece by piece with how long each is.
type Line = (Vec<f32>, Vec<(Vec<f32>, u64)>);

fn their_lines(folder: &str, prints: &Voiceprints, whole_only: bool) -> Result<Vec<Line>, Box<dyn Error>> {
    let lines = fs::read_to_string(format!("{folder}/lines.tsv"))?;
    let offset: u64 = lines
        .lines()
        .find_map(|l| l.strip_prefix("# them.wav starts at ")?.strip_suffix(" ms")?.parse().ok())
        .unwrap_or(0);
    let audio = read_wav(&format!("{folder}/them.wav")).ok_or("no them.wav")?;
    let mut got = Vec::new();
    for line in lines.lines().filter(|l| l.starts_with("them\t")) {
        let f: Vec<u64> = line.split('\t').skip(1).take(2).filter_map(|n| n.parse().ok()).collect();
        let [start, stop] = f[..] else { continue };
        let (a, b) = ((start.saturating_sub(offset) * 16) as usize, (stop.saturating_sub(offset) * 16) as usize);
        let Some(samples) = audio.get(a..b.min(audio.len())) else { continue };
        let Some(whole) = prints.of(samples) else { continue };
        let cut = if whole_only { std::iter::once(0..samples.len()).collect() } else { pieces(samples.len(), 16) };
        let in_pieces: Vec<(Vec<f32>, u64)> = if cut.len() > 1 {
            cut.into_iter()
                .filter_map(|p| Some(((p.len() / 16) as u64, prints.of(&samples[p])?)))
                .map(|(ms, p)| (p, ms))
                .collect()
        } else {
            vec![(whole.clone(), stop - start)]
        };
        got.push((whole, in_pieces));
    }
    Ok(got)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let whole_only = args.iter().any(|a| a == "--whole");
    let folders: Vec<&String> = args.iter().filter(|a| *a != "--whole").collect();
    let folder = folders.first().ok_or("an audio folder")?;
    let prints = Voiceprints::new(&Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models")))?;
    let got = their_lines(folder, &prints, whole_only)?;
    let one_person = match folders.get(1) {
        Some(other) => Some(sum(their_lines(other, &prints, true)?.iter().map(|(whole, _)| whole))),
        None => None,
    };
    let input: Vec<Vec<(&[f32], u64)>> =
        got.iter().map(|(_, in_pieces)| in_pieces.iter().map(|(p, ms)| (&p[..], *ms)).collect()).collect();
    let (voices, count) = regroup_lines(&input);
    println!("{} lines, {count} voices", got.len());
    for v in 0..count {
        let own: Vec<&Line> = got.iter().zip(&voices).filter(|(_, x)| **x == v).map(|(l, _)| l).collect();
        let ms: u64 = own.iter().flat_map(|(_, p)| p).map(|(_, ms)| ms).sum();
        let centre = sum(own.iter().map(|(whole, _)| whole));
        let tight = own.iter().map(|(whole, _)| cos(whole, &centre)).sum::<f32>() / own.len() as f32;
        let half = own.len() / 2;
        let halves = cos(&sum(own[..half].iter().map(|(w, _)| w)), &sum(own[half..].iter().map(|(w, _)| w)));
        let like =
            one_person.as_ref().map_or(String::new(), |p| format!(", like the one person {:.2}", cos(&centre, p)));
        println!(
            "voice {v}: {} lines, {:.0} s, lines to average {tight:.2}, halves {halves:.2}{like}",
            own.len(),
            ms as f64 / 1000.
        );
    }
    Ok(())
}
