// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A voice as a list of numbers: two sentences by one person come out alike, by two people less so. The model is
//! NVIDIA's TitaNet small, as sherpa-onnx exports it.

use crate::{Error, Models, SAMPLE_RATE};
use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};

pub struct Voiceprints {
    extractor: SpeakerEmbeddingExtractor,
}

impl Voiceprints {
    pub fn new(models: &Models) -> Result<Self, Error> {
        let config =
            SpeakerEmbeddingExtractorConfig { model: Some(models.voiceprint()?), num_threads: 1, ..Default::default() };
        let extractor = SpeakerEmbeddingExtractor::create(&config).ok_or(Error::ModelRejected("speaker"))?;
        Ok(Self { extractor })
    }

    /// Of one stretch of speech, at unit length; None when it's too short to tell.
    pub fn of(&self, samples: &[f32]) -> Option<Vec<f32>> {
        let stream = self.extractor.create_stream()?;
        stream.accept_waveform(SAMPLE_RATE, samples);
        stream.input_finished();
        if !self.extractor.is_ready(&stream) {
            return None;
        }
        let print = self.extractor.compute(&stream)?;
        let length = print.iter().map(|x| x * x).sum::<f32>().sqrt();
        (length > 0.).then(|| print.iter().map(|x| x / length).collect())
    }
}
