// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The always-on half: two small models that find the wake word and cut the sound into sentences.

use crate::{Error, Models, SAMPLE_RATE, pieces::Pieces};
use std::collections::VecDeque;

use sherpa_onnx::{
    KeywordSpotter, KeywordSpotterConfig, OnlineStream, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector,
};

/// Sentences start this much earlier than the silence filter says. It notices speech late and clips soft openings:
/// without this, "I'll send it" can reach the router as "send it" and press Enter.
const LEAD_IN: u64 = SAMPLE_RATE as u64 * 3 / 10;
/// Longest sentence, in seconds. The filter cuts longer ones.
const LONGEST: f32 = 30.0;

/// How eagerly the wake word is heard: tested with `examples/wake_eval.rs` on the default word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eagerness {
    /// Leans the model towards the wake word's pieces: higher hears it more, and in more places it isn't.
    pub boost: f32,
    /// How sure the model must be, 0 to 1: higher misses more, and is fooled less.
    pub threshold: f32,
}

impl Default for Eagerness {
    fn default() -> Self {
        Self { boost: 1.0, threshold: 0.25 }
    }
}

/// Positions count samples since the listener started.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    WakeWord {
        at: u64,
    },
    /// Someone spoke and then stopped.
    Sentence {
        start: u64,
        samples: Vec<f32>,
    },
}

pub struct Listener {
    silence: VoiceActivityDetector,
    /// `None` when there is no wake word to wait for.
    wake: Option<(KeywordSpotter, OnlineStream)>,
    /// The latest sound, enough to reach back to the start of the longest sentence.
    recent: VecDeque<f32>,
    /// How many samples have come in: `recent` ends here.
    position: u64,
    last_end: u64,
    /// Sound not yet given to the silence filter, which ends sentences reliably only when fed its own window size.
    unfiltered: Vec<f32>,
    /// Where the sentence being said now started, about: the silence filter hears speech a moment in.
    speaking_from: Option<u64>,
}

/// The silence filter's window, in samples.
/// How far into speech the silence filter hears it, about, in samples: 0.3 s.
const HEARD_AFTER: u64 = SAMPLE_RATE as u64 * 3 / 10;
const WINDOW: usize = 512;

impl Listener {
    pub fn new(models: &Models, wake_word: Option<&str>) -> Result<Self, Error> {
        Self::tuned(models, wake_word, Eagerness::default())
    }

    pub fn tuned(models: &Models, wake_word: Option<&str>, eagerness: Eagerness) -> Result<Self, Error> {
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(models.silence()?),
                threshold: 0.5,
                // a pause this long ends a sentence: shorter cuts people off, longer makes "send it" feel slow
                min_silence_duration: 0.5,
                min_speech_duration: 0.2,
                window_size: WINDOW as i32,
                max_speech_duration: LONGEST,
            },
            sample_rate: SAMPLE_RATE,
            num_threads: 1,
            ..Default::default()
        };
        let silence = VoiceActivityDetector::create(&config, 60.0).ok_or(Error::ModelRejected("silence"))?;
        let wake = wake_word.map(|word| spotter(models, word, eagerness)).transpose()?;
        Ok(Self {
            silence,
            wake,
            recent: VecDeque::new(),
            position: 0,
            last_end: 0,
            unfiltered: Vec::new(),
            speaking_from: None,
        })
    }

    /// Feed the microphone in pieces of any size.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Heard> {
        let mut heard = Vec::new();
        self.position += samples.len() as u64;
        self.recent.extend(samples);
        let keep = (LONGEST as usize + 5) * SAMPLE_RATE as usize;
        self.recent.drain(..self.recent.len().saturating_sub(keep));
        if let Some((spotter, stream)) = &self.wake {
            stream.accept_waveform(SAMPLE_RATE, samples);
            while spotter.is_ready(stream) {
                spotter.decode(stream);
                if spotter.get_result(stream).is_some_and(|r| !r.keyword.is_empty()) {
                    spotter.reset(stream);
                    heard.push(Heard::WakeWord { at: self.position });
                }
            }
        }
        self.unfiltered.extend_from_slice(samples);
        let whole = self.unfiltered.len() / WINDOW * WINDOW;
        let windows: Vec<f32> = self.unfiltered.drain(..whole).collect();
        let mut fed = self.position - self.unfiltered.len() as u64 - windows.len() as u64;
        for window in windows.chunks(WINDOW) {
            self.silence.accept_waveform(window);
            fed += window.len() as u64;
            self.take_sentences(&mut heard);
            match (self.silence.detected(), self.speaking_from) {
                (true, None) => self.speaking_from = Some(fed.saturating_sub(HEARD_AFTER).max(self.last_end)),
                (false, Some(_)) => self.speaking_from = None,
                _ => {}
            }
        }
        heard
    }

    /// What has been said so far of the sentence being said now, if someone is talking: to show its words before it
    /// ends. At most the last `longest` samples.
    pub fn so_far(&self, longest: usize) -> Option<Vec<f32>> {
        let from = self.speaking_from?.max(self.last_end).max(self.position.saturating_sub(longest as u64));
        let oldest = self.position - self.recent.len() as u64;
        let skip = from.saturating_sub(oldest) as usize;
        Some(self.recent.iter().skip(skip).copied().collect())
    }

    /// Whether someone is talking now, as the silence filter hears it: it goes quiet half a second after they stop.
    pub fn speaking(&self) -> bool {
        self.silence.detected()
    }

    /// The microphone stopped: whatever was being said ends here.
    pub fn finish(&mut self) -> Vec<Heard> {
        let mut heard = Vec::new();
        self.silence.accept_waveform(&std::mem::take(&mut self.unfiltered));
        self.silence.flush();
        self.take_sentences(&mut heard);
        self.speaking_from = None;
        heard
    }

    fn take_sentences(&mut self, heard: &mut Vec<Heard>) {
        while let Some(segment) = self.silence.front() {
            let spoken = u64::try_from(segment.start()).unwrap_or(0);
            // never back into the sentence before, or into sound that is gone
            let oldest = self.position - self.recent.len() as u64;
            let start = spoken.saturating_sub(LEAD_IN).max(self.last_end).max(oldest).min(spoken);
            let lead_in =
                self.recent.range((start.max(oldest) - oldest) as usize..(spoken.max(oldest) - oldest) as usize);
            let samples: Vec<f32> = lead_in.chain(segment.samples()).copied().collect();
            self.last_end = spoken + segment.samples().len() as u64;
            heard.push(Heard::Sentence { start, samples });
            self.silence.pop();
        }
    }
}

fn spotter(models: &Models, word: &str, eagerness: Eagerness) -> Result<(KeywordSpotter, OnlineStream), Error> {
    let tokens = models.keywords("tokens.txt")?;
    let pieces = Pieces::load(models.keywords("bpe.model")?.as_ref()).map_err(|_| Error::ModelRejected("wake word"))?;
    // spellings that sound the same, one keyword each: the model may know some of them far better
    let lines: Vec<String> = word
        .split('/')
        .map(|spelling| pieces.split(spelling).map(|p| p.join(" ")))
        .collect::<Option<_>>()
        .ok_or_else(|| Error::WakeWordUnsupported(word.to_string()))?;
    if std::env::var_os("WAKE_PIECES").is_some() {
        eprintln!("{lines:?}");
    }

    let mut config = KeywordSpotterConfig {
        keywords_buf: Some(lines.join("\n")),
        keywords_score: eagerness.boost,
        keywords_threshold: eagerness.threshold,
        ..Default::default()
    };
    let file = |part: &str| models.keywords(&format!("{part}-epoch-12-avg-2-chunk-16-left-64.int8.onnx"));
    config.model_config.transducer.encoder = Some(file("encoder")?);
    config.model_config.transducer.decoder = Some(file("decoder")?);
    config.model_config.transducer.joiner = Some(file("joiner")?);
    config.model_config.tokens = Some(tokens);
    config.model_config.num_threads = 1;
    let spotter = KeywordSpotter::create(&config).ok_or(Error::ModelRejected("wake word"))?;
    let stream = spotter.create_stream();
    Ok((spotter, stream))
}
