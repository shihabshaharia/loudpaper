// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which language a recording is in, for people who dictate in more than one.
//!
//! OpenAI's Whisper tiny, only for its first guess: which language it would write. Asked to choose between English and
//! Bangla alone, it picked right for all 105 English recordings (7 of the Mac's voices) and all 13 Bangla ones in the
//! language test, each whole sentence in 0.1–0.2 s. A second or less of speech is too little to go by.

use crate::{Error, Models, SAMPLE_RATE};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};

/// Whisper hears 30 s at a time; the start of a long dictation says its language as well as the whole would.
const HEARS: usize = 30 * SAMPLE_RATE as usize;

pub struct Spotter {
    recognizer: OfflineRecognizer,
}

impl Spotter {
    pub fn new(models: &Models) -> Result<Self, Error> {
        Self::whisper(models, "tiny")
    }

    /// With a bigger Whisper: `size` base or small, to compare.
    pub fn whisper(models: &Models, size: &str) -> Result<Self, Error> {
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.whisper.encoder = Some(models.whisper(size, "encoder.int8.onnx")?);
        config.model_config.whisper.decoder = Some(models.whisper(size, "decoder.int8.onnx")?);
        config.model_config.whisper.task = Some("transcribe".into());
        config.model_config.tokens = Some(models.whisper(size, "tokens.txt")?);
        config.model_config.num_threads = 4;
        let recognizer = OfflineRecognizer::create(&config).ok_or(Error::ModelRejected("language"))?;
        Ok(Self { recognizer })
    }

    /// The likeliest of `among` (Whisper's codes: "en", "bn", "hi"), and its share of their chances, from 0 to 1.
    /// `None` for silence or an unknown code.
    pub fn pick<'a>(&self, samples: &[f32], among: &[&'a str]) -> Option<(&'a str, f32)> {
        let chances = self.chances(samples);
        let chance = |code: &str| chances.iter().find(|(c, _)| c == code).map_or(0., |(_, p)| *p);
        let total: f32 = among.iter().map(|code| chance(code)).sum();
        let best = among.iter().copied().max_by(|a, b| chance(a).total_cmp(&chance(b)))?;
        (total > 0.).then(|| (best, chance(best) / total))
    }

    /// Every language's chance, by Whisper's code, likeliest first. Empty if it couldn't tell.
    pub fn chances(&self, samples: &[f32]) -> Vec<(String, f32)> {
        // Whisper crashes on a few samples, and can't tell a language from a tenth of a second anyway
        if samples.len() < crate::transcriber::LEAST {
            return Vec::new();
        }
        let stream = self.recognizer.create_stream();
        // every language's chance, not just the likeliest of all ninety-nine
        stream.set_option("top_k_langs", "-1");
        // Only the language is wanted, and Whisper picks it before writing anything: with no words to write it takes
        // a third of the time. It warns that it stopped at the limit, every time; the app leaves that out of its log.
        stream.set_option("max_tokens_per_second", "0");
        stream.accept_waveform(SAMPLE_RATE, &samples[..samples.len().min(HEARS)]);
        self.recognizer.decode(&stream);
        let Some(result) = stream.get_result() else { return Vec::new() };
        let mut chances: Vec<(String, f32)> = result.lang_probs.into_iter().map(|p| (p.lang, p.prob)).collect();
        chances.sort_by(|a, b| b.1.total_cmp(&a.1));
        chances
    }
}
