// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Tries speech models on Bangla, Bangla mixed with English, and Hindi, and counts their mistakes.
//!
//!     scripts/fetch-language-models.sh
//!     scripts/language-clips.sh /tmp/clips          # stand-ins in the Mac's voices, or record your own
//!     cargo run -p voice-speech --example languages -- /tmp/clips [scripts/bangla-test.txt] [MODEL...]
//!     cargo run -p voice-speech --example languages -- --lid /tmp/clips [LIST] [tiny|turbo...]
//!
//! Recordings are named by line number: `6.wav` or `6-anything.wav` is line 6 of the list (16 kHz mono WAV). Each model
//! runs in its own process under `/usr/bin/time -l`, for its memory peak. Models not downloaded are skipped.
//!
//! With `--lid` it asks Whisper which language each recording is, whole, in pieces cut at pauses, and its first seconds.

use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OnlineRecognizer, OnlineRecognizerConfig, SileroVadModelConfig,
    VadModelConfig, VoiceActivityDetector,
};
use std::{
    collections::BTreeMap,
    error::Error,
    fmt::Write as _,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};
use voice_speech::read_wav;

const RATE: i32 = 16_000;
const MODELS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../models");
const LIST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/bangla-test.txt");
/// Names and words from the list, for the runs that try hints.
const HINTS: &str = "Aditya,Claude,GitHub,PR,deploy,merge";

#[derive(Clone, Copy)]
enum Kind {
    Parakeet,
    NemoCtc,
    Omnilingual(&'static str),
    /// Qwen3-ASR and models built like it. `forced`: told the language instead of guessing it.
    Qwen {
        forced: bool,
        hints: bool,
    },
    /// Streaming zipformer.
    Vosk,
    Whisper {
        prefix: &'static str,
        forced: bool,
    },
}

struct Model {
    name: &'static str,
    folder: &'static str,
    license: &'static str,
    kind: Kind,
}

const OMNI: &str = "sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-v2-int8-2026-02-05";
const OMNI_FULL: &str = "sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-v2-2026-02-05";
const QWEN: &str = "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25";
const RUMBLE: &str = "sherpa-onnx-rumble-2-flash-int8-2026-12-04";
const TURBO: &str = "sherpa-onnx-whisper-turbo";

const MODELS: &[Model] = &[
    Model {
        name: "parakeet-v2",
        folder: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
        license: "CC-BY-4.0",
        kind: Kind::Parakeet,
    },
    Model {
        name: "indic",
        folder: "indic-conformer-meetsync",
        license: "MIT (AI4Bharat), third-party conversion",
        kind: Kind::NemoCtc,
    },
    Model {
        name: "indic-hi",
        folder: "indic-conformer-hi-openvoiceos",
        license: "MIT (AI4Bharat), OpenVoiceOS export",
        kind: Kind::NemoCtc,
    },
    Model {
        name: "indic-bn",
        folder: "indic-conformer-bn-openvoiceos",
        license: "MIT (AI4Bharat), OpenVoiceOS export",
        kind: Kind::NemoCtc,
    },
    Model { name: "omni", folder: OMNI, license: "Apache-2.0", kind: Kind::Omnilingual("model.int8.onnx") },
    Model { name: "omni-full", folder: OMNI_FULL, license: "Apache-2.0", kind: Kind::Omnilingual("model.onnx") },
    Model { name: "qwen", folder: QWEN, license: "Apache-2.0", kind: Kind::Qwen { forced: false, hints: false } },
    Model { name: "qwen+lang", folder: QWEN, license: "Apache-2.0", kind: Kind::Qwen { forced: true, hints: false } },
    Model { name: "rumble", folder: RUMBLE, license: "Apache-2.0", kind: Kind::Qwen { forced: false, hints: false } },
    Model {
        name: "rumble+lang",
        folder: RUMBLE,
        license: "Apache-2.0",
        kind: Kind::Qwen { forced: true, hints: false },
    },
    Model {
        name: "rumble+hints",
        folder: RUMBLE,
        license: "Apache-2.0",
        kind: Kind::Qwen { forced: true, hints: true },
    },
    Model {
        name: "vosk-bn",
        folder: "sherpa-onnx-streaming-zipformer-bn-vosk-2026-02-09",
        license: "Apache-2.0",
        kind: Kind::Vosk,
    },
    Model { name: "turbo", folder: TURBO, license: "MIT", kind: Kind::Whisper { prefix: "turbo", forced: false } },
    Model { name: "turbo+lang", folder: TURBO, license: "MIT", kind: Kind::Whisper { prefix: "turbo", forced: true } },
    Model {
        name: "turbo-bn",
        folder: "whisper-turbo-bn-mozilla",
        license: "Apache-2.0 (Mozilla AI fine-tune of MIT Whisper)",
        kind: Kind::Whisper { prefix: "turbo", forced: true },
    },
];

/// Whisper models for telling languages apart.
const LID_MODELS: [(&str, &str, &str); 2] = [("tiny", "sherpa-onnx-whisper-tiny", "tiny"), ("turbo", TURBO, "turbo")];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--one") => one(&args[1..]),
        Some("--lid") => lid(&args[1..]),
        Some(_) => bake_off(&args),
        None => {
            Err("usage: languages FOLDER_OF_WAVS [LIST.txt] [MODEL...]  or  languages --lid FOLDER [LIST.txt]".into())
        }
    }
}

/// The folder, the list and anything after them.
fn folder_list_rest(args: &[String]) -> (PathBuf, PathBuf, Vec<String>) {
    let folder = PathBuf::from(&args[0]);
    let (list, rest) = match args.get(1) {
        Some(list) if list.ends_with(".txt") => (PathBuf::from(list), &args[2..]),
        _ => (PathBuf::from(LIST), &args[1..]),
    };
    (folder, list, rest.to_vec())
}

/// Recordings in `folder`, with the line each is a reading of.
fn recordings(folder: &Path, list: &[String]) -> Result<Vec<(PathBuf, usize)>, Box<dyn Error>> {
    let mut found = Vec::new();
    for file in std::fs::read_dir(folder)? {
        let path = file?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
        match digits.parse::<usize>() {
            Ok(line) if name.ends_with(".wav") && (1..=list.len()).contains(&line) => {
                // anything else would be read as silence
                if read_wav(&path.to_string_lossy()).is_none() {
                    return Err(format!(
                        "{name} isn't a 16 kHz WAV. Convert it with: afconvert -f WAVE -d LEI16@16000 -c 1 IN.wav OUT.wav"
                    )
                    .into());
                }
                found.push((path, line));
            }
            _ if name.ends_with(".wav") => eprintln!("skipped {name}: not named after a line of the list"),
            _ => {}
        }
    }
    found.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
    Ok(found)
}

fn lines(list: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    Ok(std::fs::read_to_string(list)?.lines().map(String::from).collect())
}

// ---- one model, in its own process ----

/// Files a model loads, and their size on disk.
#[derive(Default)]
struct Files {
    bytes: u64,
}

impl Files {
    fn take(&mut self, dir: &Path, name: &str) -> Result<String, Box<dyn Error>> {
        let path = dir.join(name);
        self.bytes += size(&path);
        // sherpa-onnx ends the whole process on some missing files
        if !path.exists() {
            return Err(format!("missing {}", path.display()).into());
        }
        Ok(path.to_string_lossy().into_owned())
    }
}

fn size(path: &Path) -> u64 {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path).into_iter().flatten().flatten().map(|f| size(&f.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

enum Reader {
    Offline(OfflineRecognizer),
    Online(OnlineRecognizer),
}

fn load(model: &Model, files: &mut Files) -> Result<Reader, Box<dyn Error>> {
    let dir = Path::new(MODELS_DIR).join(model.folder);
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.num_threads = 4;
    let m = &mut config.model_config;
    match model.kind {
        Kind::Parakeet => {
            m.transducer.encoder = Some(files.take(&dir, "encoder.int8.onnx")?);
            m.transducer.decoder = Some(files.take(&dir, "decoder.int8.onnx")?);
            m.transducer.joiner = Some(files.take(&dir, "joiner.int8.onnx")?);
            m.tokens = Some(files.take(&dir, "tokens.txt")?);
            m.model_type = Some("nemo_transducer".into());
        }
        Kind::NemoCtc => {
            m.nemo_ctc.model = Some(files.take(&dir, "model.int8.onnx")?);
            m.tokens = Some(files.take(&dir, "tokens.txt")?);
        }
        Kind::Omnilingual(file) => {
            m.omnilingual.model = Some(files.take(&dir, file)?);
            m.tokens = Some(files.take(&dir, "tokens.txt")?);
        }
        Kind::Qwen { .. } => {
            m.qwen3_asr.conv_frontend = Some(files.take(&dir, "conv_frontend.onnx")?);
            m.qwen3_asr.encoder = Some(files.take(&dir, "encoder.int8.onnx")?);
            m.qwen3_asr.decoder = Some(files.take(&dir, "decoder.int8.onnx")?);
            m.qwen3_asr.tokenizer = Some(files.take(&dir, "tokenizer")?);
            // the defaults (128 and 512) cut Bangla off after a few seconds: its letters take many tokens each
            m.qwen3_asr.max_new_tokens = 1024;
            m.qwen3_asr.max_total_len = 4096;
        }
        Kind::Whisper { prefix, .. } => {
            m.whisper.encoder = Some(files.take(&dir, &format!("{prefix}-encoder.int8.onnx"))?);
            m.whisper.decoder = Some(files.take(&dir, &format!("{prefix}-decoder.int8.onnx"))?);
            m.whisper.task = Some("transcribe".into());
            m.tokens = Some(files.take(&dir, &format!("{prefix}-tokens.txt"))?);
        }
        Kind::Vosk => {
            let mut config = OnlineRecognizerConfig::default();
            let m = &mut config.model_config;
            m.transducer.encoder = Some(files.take(&dir, "encoder.onnx")?);
            m.transducer.decoder = Some(files.take(&dir, "decoder.onnx")?);
            m.transducer.joiner = Some(files.take(&dir, "joiner.onnx")?);
            m.tokens = Some(files.take(&dir, "tokens.txt")?);
            m.num_threads = 4;
            config.decoding_method = Some("greedy_search".into());
            return Ok(Reader::Online(OnlineRecognizer::create(&config).ok_or("rejected")?));
        }
    }
    Ok(Reader::Offline(OfflineRecognizer::create(&config).ok_or("rejected")?))
}

impl Reader {
    /// `language` is "bn", "hi" or "en", for models told the language.
    fn read(&self, kind: Kind, samples: &[f32], language: &str) -> String {
        match self {
            Self::Offline(recognizer) => {
                let stream = recognizer.create_stream();
                match kind {
                    Kind::Qwen { forced, hints } => {
                        if forced {
                            let name = match language {
                                "bn" => "Bengali",
                                "hi" => "Hindi",
                                _ => "English",
                            };
                            stream.set_option("language", name);
                        }
                        if hints {
                            stream.set_option("hotwords", HINTS);
                        }
                    }
                    Kind::Whisper { forced, .. } => {
                        if forced {
                            stream.set_option("language", language);
                        }
                        // it stops at 6 tokens a second otherwise, and a Bangla word can take several
                        stream.set_option("max_tokens_per_second", "30");
                        stream.set_option("max_context_tokens", "440");
                    }
                    _ => {}
                }
                stream.accept_waveform(RATE, samples);
                recognizer.decode(&stream);
                stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default()
            }
            Self::Online(recognizer) => {
                let stream = recognizer.create_stream();
                stream.accept_waveform(RATE, samples);
                // without trailing silence the last words never come out
                stream.accept_waveform(RATE, &[0.0; RATE as usize]);
                stream.input_finished();
                while recognizer.is_ready(&stream) {
                    recognizer.decode(&stream);
                }
                recognizer.get_result(&stream).map(|r| r.text.trim().to_string()).unwrap_or_default()
            }
        }
    }
}

/// Reads every recording with one model and prints what it heard, a line per recording, for [`bake_off`].
fn one(args: &[String]) -> Result<(), Box<dyn Error>> {
    let model = MODELS.iter().find(|m| m.name == args[0]).ok_or("no such model")?;
    let (folder, list, _) = folder_list_rest(&args[1..]);
    let list = lines(&list)?;
    let takes = recordings(&folder, &list)?;
    let mut files = Files::default();
    let at = Instant::now();
    let reader = load(model, &mut files)?;
    println!("load\t{}\t{}", at.elapsed().as_secs_f64(), files.bytes);
    let audio: Vec<Vec<f32>> =
        takes.iter().map(|(path, _)| read_wav(&path.to_string_lossy()).unwrap_or_default()).collect();
    // the first read is slow while it settles in
    if let Some(first) = audio.first() {
        reader.read(model.kind, first, "bn");
    }
    for ((path, line), samples) in takes.iter().zip(&audio) {
        let language = language_of(&list[line - 1]);
        let mut best = f64::MAX;
        let mut text = String::new();
        for _ in 0..2 {
            let at = Instant::now();
            text = reader.read(model.kind, samples, language);
            best = best.min(at.elapsed().as_secs_f64());
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let seconds = samples.len() as f64 / f64::from(RATE);
        println!("clip\t{name}\t{line}\t{seconds}\t{best}\t{}", text.replace(['\t', '\n'], " "));
    }
    Ok(())
}

// ---- the comparison ----

struct Clip {
    file: String,
    line: usize,
    seconds: f64,
    read: f64,
    text: String,
    /// The language a Qwen-like model said it heard, when it says.
    language: String,
}

struct Run {
    model: &'static Model,
    load: f64,
    bytes: u64,
    footprint: Option<u64>,
    clips: Vec<Clip>,
}

fn run(model: &'static Model, folder: &Path, list: &Path) -> Result<Run, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let output = Command::new("/usr/bin/time")
        .arg("-l")
        .arg(exe)
        .args(["--one", model.name])
        .arg(folder)
        .arg(list)
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        let tail: Vec<&str> = stderr.lines().rev().take(12).collect();
        return Err(tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
    }
    let footprint = stderr
        .lines()
        .find(|l| l.contains("peak memory footprint"))
        .and_then(|l| l.split_whitespace().next()?.parse().ok());
    let mut run = Run { model, load: 0., bytes: 0, footprint, clips: Vec::new() };
    for line in stdout.lines() {
        let fields: Vec<&str> = line.splitn(7, '\t').collect();
        match fields[..] {
            ["load", load, bytes] => (run.load, run.bytes) = (load.parse().unwrap_or(0.), bytes.parse().unwrap_or(0)),
            ["clip", file, line, seconds, read, text] => {
                let (language, text) = said_language(text);
                run.clips.push(Clip {
                    file: file.into(),
                    line: line.parse().unwrap_or(0),
                    seconds: seconds.parse().unwrap_or(0.),
                    read: read.parse().unwrap_or(0.),
                    text: text.into(),
                    language: language.into(),
                });
            }
            _ => {}
        }
    }
    Ok(run)
}

/// Rumble guessing the language writes "language Bengali" before the words.
fn said_language(text: &str) -> (&str, &str) {
    let Some(rest) = text.strip_prefix("language ") else { return ("", text) };
    let (language, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    (language.trim_end_matches(|c: char| !c.is_alphabetic()), rest.trim())
}

fn bake_off(args: &[String]) -> Result<(), Box<dyn Error>> {
    let (folder, list_path, names) = folder_list_rest(args);
    let list = lines(&list_path)?;
    let takes = recordings(&folder, &list)?;
    if takes.is_empty() {
        return Err("no recordings named after lines of the list".into());
    }
    let chosen: Vec<&'static Model> = if names.is_empty() {
        MODELS.iter().filter(|m| Path::new(MODELS_DIR).join(m.folder).is_dir()).collect()
    } else {
        names
            .iter()
            .map(|n| MODELS.iter().find(|m| m.name == n).ok_or(format!("no model {n}")))
            .collect::<Result<_, _>>()?
    };
    let mut runs = Vec::new();
    for model in chosen {
        eprintln!("reading {} recordings with {}", takes.len(), model.name);
        match run(model, &folder, &list_path) {
            Ok(run) => runs.push(run),
            Err(e) => eprintln!("{} failed:\n{e}", model.name),
        }
    }
    report(&runs, &list);
    Ok(())
}

#[derive(Default, Clone, Copy)]
struct Tally {
    words: usize,
    /// Words wrong, not counting the right word in another script.
    wrong: usize,
    /// The right word in another script.
    script: usize,
    chars: usize,
    chars_wrong: usize,
}

const GROUPS: [&str; 4] = ["bangla", "mixed", "hindi", "english"];

fn group(reference: &str) -> &'static str {
    let s = scripts(reference);
    match (s.bengali > 0, s.devanagari > 0, s.latin > 0) {
        (_, true, _) => "hindi",
        (true, _, true) => "mixed",
        (true, _, false) => "bangla",
        _ => "english",
    }
}

fn language_of(reference: &str) -> &'static str {
    match group(reference) {
        "hindi" => "hi",
        "english" => "en",
        _ => "bn",
    }
}

fn report(runs: &[Run], list: &[String]) {
    let mut out = String::new();
    let _ = writeln!(out, "\n| model | license | on disk | load | read per clip | real-time factor | memory peak |");
    let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- | --- |");
    for run in runs {
        let read: f64 = run.clips.iter().map(|c| c.read).sum();
        let audio: f64 = run.clips.iter().map(|c| c.seconds).sum();
        let footprint = run.footprint.map_or("?".into(), |b| format!("{} MB", b / 1_000_000));
        let _ = writeln!(
            out,
            "| {} | {} | {} MB | {:.1} s | {:.2} s | {:.2} | {footprint} |",
            run.model.name,
            run.model.license,
            run.bytes / 1_000_000,
            run.load,
            read / run.clips.len().max(1) as f64,
            read / audio.max(0.001),
        );
    }

    let mut tallies: Vec<BTreeMap<&str, Tally>> = Vec::new();
    let mut swaps: Vec<Vec<(String, String)>> = Vec::new();
    for run in runs {
        let mut by_group = BTreeMap::new();
        let mut pairs = Vec::new();
        for clip in &run.clips {
            let reference = &list[clip.line - 1];
            let t: &mut Tally = by_group.entry(group(reference)).or_default();
            let said = words(reference);
            let heard = words(&clip.text);
            let (wrong, swapped) = align(&said, &heard);
            t.words += said.len();
            t.wrong += wrong;
            t.script += swapped.len();
            pairs.extend(swapped);
            let said: Vec<char> = canon(reference).chars().filter(|c| *c != ' ').collect();
            let heard: Vec<char> = canon(&clip.text).chars().filter(|c| *c != ' ').collect();
            t.chars += said.len();
            t.chars_wrong += distance(&said, &heard);
        }
        tallies.push(by_group);
        swaps.push(pairs);
    }
    let present: Vec<&str> = GROUPS.into_iter().filter(|g| tallies.iter().any(|t| t.contains_key(g))).collect();
    let _ = writeln!(
        out,
        "\nWords wrong (WER) not counting a right word in the other script, which is counted on its own; characters wrong \
         (CER) without spaces.\n"
    );
    let mut head = String::from("| model |");
    for g in &present {
        let _ = write!(head, " {g} WER | {g} wrong script | {g} WER counting those | {g} CER |");
    }
    let _ = writeln!(out, "{head}\n|{}", " --- |".repeat(1 + 4 * present.len()));
    for (run, by_group) in runs.iter().zip(&tallies) {
        let _ = write!(out, "| {} |", run.model.name);
        for g in &present {
            let t = by_group.get(g).copied().unwrap_or_default();
            let pct = |a: usize, b: usize| 100. * a as f64 / b.max(1) as f64;
            let (wer, strict, cer) =
                (pct(t.wrong, t.words), pct(t.wrong + t.script, t.words), pct(t.chars_wrong, t.chars));
            let _ = write!(out, " {wer:.0}% | {} | {strict:.0}% | {cer:.0}% |", t.script);
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "\nWhat each model heard (script share of the letters: bn Bangla, hi Devanagari, la Latin):");
    let mut lines: Vec<(usize, &str)> =
        runs.iter().flat_map(|r| r.clips.iter().map(|c| (c.line, c.file.as_str()))).collect();
    lines.sort();
    lines.dedup();
    for (line, file) in lines {
        let reference = &list[line - 1];
        let _ = writeln!(out, "\n{line}. [{}] {file}: {reference}", group(reference));
        for run in runs {
            if let Some(clip) = run.clips.iter().find(|c| c.file == file) {
                let (wrong, swapped) = align(&words(reference), &words(&clip.text));
                let _ = writeln!(
                    out,
                    "    {:<13} {:>2} wrong {:>2} script  [{}]  {}{}",
                    run.model.name,
                    wrong,
                    swapped.len(),
                    scripts(&clip.text).share(),
                    if clip.language.is_empty() { String::new() } else { format!("(said {}) ", clip.language) },
                    clip.text
                );
            }
        }
    }
    let _ = writeln!(out, "\nCounted as the right word in the other script:");
    for (run, pairs) in runs.iter().zip(&swaps) {
        let pairs: Vec<String> = pairs.iter().map(|(a, b)| format!("{a}→{b}")).collect();
        let _ = writeln!(out, "    {}: {}", run.model.name, pairs.join(", "));
    }
    println!("{out}");
}

// ---- scoring ----

#[derive(Default)]
struct Scripts {
    bengali: usize,
    devanagari: usize,
    latin: usize,
    other: usize,
}

impl Scripts {
    fn share(&self) -> String {
        let all = (self.bengali + self.devanagari + self.latin + self.other).max(1);
        let parts = [("bn", self.bengali), ("hi", self.devanagari), ("la", self.latin), ("other", self.other)];
        let parts: Vec<String> =
            parts.iter().filter(|p| p.1 > 0).map(|(n, c)| format!("{n} {}%", 100 * c / all)).collect();
        parts.join(" ")
    }
}

fn scripts(text: &str) -> Scripts {
    let mut s = Scripts::default();
    for c in text.chars().filter(|c| c.is_alphabetic() || is_indic(*c)) {
        match c {
            '\u{0980}'..='\u{09FF}' => s.bengali += 1,
            '\u{0900}'..='\u{097F}' => s.devanagari += 1,
            c if c.is_ascii_alphabetic() => s.latin += 1,
            _ => s.other += 1,
        }
    }
    s
}

fn is_indic(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{09FF}') && !matches!(c, '\u{0964}' | '\u{0965}')
}

/// One spelling for text that can be written more than one way, without punctuation or case.
fn canon(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            // a dot under the letter: written as one character or two
            '\u{09DC}' => out.push_str("\u{09A1}\u{09BC}"),
            '\u{09DD}' => out.push_str("\u{09A2}\u{09BC}"),
            '\u{09DF}' => out.push_str("\u{09AF}\u{09BC}"),
            '\u{0958}'..='\u{095F}' => {
                let base = ['क', 'ख', 'ग', 'ज', 'ड', 'ढ', 'फ', 'य'][c as usize - 0x0958];
                out.push(base);
                out.push('\u{093C}');
            }
            '\u{0929}' => out.push_str("\u{0928}\u{093C}"),
            '\u{0931}' => out.push_str("\u{0930}\u{093C}"),
            '\u{0934}' => out.push_str("\u{0933}\u{093C}"),
            // the two halves of ো and ৌ
            '\u{09BE}' if out.ends_with('\u{09C7}') => {
                out.pop();
                out.push('\u{09CB}');
            }
            '\u{09D7}' if out.ends_with('\u{09C7}') => {
                out.pop();
                out.push('\u{09CC}');
            }
            '\u{200C}' | '\u{200D}' | '\'' | '’' | '‘' => {}
            c if c.is_alphanumeric() || is_indic(c) => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out
}

fn words(text: &str) -> Vec<String> {
    canon(text).split_whitespace().map(String::from).collect()
}

/// Roughly how a word sounds, by its consonants, the same whichever script it's in: meeting and মিটিং are both "mtn".
fn skeleton(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let after_virama = i > 0 && matches!(chars[i - 1], '\u{09CD}' | '\u{094D}');
        let nukta = matches!(next, Some('\u{09BC}' | '\u{093C}'));
        let sound = match c {
            'p' | 's' | 'c' if next == Some('h') => {
                i += 1;
                Some(if c == 'p' { 'p' } else { c })
            }
            'c' if next == Some('k') => {
                i += 1;
                Some('k')
            }
            'n' if next == Some('g') && chars.get(i + 2).is_none_or(|c| !c.is_ascii_alphabetic()) => {
                i += 1;
                Some('n')
            }
            'c' if matches!(next, Some('e' | 'i' | 'y')) => Some('s'),
            'x' => {
                out.push('k');
                Some('s')
            }
            'c' | 'k' | 'q' => Some('k'),
            'g' | 'j' | 'z' => Some('g'),
            'f' | 'p' => Some('p'),
            'b' | 'v' | 'w' => Some('b'),
            't' | 'd' | 'l' | 'm' | 'n' | 'r' | 's' => Some(c),
            // Bangla
            'ড' | 'ঢ' if nukta => Some('r'),
            'য' if nukta || after_virama => None,
            'ক' | 'খ' => Some('k'),
            'গ' | 'ঘ' | 'জ' | 'ঝ' | 'য' => Some('g'),
            'চ' | 'ছ' => Some('c'),
            'ঙ' | 'ঞ' | 'ণ' | 'ন' | 'ং' => Some('n'),
            'ট' | 'ঠ' | 'ত' | 'থ' | 'ৎ' => Some('t'),
            'ড' | 'ঢ' | 'দ' | 'ধ' => Some('d'),
            'প' | 'ফ' => Some('p'),
            'ব' | 'ভ' => Some('b'),
            'ম' => Some('m'),
            'র' => Some('r'),
            'ল' => Some('l'),
            'শ' | 'ষ' | 'স' => Some('s'),
            // Hindi
            'ड' | 'ढ' if nukta => Some('r'),
            'क' | 'ख' => Some('k'),
            'ग' | 'घ' | 'ज' | 'झ' => Some('g'),
            'च' | 'छ' => Some('c'),
            'ङ' | 'ञ' | 'ण' | 'न' | 'ं' | 'ँ' => Some('n'),
            'ट' | 'ठ' | 'त' | 'थ' => Some('t'),
            'ड' | 'ढ' | 'द' | 'ध' => Some('d'),
            'प' | 'फ' => Some('p'),
            'ब' | 'भ' | 'व' => Some('b'),
            'म' => Some('m'),
            'र' => Some('r'),
            'ल' => Some('l'),
            'श' | 'ष' | 'स' => Some('s'),
            _ => None,
        };
        if let Some(s) = sound
            && !out.ends_with(s)
        {
            out.push(s);
        }
        i += 1;
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Bangla,
    Devanagari,
    Latin,
}

fn script_of(word: &str) -> Option<Script> {
    let s = scripts(word);
    [(s.bengali, Script::Bangla), (s.devanagari, Script::Devanagari), (s.latin, Script::Latin)]
        .into_iter()
        .find_map(|(n, script)| (n > 0).then_some(script))
}

/// The same word written in Latin letters on one side and Bangla or Devanagari on the other. Bangla written in
/// Devanagari is just wrong.
fn same_word(said: &str, heard: &str) -> bool {
    match (script_of(said), script_of(heard)) {
        (Some(a), Some(b)) if a != b && (a == Script::Latin || b == Script::Latin) => {}
        _ => return false,
    }
    let (a, b): (Vec<char>, Vec<char>) = (skeleton(said).chars().collect(), skeleton(heard).chars().collect());
    let longest = a.len().max(b.len());
    let off = distance(&a, &b);
    !a.is_empty() && !b.is_empty() && if longest <= 2 { off == 0 } else { off * 10 <= longest * 4 }
}

/// Words wrong, and the words that were right but in the other script.
fn align(said: &[String], heard: &[String]) -> (usize, Vec<(String, String)>) {
    // cost so far: (wrong, other script), and the step that got there
    let (n, m) = (said.len(), heard.len());
    let mut cost = vec![vec![(0usize, 0usize); m + 1]; n + 1];
    for (i, row) in cost.iter_mut().enumerate() {
        row[0] = (i, 0);
    }
    for (j, cell) in cost[0].iter_mut().enumerate() {
        *cell = (j, 0);
    }
    for i in 1..=n {
        for j in 1..=m {
            let (a, b) = (&said[i - 1], &heard[j - 1]);
            let (w, s) = cost[i - 1][j - 1];
            let replace = if a == b {
                (w, s)
            } else if same_word(a, b) {
                (w, s + 1)
            } else {
                (w + 1, s)
            };
            let drop = (cost[i - 1][j].0 + 1, cost[i - 1][j].1);
            let add = (cost[i][j - 1].0 + 1, cost[i][j - 1].1);
            cost[i][j] = replace.min(drop).min(add);
        }
    }
    let mut swapped = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        let (a, b) = (&said[i - 1], &heard[j - 1]);
        let (w, s) = cost[i - 1][j - 1];
        let step = if a == b {
            (w, s)
        } else if same_word(a, b) {
            (w, s + 1)
        } else {
            (w + 1, s)
        };
        if step == cost[i][j] {
            if a != b && same_word(a, b) {
                swapped.push((a.clone(), b.clone()));
            }
            i -= 1;
            j -= 1;
        } else if cost[i][j] == (cost[i - 1][j].0 + 1, cost[i - 1][j].1) {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    swapped.reverse();
    (cost[n][m].0, swapped)
}

/// Things missing, added or wrong.
fn distance<T: PartialEq>(said: &[T], heard: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, h) in heard.iter().enumerate() {
            let best = (corner + usize::from(s != h)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[heard.len()]
}

// ---- telling languages apart ----

/// The languages the app would choose between.
const CHOICES: [&str; 3] = ["bn", "en", "hi"];

fn lid(args: &[String]) -> Result<(), Box<dyn Error>> {
    let (folder, list_path, names) = folder_list_rest(args);
    let list = lines(&list_path)?;
    let takes = recordings(&folder, &list)?;
    let speech = VoiceActivityDetector::create(
        &VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(format!("{MODELS_DIR}/silero_vad.onnx")),
                threshold: 0.3,
                min_silence_duration: 0.25,
                min_speech_duration: 0.1,
                window_size: 512,
                max_speech_duration: 30.0,
            },
            sample_rate: RATE,
            num_threads: 1,
            ..Default::default()
        },
        60.0,
    )
    .ok_or("silence model rejected")?;

    for (name, folder_name, prefix) in LID_MODELS {
        if !names.is_empty() && !names.iter().any(|n| n == name) {
            continue;
        }
        let dir = Path::new(MODELS_DIR).join(folder_name);
        if !dir.is_dir() {
            eprintln!("skipped {name}: not downloaded");
            continue;
        }
        let mut config = OfflineRecognizerConfig::default();
        let mut files = Files::default();
        config.model_config.whisper.encoder = Some(files.take(&dir, &format!("{prefix}-encoder.int8.onnx"))?);
        config.model_config.whisper.decoder = Some(files.take(&dir, &format!("{prefix}-decoder.int8.onnx"))?);
        config.model_config.whisper.task = Some("transcribe".into());
        config.model_config.tokens = Some(files.take(&dir, &format!("{prefix}-tokens.txt"))?);
        config.model_config.num_threads = 4;
        let recognizer = OfflineRecognizer::create(&config).ok_or("rejected")?;
        // (whisper's own pick, the likeliest of bn/en/hi, its share of those three)
        let guess = |samples: &[f32]| {
            let stream = recognizer.create_stream();
            stream.set_option("top_k_langs", "-1");
            // only the language is wanted, not the words
            stream.set_option("max_tokens_per_second", "1");
            stream.accept_waveform(RATE, samples);
            recognizer.decode(&stream);
            let result = stream.get_result().unwrap_or_else(|| unreachable!());
            let ours: Vec<_> = result.lang_probs.iter().filter(|p| CHOICES.contains(&p.lang.as_str())).collect();
            let total: f32 = ours.iter().map(|p| p.prob).sum();
            let best = ours.iter().max_by(|a, b| a.prob.total_cmp(&b.prob));
            let mut pick = best.map_or("?".into(), |p| format!("{} {:.0}%", p.lang, 100. * p.prob / total.max(1e-9)));
            // between English and Bangla only, as for someone who speaks those two
            let prob = |lang: &str| ours.iter().find(|p| p.lang == lang).map_or(0., |p| p.prob);
            let (en, bn) = (prob("en"), prob("bn"));
            let _ = write!(
                pick,
                " [en/bn: {} {:.0}%]",
                if en >= bn { "en" } else { "bn" },
                100. * en.max(bn) / (en + bn).max(1e-9)
            );
            (result.lang.trim_matches(|c| c == '<' || c == '>' || c == '|').to_string(), pick)
        };
        println!("\n{name} ({} MB):", files.bytes / 1_000_000);
        let (mut right, mut all) = (0, 0);
        let mut slowest = 0f64;
        for (path, line) in &takes {
            let Some(samples) = read_wav(&path.to_string_lossy()) else { continue };
            let expected = language_of(&list[line - 1]);
            let at = Instant::now();
            let (own, pick) = guess(&samples);
            slowest = slowest.max(at.elapsed().as_secs_f64());
            all += 1;
            right += usize::from(pick.starts_with(expected));
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let mut row = format!("    {file:<20} expected {expected}  whole: {own} / {pick}");
            for secs in [1.0, 2.0] {
                let n = (secs * f64::from(RATE)) as usize;
                if samples.len() > n {
                    let (own, pick) = guess(&samples[..n]);
                    let _ = write!(row, "  first {secs} s: {own} / {pick}");
                }
            }
            speech.reset();
            speech.clear();
            let mut pieces = Vec::new();
            let mut take = |speech: &VoiceActivityDetector| {
                while let Some(piece) = speech.front() {
                    pieces.push(piece.samples().to_vec());
                    speech.pop();
                }
            };
            // in its own window size: given a second at a time it never finds a pause
            for window in samples.chunks(512) {
                speech.accept_waveform(window);
                take(&speech);
            }
            speech.flush();
            take(&speech);
            if pieces.len() > 1 {
                let picks: Vec<String> = pieces.iter().map(|p| guess(p).1).collect();
                let _ = write!(row, "  pieces: {}", picks.join(" | "));
            }
            println!("{row}");
        }
        println!("    whole recordings right among bn/en/hi: {right} of {all}; slowest {slowest:.2} s");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str) -> Vec<String> {
        words(text)
    }

    #[test]
    fn punctuation_and_spelling_dont_count() {
        assert_eq!(w("ভাই, meeting টা কি postpone হয়ে গেছে?"), w("ভাই meeting টা কি Postpone হয়ে গেছে"));
        // য় as one character and as two
        assert_eq!(canon("\u{09DF}"), canon("\u{09AF}\u{09BC}"));
        assert_eq!(w("गेल।"), ["गेल"]);
    }

    #[test]
    fn an_english_word_in_bangla_letters_is_its_own_count() {
        let (wrong, swapped) = align(&w("ভাই, meeting টা কি postpone হয়ে গেছে?"), &w("ভাই মিটিং টা কি পোস্টপোন হয়ে গেছে"));
        assert_eq!((wrong, swapped.len()), (0, 2));
        let (wrong, swapped) = align(&w("Okay bhai, আমি GitHub এ PR টা"), &w("ওকে ভাই আমি গিটহাব এ পিআর টা"));
        assert_eq!((wrong, swapped.len()), (0, 4));
        // a different word is still wrong
        let (wrong, swapped) = align(&w("laptop টা"), &w("ভাত টা"));
        assert_eq!((wrong, swapped.len()), (1, 0));
    }
}
