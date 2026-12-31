// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Tries smaller English models against Parakeet v2 on the same recordings: words wrong, load time, reading time and
//! memory, for a possible lighter English model on weaker computers.
//!
//!     cargo run --release -p voice-speech --example english_small -- FOLDER [scripts/voice-test.txt]
//!
//! Recordings are named by line number: `6.wav` or `6-anything.wav` is line 6 of the list (16 kHz mono WAV). Each
//! model runs in its own process under `/usr/bin/time -l`, for its memory peak. Models not downloaded are skipped. All
//! read the same way, with no hints and no silence filter, so only the model differs; the `+hints` rows read as the app
//! does, with its silence filter and built-in hints, which only Parakeet can take.

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};
use std::{error::Error, path::Path, process::Command, time::Instant};
use voice_core::words::built_in_hints;
use voice_speech::{Models, Parakeet, Transcriber, read_wav};

const MODELS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../models");
const LIST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/voice-test.txt");

#[derive(Clone, Copy)]
enum Kind {
    /// NeMo transducer: encoder, decoder, joiner.
    Transducer,
    /// Moonshine v2: encoder and merged decoder.
    Moonshine,
    /// Read as the app reads, with its hints.
    AsInApp(Parakeet),
}

struct Model {
    name: &'static str,
    folder: &'static str,
    license: &'static str,
    kind: Kind,
}

const MODELS: &[Model] = &[
    Model {
        name: "parakeet-v2",
        folder: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
        license: "CC-BY-4.0",
        kind: Kind::Transducer,
    },
    Model {
        name: "parakeet-110m",
        folder: "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8",
        license: "CC-BY-4.0",
        kind: Kind::Transducer,
    },
    Model {
        name: "parakeet-v2+hints",
        folder: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
        license: "CC-BY-4.0",
        kind: Kind::AsInApp(Parakeet::V2English),
    },
    Model {
        name: "parakeet-110m+hints",
        folder: "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8",
        license: "CC-BY-4.0",
        kind: Kind::AsInApp(Parakeet::Small),
    },
    Model {
        name: "moonshine-base",
        folder: "sherpa-onnx-moonshine-base-en-quantized-2026-02-27",
        license: "MIT",
        kind: Kind::Moonshine,
    },
    Model {
        name: "moonshine-tiny",
        folder: "sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27",
        license: "MIT",
        kind: Kind::Moonshine,
    },
];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // run by itself for one model: `--one NAME FOLDER LIST`
    if args.first().map(String::as_str) == Some("--one") {
        return one(&args[1], &args[2], &args[3]);
    }
    let folder = args.first().ok_or("usage: english_small FOLDER_OF_WAVS [LIST.txt]")?;
    let list = args.get(1).map_or(LIST, String::as_str);
    let me = std::env::current_exe()?;
    println!("| model | license | on disk | load | read per clip | words wrong | memory peak |");
    println!("| --- | --- | --- | --- | --- | --- | --- |");
    for model in MODELS {
        let dir = Path::new(MODELS_DIR).join(model.folder);
        if !dir.exists() {
            eprintln!("{}: not downloaded", model.name);
            continue;
        }
        let out =
            Command::new("/usr/bin/time").arg("-l").arg(&me).args(["--one", model.name, folder, list]).output()?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let peak = stderr
            .lines()
            .find(|l| l.contains("peak memory footprint"))
            .and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok())
            .map_or("?".into(), |b| format!("{:.0} MB", b / 1e6));
        let summary = stdout.lines().find(|l| l.starts_with("SUMMARY")).unwrap_or("SUMMARY ? ? ?");
        let parts: Vec<&str> = summary.split_whitespace().collect();
        println!(
            "| {} | {} | {:.0} MB | {} | {} | {} | {} |",
            model.name,
            model.license,
            size(&dir) as f64 / 1e6,
            parts.get(1).unwrap_or(&"?"),
            parts.get(2).unwrap_or(&"?"),
            parts.get(3).unwrap_or(&"?"),
            peak
        );
        for line in stdout.lines().filter(|l| l.starts_with("MISS")) {
            eprintln!("{} {}", model.name, &line[5..]);
        }
    }
    Ok(())
}

fn size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// Reads a recording to text.
type Reads = dyn Fn(&[f32]) -> String;

fn one(name: &str, folder: &str, list: &str) -> Result<(), Box<dyn Error>> {
    let model = MODELS.iter().find(|m| m.name == name).ok_or("no such model")?;
    let dir = Path::new(MODELS_DIR).join(model.folder);
    let file = |f: &str| Some(dir.join(f).to_string_lossy().into_owned());
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.tokens = file("tokens.txt");
    config.model_config.num_threads = 4;
    match model.kind {
        Kind::Transducer => {
            config.model_config.transducer.encoder = file("encoder.int8.onnx");
            config.model_config.transducer.decoder = file("decoder.int8.onnx");
            config.model_config.transducer.joiner = file("joiner.int8.onnx");
            config.model_config.model_type = Some("nemo_transducer".into());
        }
        Kind::Moonshine => {
            config.model_config.moonshine.encoder = file("encoder_model.ort");
            config.model_config.moonshine.merged_decoder = file("decoder_model_merged.ort");
        }
        Kind::AsInApp(_) => {}
    }
    let started = Instant::now();
    let read: Box<Reads> = match model.kind {
        Kind::AsInApp(which) => {
            let transcriber = Transcriber::parakeet(&Models::new(MODELS_DIR), which)?;
            Box::new(move |samples| transcriber.read(samples, built_in_hints()))
        }
        _ => {
            let recognizer = OfflineRecognizer::create(&config).ok_or("model rejected")?;
            Box::new(move |samples| {
                let stream = recognizer.create_stream();
                stream.accept_waveform(16_000, samples);
                recognizer.decode(&stream);
                stream.get_result().map(|r| r.text).unwrap_or_default()
            })
        }
    };
    let load = started.elapsed().as_secs_f64();

    let sentences: Vec<String> = std::fs::read_to_string(list)?.lines().map(String::from).collect();
    let mut clips: Vec<_> = std::fs::read_dir(folder)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "wav"))
        .collect();
    clips.sort();
    let (mut wrong, mut total, mut reading, mut count) = (0, 0, 0.0, 0);
    for clip in clips {
        let stem = clip.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Some(line) = stem.split('-').next().and_then(|n| n.parse::<usize>().ok()) else { continue };
        let Some(said) = sentences.get(line - 1) else { continue };
        let samples = read_wav(&clip.to_string_lossy()).ok_or("not a 16 kHz WAV")?;
        let started = Instant::now();
        let heard = read(&samples);
        reading += started.elapsed().as_secs_f64();
        count += 1;
        let (said_words, heard_words) = (words(said), words(&heard));
        let mistakes = mistakes(&said_words, &heard_words);
        wrong += mistakes;
        total += said_words.len();
        if mistakes > 0 {
            println!("MISS {stem}: {} → {}", said.trim(), heard.trim());
        }
    }
    println!(
        "SUMMARY {:.2}s {:.2}s {}/{}={:.1}%",
        load,
        reading / count.max(1) as f64,
        wrong,
        total,
        100.0 * wrong as f64 / total.max(1) as f64
    );
    Ok(())
}

/// Lowercase words without punctuation; numbers written as digits count as words of their own.
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars().filter(|c| c.is_alphanumeric() || *c == '\'').flat_map(char::to_lowercase).collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Words missing, added or wrong.
fn mistakes(said: &[String], read: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=read.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, r) in read.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (corner + usize::from(s != r)).min(row[j] + 1).min(above + 1);
            corner = above;
        }
    }
    row[read.len()]
}
