// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Reads recordings with the Hinglish Qwen3-ASR fine-tune (Srota-Conv, int8), for timing and its text.
//!
//!     cargo run --release -p voice-speech --example hinglish -- [--long] [--threads N] FILE.wav...
//!
//! `--long` lets it write up to 1024 tokens in 4096 in all; without, the export's own 128 in 512.

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};
use std::time::Instant;
use voice_speech::read_wav;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../models/qwen3-asr-0.6b-hinglish-int8");

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let long = args.iter().any(|a| a == "--long");
    args.retain(|a| a != "--long");
    let mut threads = 4;
    if let Some(at) = args.iter().position(|a| a == "--threads") {
        threads = args[at + 1].parse().expect("a number of threads");
        args.drain(at..at + 2);
    }
    let mut config = OfflineRecognizerConfig::default();
    let m = &mut config.model_config;
    m.qwen3_asr.conv_frontend = Some(format!("{FOLDER}/conv_frontend.onnx"));
    m.qwen3_asr.encoder = Some(format!("{FOLDER}/encoder.int8.onnx"));
    m.qwen3_asr.decoder = Some(format!("{FOLDER}/decoder.int8.onnx"));
    m.qwen3_asr.tokenizer = Some(format!("{FOLDER}/tokenizer"));
    if long {
        m.qwen3_asr.max_new_tokens = 1024;
        m.qwen3_asr.max_total_len = 4096;
    }
    m.num_threads = threads;
    let loading = Instant::now();
    let recognizer = OfflineRecognizer::create(&config).expect("the Hinglish model");
    eprintln!("loaded in {:.1} s", loading.elapsed().as_secs_f32());
    for file in &args {
        let Some(samples) = read_wav(file) else {
            eprintln!("{file}: not a 16 kHz mono WAV");
            continue;
        };
        let started = Instant::now();
        let stream = recognizer.create_stream();
        stream.accept_waveform(16_000, &samples);
        recognizer.decode(&stream);
        let text = stream.get_result().map(|r| r.text).unwrap_or_default();
        let took = started.elapsed().as_secs_f32();
        let seconds = samples.len() as f32 / 16_000.;
        println!("{file}\t{seconds:.1} s\tread in {took:.2} s ({:.2}x)\t{}", took / seconds, text.trim());
    }
}
