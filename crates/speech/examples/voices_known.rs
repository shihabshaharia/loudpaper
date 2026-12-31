// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How alike one person's voice is from one part of a meeting to another, and from one meeting to the next, against
//! other people's: for picking when a voice is someone remembered (voice_core::known_voices). Each meeting's notes say
//! who said which of the other side's lines; only numbers are printed, each voice as a letter and its meeting's number.
//!
//!     cargo run --release -p voice-speech --example voices_known -- "NOTES.md" "AUDIO FOLDER" [more pairs]

use std::{collections::BTreeMap, error::Error, fs};
use voice_core::known_voices::{KnownVoices, average, steady};
use voice_speech::{Models, Voiceprints, read_wav};

/// Who started talking when, from the notes' `**Name** · m:ss` headings.
fn turns(notes: &str) -> Vec<(u64, String)> {
    notes
        .lines()
        .filter_map(|line| {
            let (who, at) = line.strip_prefix("**")?.split_once("** · ")?;
            let mut parts = at.trim().split(':').rev().map(|n| n.parse::<u64>().ok());
            let (s, m, h) = (parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0));
            Some(((h * 3600 + m * 60 + s) * 1000, who.to_string()))
        })
        .collect()
}

/// Lines' prints with how long each is.
type Prints = Vec<(Vec<f32>, u64)>;
/// A voice in a meeting: its two halves' averages, and how long it talked.
type Voice = ((usize, String), [Option<Vec<f32>>; 2], u64);

fn cos(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let models = Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
    let prints = Voiceprints::new(&models)?;
    // (meeting, voice) -> each half's prints with their lengths
    let mut halves: BTreeMap<(usize, String), [Prints; 2]> = BTreeMap::new();
    for (m, pair) in args.chunks(2).enumerate() {
        let [notes, folder] = pair else { return Err("pairs of NOTES.md and AUDIO FOLDER".into()) };
        let said = turns(&fs::read_to_string(notes)?);
        let lines = fs::read_to_string(format!("{folder}/lines.tsv"))?;
        let offset: u64 = lines
            .lines()
            .find_map(|l| l.strip_prefix("# them.wav starts at ")?.strip_suffix(" ms")?.parse().ok())
            .unwrap_or(0);
        let audio = read_wav(&format!("{folder}/them.wav")).ok_or("no them.wav")?;
        let end = lines.lines().filter(|l| l.starts_with("them\t")).count();
        for (n, line) in lines.lines().filter(|l| l.starts_with("them\t")).enumerate() {
            let mut f = line.split('\t').skip(1);
            let (Some(Ok(start)), Some(Ok(stop))) = (f.next().map(str::parse::<u64>), f.next().map(str::parse::<u64>))
            else {
                continue;
            };
            let Some((_, who)) = said.iter().rev().find(|(at, _)| *at <= start + 999) else { continue };
            if who == "You" {
                continue;
            }
            let (a, b) =
                (((start.saturating_sub(offset)) * 16) as usize, ((stop.saturating_sub(offset)) * 16) as usize);
            let Some(samples) = audio.get(a..b.min(audio.len())) else { continue };
            let Some(print) = prints.of(samples) else { continue };
            halves.entry((m, who.clone())).or_default()[usize::from(n * 2 >= end)].push((print, stop - start));
        }
    }
    // as the app does: the first meeting's named voices learned, if steady, and the later ones' voices recognised
    let mut known = KnownVoices::default();
    let whole = |[a, b]: &[Prints; 2]| -> Option<Vec<f32>> {
        steady(&a.iter().chain(b).map(|(p, ms)| (&p[..], *ms)).collect::<Vec<_>>())
    };
    let letters: Vec<char> = (0..halves.len()).map(|i| (b'A' + i as u8) as char).collect();
    for (i, ((m, who), parts)) in halves.iter().enumerate() {
        if *m == 0 && !who.starts_with("Speaker ") {
            match whole(parts) {
                Some(print) => known.learn(&letters[i].to_string(), &print),
                None => println!("{}{m} not steady, not learned", letters[i]),
            }
        }
    }
    for (i, ((m, _), parts)) in halves.iter().enumerate().filter(|(_, ((m, _), _))| *m > 0) {
        let said = match whole(parts) {
            None => "not steady, so not named".to_string(),
            Some(print) => known.recognise(&print).map_or("nobody".into(), |who| format!("is {who}0")),
        };
        println!("{}{m}: {said}", letters[i]);
    }
    let voices: Vec<Voice> = halves
        .into_iter()
        .map(|(key, [a, b])| {
            let ms: u64 = a.iter().chain(&b).map(|(_, ms)| ms).sum();
            let mean = |h: &[(Vec<f32>, u64)]| average(&h.iter().map(|(p, ms)| (&p[..], *ms)).collect::<Vec<_>>());
            (key, [mean(&a), mean(&b)], ms)
        })
        .collect();
    let letter = |i: usize| (b'A' + i as u8) as char;
    for (i, ((m, _), [a, b], ms)) in voices.iter().enumerate() {
        let same = a.as_ref().zip(b.as_ref()).map(|(a, b)| format!("{:.2}", cos(a, b)));
        println!("{}{m}: {:>4} s, its two halves {}", letter(i), ms / 1000, same.unwrap_or("-".into()));
    }
    println!("first half of each against second half of each:");
    for (i, (_, [a, _], _)) in voices.iter().enumerate() {
        let row: Vec<String> = voices
            .iter()
            .map(|(_, [_, b], _)| {
                a.as_ref().zip(b.as_ref()).map_or("  -  ".into(), |(a, b)| format!("{:5.2}", cos(a, b)))
            })
            .collect();
        println!("{}{} {}", letter(i), voices[i].0.0, row.join(" "));
    }
    Ok(())
}
