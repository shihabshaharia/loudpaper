// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! For choosing how to tell English from Bangla or Hindi with English in it. For each line `id<tab>file.wav` of a list:
//! what each model writes, how sure Cohere was, and Whisper's and VoxLingua's chances, one tab-separated line each.
//!
//! ```text
//! cargo run --release -p voice-speech --example mixed_speech -- models clips.list > clips.tsv
//! ```

use std::fs;
use voice_speech::{English, LanguageId, Models, Parakeet, Spotter, Transcriber, read_wav};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let models = Models::new(args.next().ok_or("the models folder")?).with_english(English::Cohere);
    let list = fs::read_to_string(args.next().ok_or("a list of clips")?)?;
    let (cohere, parakeet) = (Transcriber::cohere(&models)?, Transcriber::parakeet(&models, Parakeet::V2English)?);
    let (bangla, hindi) = (Transcriber::bangla(&models)?, Transcriber::hindi(&models)?);
    let (whisper, vox) = (Spotter::new(&models)?, LanguageId::new(&models)?);
    println!("id\tcohere\tsure\tparakeet\tbangla\thindi\twhisper_en\tvox_en\tvox_bn\tvox_hi");
    for line in list.lines() {
        let (id, file) = line.split_once('\t').ok_or("id<tab>file")?;
        let samples = read_wav(file).ok_or("needs 16 kHz WAV files")?;
        let (text, sure) = cohere.read_with_sureness(&samples);
        let chance = |chances: &[(String, f32)], codes: &[&str]| -> f32 {
            chances.iter().filter(|(code, _)| codes.contains(&code.as_str())).map(|(_, p)| *p).sum()
        };
        let (w, v) = (whisper.chances(&samples), vox.chances(&samples));
        println!(
            "{id}\t{text}\t{:.3}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}",
            sure.unwrap_or(-9.),
            parakeet.read(&samples, &[]),
            bangla.read(&samples, &[]),
            hindi.read(&samples, &[]),
            chance(&w, &["en"]),
            chance(&v, &["en"]),
            chance(&v, &["bn", "as"]),
            chance(&v, &["hi", "ur", "sd", "pa", "mr"]),
        );
    }
    Ok(())
}
