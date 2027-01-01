// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Where the model files are. `scripts/fetch-models.sh` puts them there.

use crate::Error;
use std::path::{Path, PathBuf};

const KEYWORDS: &str = "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01";
/// AI4Bharat's Bangla IndicConformer (MIT), exported to ONNX by OpenVoiceOS: `scripts/fetch-language-models.sh indic-bn`.
const BANGLA: &str = "indic-conformer-bn-openvoiceos";
/// The same, for Hindi: `scripts/fetch-language-models.sh indic-hi`.
const HINDI: &str = "indic-conformer-hi-openvoiceos";
/// Srota-Conv (Apache-2.0), a Hinglish fine-tune of Alibaba's Qwen3-ASR 0.6B (Apache-2.0): Hindi in Devanagari and
/// English in English. Exported to sherpa-onnx int8 by scazzy: `scripts/fetch-language-models.sh hinglish`.
const HINGLISH: &str = "qwen3-asr-0.6b-hinglish-int8";
/// OpenAI's Whisper (MIT), for telling languages apart: `scripts/fetch-language-models.sh tiny`.
const WHISPER: &str = "sherpa-onnx-whisper-";
/// VoxLingua107 language identification, from krut42/voice-lid-ecapa-voxlingua107.
const LANGUAGE_ID: &str = "voxlingua107-ecapa-krut42";

/// Cohere's small English model (Apache-2.0), packed for transcribe.cpp by Handy.
const COHERE: &str = "cohere-transcribe-2.0-nano/cohere-transcribe-2.0-nano-Q4_K_M.gguf";

/// What English is read with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum English {
    /// Cohere Transcribe 2.0 Nano, or Parakeet where its file isn't there.
    #[default]
    Cohere,
    /// NVIDIA's Parakeet TDT 0.6B v2.
    Parakeet,
}

/// Whether this processor has what the Windows build of Cohere's engine is made for: Intel's since 2013 and AMD's since
/// 2015 do, but for some of the cheapest.
fn runs_cohere() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("bmi2");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// NVIDIA's Parakeet speech models. Neither covers Bangla or Hindi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parakeet {
    /// 25 European languages.
    V3,
    /// English only, and what the app uses: it makes fewer mistakes in English than v3.
    V2English,
    /// English only, 110M: a quarter of v2's memory, for a possible lighter option. Not used by the app yet.
    Small,
}

impl Parakeet {
    fn folder(self) -> &'static str {
        match self {
            Self::V3 => "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
            Self::V2English => "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
            Self::Small => "sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Models {
    root: PathBuf,
    english: English,
}

impl Models {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), english: English::Parakeet }
    }

    /// With English read by this one.
    pub fn with_english(mut self, english: English) -> Self {
        self.english = english;
        self
    }

    /// What English is read with: the one asked for, if it's there.
    pub fn english(&self) -> English {
        if self.english == English::Cohere && runs_cohere() && self.cohere().is_ok() {
            English::Cohere
        } else {
            English::Parakeet
        }
    }

    /// Whether Cohere's model is here to choose.
    pub fn has_cohere(&self) -> bool {
        self.cohere().is_ok()
    }

    pub(crate) fn cohere(&self) -> Result<String, Error> {
        existing(&self.root.join(COHERE))
    }

    pub(crate) fn silence(&self) -> Result<String, Error> {
        existing(&self.root.join("silero_vad.onnx"))
    }

    pub(crate) fn voiceprint(&self) -> Result<String, Error> {
        existing(&self.root.join("nemo_en_titanet_small.onnx"))
    }

    pub(crate) fn keywords(&self, file: &str) -> Result<String, Error> {
        existing(&self.root.join(KEYWORDS).join(file))
    }

    pub(crate) fn bangla(&self, file: &str) -> Result<String, Error> {
        existing(&self.root.join(BANGLA).join(file))
    }

    pub(crate) fn hindi(&self, file: &str) -> Result<String, Error> {
        existing(&self.root.join(HINDI).join(file))
    }

    pub(crate) fn hinglish(&self, file: &str) -> Result<String, Error> {
        existing(&self.root.join(HINGLISH).join(file))
    }

    /// `size`: tiny, base or small.
    pub(crate) fn whisper(&self, size: &str, file: &str) -> Result<String, Error> {
        existing(&self.root.join(format!("{WHISPER}{size}")).join(format!("{size}-{file}")))
    }

    pub(crate) fn language_id(&self, file: &str) -> Result<String, Error> {
        existing(&self.root.join(LANGUAGE_ID).join(file))
    }

    pub(crate) fn parakeet(&self, which: Parakeet, file: &str) -> Result<String, Error> {
        existing(&self.root.join(which.folder()).join(file))
    }
}

/// sherpa-onnx ends the whole process on some missing files, and on a cut-short list of tokens, so each one is
/// checked first. A damaged list counts as missing.
fn existing(path: &Path) -> Result<String, Error> {
    let tokens = path.file_name().and_then(|n| n.to_str()).filter(|n| n.ends_with("tokens.txt"));
    match path.to_str() {
        Some(s) if path.is_file() && tokens.is_none_or(|name| whole_tokens(path, name == "tokens.txt")) => {
            Ok(s.to_string())
        }
        _ => Err(Error::ModelMissing(path.to_path_buf())),
    }
}

/// A list of tokens as written: one a line, each followed by its number, counting from 0, to the end of its last line.
/// With `blank`, it has the blank token the model ends every word with.
fn whole_tokens(path: &Path, blank: bool) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let text = String::from_utf8_lossy(&bytes);
    let numbered = text
        .lines()
        .enumerate()
        .all(|(n, line)| line.rsplit_once(' ').and_then(|(_, number)| number.parse::<usize>().ok()) == Some(n));
    !text.is_empty() && text.ends_with('\n') && numbered && (!blank || text.lines().any(|l| l.starts_with("<blk> ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_short_list_of_tokens_counts_as_missing() {
        let dir = std::env::temp_dir().join(format!("loudpaper-tokens-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tokens.txt");
        let whole = "<blk> 0\n▁the 1\nক 2\n";
        for (text, ok) in [(whole, true), (&whole[..whole.len() - 1], false), ("▁the 0\nক 1\n", false), ("", false)]
        {
            std::fs::write(&path, text).unwrap();
            assert_eq!(existing(&path).is_ok(), ok, "{text:?}");
        }
        // Whisper's has no blank
        std::fs::write(dir.join("tiny-tokens.txt"), "IQ== 0\nIg== 1\n").unwrap();
        assert!(existing(&dir.join("tiny-tokens.txt")).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_model_on_this_computer_has_a_whole_list_of_tokens() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models");
        let Ok(folders) = std::fs::read_dir(&root) else { return };
        for folder in folders.flatten() {
            for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                let path = file.path();
                if path.to_str().is_some_and(|p| p.ends_with("tokens.txt")) {
                    assert!(existing(&path).is_ok(), "{}", path.display());
                }
            }
        }
    }
}
