// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Speech to text, one sentence at a time.

use crate::{English, Error, Models, Parakeet, SAMPLE_RATE, cohere::Cohere, threads};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector,
};
use std::{
    collections::HashSet,
    fmt::Write,
    fs,
    sync::atomic::{AtomicU32, Ordering},
};

/// Longer recordings are read in pieces cut at pauses. The model's memory grows with what it reads at once: on one 107 s
/// dictation it peaked at 2.5 GB read whole and 1.56 GB in pieces of up to 40 s, with as many words right. Pieces of
/// 20 s got three more words wrong where they joined.
/// Threads for the live model: it reads beside the others.
const LIVE_THREADS: i32 = 2;
const PIECE: usize = 40 * SAMPLE_RATE as usize;
/// Only cut when it's this long, so most dictations are read whole, with all their context.
const CUT_FROM: usize = 45 * SAMPLE_RATE as usize;

/// How strongly hinted words are preferred. From 2 up, the model starts hearing them in silence, over and over.
const HINT_SCORE: f32 = 1.5;

enum Engine {
    Sherpa(OfflineRecognizer),
    Cohere(Box<Cohere>),
}

pub struct Transcriber {
    engine: Engine,
    speech: VoiceActivityDetector,
    /// Letters and signs the model can write.
    letters: HashSet<char>,
    /// Silence put before and after each piece, in samples.
    pad: usize,
    /// The longest piece read at once, in samples; longer recordings are cut at pauses.
    piece: usize,
}

impl Transcriber {
    /// For Bangla: no punctuation, takes no hints, and writes English words in Bangla letters. It read a clip in 0.28 s
    /// and held 426 MB in the language test, against 3.5 s and 2.3 GB for a Bangla Whisper, as accurate.
    ///
    /// Read whole, a long recording loses most of its words: on seven real Bangla dictations of 4–38 s, 120 words came
    /// out read whole and 222 in pieces of up to 12 s cut at pauses, with broken letters down from 9 to 2. Shorter
    /// pieces added little.
    pub fn bangla(models: &Models) -> Result<Self, Error> {
        Ok(Self::indic(models, models.bangla("model.int8.onnx")?, models.bangla("tokens.txt")?, 0)?.in_pieces_of(12.))
    }

    /// For Hindi: AI4Bharat's model of the same family as Bangla's, so the same holds: no punctuation, no hints, and
    /// English words in Devanagari.
    ///
    /// Words said right at the start or end of a recording come out cut short ("नई लाइन" as "न लान"), so it hears
    /// half a second of silence either side.
    pub fn hindi(models: &Models) -> Result<Self, Error> {
        Self::indic(models, models.hindi("model.int8.onnx")?, models.hindi("tokens.txt")?, SAMPLE_RATE as usize / 2)
    }

    /// For Hindi with English in it, read a second time: Srota-Conv, a Hinglish Qwen3-ASR, writes English words in
    /// English where the Hindi model writes them as they sound in Devanagari. It's less sure of Hindi than the Hindi
    /// model, so the app takes only its English. Read whole it takes a quarter of the recording's length on four
    /// threads; it loads in about 5 s and holds about 2.5 GB.
    ///
    /// It writes at most 1024 tokens of 4096 in all, so 25 s of speech isn't cut short; longer recordings go in pieces
    /// of up to 20 s.
    pub fn hinglish(models: &Models) -> Result<Self, Error> {
        let mut config = OfflineRecognizerConfig::default();
        let qwen = &mut config.model_config.qwen3_asr;
        qwen.conv_frontend = Some(models.hinglish("conv_frontend.onnx")?);
        qwen.encoder = Some(models.hinglish("encoder.int8.onnx")?);
        qwen.decoder = Some(models.hinglish("decoder.int8.onnx")?);
        let tokenizer = models.hinglish("tokenizer/tokenizer_config.json")?;
        qwen.tokenizer = Some(tokenizer.trim_end_matches("/tokenizer_config.json").to_string());
        qwen.max_new_tokens = 1024;
        qwen.max_total_len = 4096;
        config.model_config.num_threads = threads();
        let recognizer = OfflineRecognizer::create(&config).ok_or(Error::ModelRejected("speech"))?;
        Ok(Self {
            engine: Engine::Sherpa(recognizer),
            speech: silence_filter(models)?,
            letters: HashSet::new(),
            pad: 0,
            piece: PIECE,
        }
        .in_pieces_of(20.))
    }

    /// One of AI4Bharat's IndicConformers, exported as a NeMo CTC model.
    fn indic(models: &Models, model: String, tokens: String, pad: usize) -> Result<Self, Error> {
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.nemo_ctc.model = Some(model);
        config.model_config.tokens = Some(tokens);
        config.model_config.num_threads = threads();
        config.decoding_method = Some("greedy_search".into());
        let recognizer = OfflineRecognizer::create(&config).ok_or(Error::ModelRejected("speech"))?;
        // with no letters to spell them in, every hint is left out
        Ok(Self {
            engine: Engine::Sherpa(recognizer),
            speech: silence_filter(models)?,
            letters: HashSet::new(),
            pad,
            piece: PIECE,
        })
    }

    /// For English, by the model [`Models::english`] says.
    pub fn english(models: &Models) -> Result<Self, Error> {
        match models.english() {
            English::Cohere => Self::cohere(models),
            English::Parakeet => Self::parakeet(models, Parakeet::V2English),
        }
    }

    /// Cohere Transcribe 2.0 Nano. Against Parakeet v2 on the same clips it got as many words of read-aloud English wrong
    /// (3.6% and 3.9%) and fewer over noise (7.0% and 9.9%), in a third of the memory and half the time on a processor.
    pub fn cohere(models: &Models) -> Result<Self, Error> {
        Self::cohere_with(models, threads())
    }

    pub fn cohere_with(models: &Models, threads: i32) -> Result<Self, Error> {
        Ok(Self {
            engine: Engine::Cohere(Box::new(Cohere::load(&models.cohere()?, threads)?)),
            speech: silence_filter(models)?,
            letters: HashSet::new(),
            pad: 0,
            // it cuts long recordings at quiet moments by itself
            piece: usize::MAX,
        })
    }

    /// For English, by Parakeet.
    pub fn parakeet(models: &Models, which: Parakeet) -> Result<Self, Error> {
        Self::parakeet_with(models, which, threads(), true)
    }

    /// The small English model, quick and rough: for words shown while someone is still talking, read again and again
    /// as they go on. No hints; read with [`Self::read_with_sureness`].
    pub fn live(models: &Models) -> Result<Self, Error> {
        Self::parakeet_with(models, Parakeet::Small, LIVE_THREADS, false)
    }

    /// With `beam`, the search that takes hints; without, the quicker one.
    pub fn parakeet_with(models: &Models, which: Parakeet, threads: i32, beam: bool) -> Result<Self, Error> {
        let rejected = || Error::ModelRejected("speech");
        let tokens_file = models.parakeet(which, "tokens.txt")?;
        let tokens = fs::read_to_string(&tokens_file).map_err(|_| rejected())?;
        let tokens: Vec<&str> = tokens.lines().filter_map(|line| Some(line.rsplit_once(' ')?.0)).collect();

        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer.encoder = Some(models.parakeet(which, "encoder.int8.onnx")?);
        config.model_config.transducer.decoder = Some(models.parakeet(which, "decoder.int8.onnx")?);
        config.model_config.transducer.joiner = Some(models.parakeet(which, "joiner.int8.onnx")?);
        config.model_config.tokens = Some(tokens_file);
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = threads;
        // the only search that takes hints
        config.decoding_method = Some(if beam { "modified_beam_search" } else { "greedy_search" }.into());
        config.max_active_paths = 4;
        config.hotwords_score = HINT_SCORE;

        // It splits hints into the model's word pieces with a vocabulary file that Parakeet doesn't come with. The pieces
        // are its tokens, most common first, so their order does for the scores.
        static FILES: AtomicU32 = AtomicU32::new(0);
        let name = format!("voice-app-{}-{}.vocab", std::process::id(), FILES.fetch_add(1, Ordering::Relaxed));
        let vocab_file = std::env::temp_dir().join(name);
        let vocab = tokens.iter().enumerate().fold(String::new(), |mut vocab, (n, token)| {
            let _ = writeln!(vocab, "{token} -{n}");
            vocab
        });
        fs::write(&vocab_file, vocab).map_err(|_| rejected())?;
        config.model_config.modeling_unit = Some("bpe".into());
        config.model_config.bpe_vocab = vocab_file.to_str().map(String::from);
        let recognizer = OfflineRecognizer::create(&config);
        let _ = fs::remove_file(&vocab_file);

        let letters = tokens.iter().filter_map(|t| t.chars().next().filter(|c| t.len() == c.len_utf8())).collect();
        Ok(Self {
            engine: Engine::Sherpa(recognizer.ok_or_else(rejected)?),
            speech: silence_filter(models)?,
            letters,
            pad: 0,
            piece: PIECE,
        })
    }

    /// Reads recordings longer than `seconds` in pieces cut at pauses, none longer unless there's no pause.
    pub fn in_pieces_of(mut self, seconds: f32) -> Self {
        self.piece = (seconds * SAMPLE_RATE as f32) as usize;
        self
    }

    /// Where someone is talking, as sample ranges. Empty when nobody is.
    pub fn speech(&self, samples: &[f32]) -> Vec<(usize, usize)> {
        self.speech.reset();
        self.speech.clear();
        let mut spans = Vec::new();
        let mut take = |speech: &VoiceActivityDetector| {
            while let Some(segment) = speech.front() {
                let start = usize::try_from(segment.start()).unwrap_or(0);
                spans.push((start, start + segment.samples().len()));
                speech.pop();
            }
        };
        // in the filter's own window size: fed a second at a time, it ends stretches of speech at far fewer pauses
        for window in samples.chunks(512) {
            self.speech.accept_waveform(window);
            take(&self.speech);
        }
        self.speech.flush();
        take(&self.speech);
        spans
    }

    /// Empty when nothing was said. `hints` are names and words to listen for, spelled as they should come out.
    pub fn read(&self, samples: &[f32], hints: &[String]) -> String {
        let speech = self.speech(samples);
        // given a moment of silence, the model writes "Yeah." or "Okay."
        if speech.is_empty() {
            return String::new();
        }
        if let Engine::Cohere(cohere) = &self.engine {
            return cohere.read(samples, hints).0;
        }
        // one hint it can't spell and the engine drops them all; a slash separates them
        let can_spell = |hint: &&String| hint.chars().all(|c| c == ' ' || (c != '/' && self.letters.contains(&c)));
        let hints: Vec<&str> = hints.iter().filter(can_spell).map(String::as_str).collect();
        let hints = hints.join("/");
        let pieces = pieces(samples.len(), &speech, self.piece)
            .into_iter()
            .map(|(from, to)| self.read_piece(&samples[from..to], &hints));
        pieces.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
    }

    /// What the model heard in `samples`, read at once, and how sure it was: the mean log chance of its tokens. `None`
    /// when it wrote nothing, or its kind of model doesn't say.
    pub fn read_with_sureness(&self, samples: &[f32]) -> (String, Option<f32>) {
        if samples.len() < LEAST {
            return (String::new(), None);
        }
        let recognizer = match &self.engine {
            Engine::Sherpa(recognizer) => recognizer,
            Engine::Cohere(cohere) => return cohere.read(samples, &[]),
        };
        let stream = recognizer.create_stream();
        stream.accept_waveform(SAMPLE_RATE, samples);
        recognizer.decode(&stream);
        let Some(result) = stream.get_result() else { return (String::new(), None) };
        let logs = &result.ys_log_probs;
        let sure = (!logs.is_empty()).then(|| logs.iter().sum::<f32>() / logs.len() as f32);
        (result.text.trim().to_string(), sure)
    }

    fn read_piece(&self, samples: &[f32], hints: &str) -> String {
        if samples.len() < LEAST {
            return String::new();
        }
        let recognizer = match &self.engine {
            Engine::Sherpa(recognizer) => recognizer,
            Engine::Cohere(cohere) => return cohere.read(samples, &[]).0,
        };
        let stream =
            if hints.is_empty() { recognizer.create_stream() } else { recognizer.create_stream_with_hotwords(hints) };
        if self.pad > 0 {
            let silence = vec![0.0; self.pad];
            stream.accept_waveform(SAMPLE_RATE, &[&silence[..], samples, &silence[..]].concat());
        } else {
            stream.accept_waveform(SAMPLE_RATE, samples);
        }
        recognizer.decode(&stream);
        stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default()
    }
}

/// Fewer samples than this and the models write nothing worth having; Whisper crashes on under 80.
pub(crate) const LEAST: usize = SAMPLE_RATE as usize / 10;

/// The shortest last piece of a long recording, half a second: shorter, it joins the one before.
const TAIL: usize = SAMPLE_RATE as usize / 2;

/// Tells a quiet word from none at all, and finds the pauses to cut long recordings at.
fn silence_filter(models: &Models) -> Result<VoiceActivityDetector, Error> {
    let speech = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: Some(models.silence()?),
            // only here to tell a quiet word from none at all, so it's easily convinced
            threshold: 0.3,
            min_silence_duration: 0.2,
            min_speech_duration: 0.1,
            window_size: 512,
            max_speech_duration: 30.0,
        },
        sample_rate: SAMPLE_RATE,
        num_threads: 1,
        ..Default::default()
    };
    VoiceActivityDetector::create(&speech, 60.0).ok_or(Error::ModelRejected("silence"))
}

/// Where to cut a recording of `len` samples with speech at `speech`: in the middle of pauses, each piece at most
/// `piece` long unless someone talks that long without a break. At the usual [`PIECE`], only from [`CUT_FROM`].
fn pieces(len: usize, speech: &[(usize, usize)], piece: usize) -> Vec<(usize, usize)> {
    let cut_from = if piece == PIECE { CUT_FROM } else { piece };
    if len <= cut_from {
        return vec![(0, len)];
    }
    let pauses: Vec<usize> = speech.windows(2).map(|pair| (pair[0].1 + pair[1].0) / 2).collect();
    let mut pieces = Vec::new();
    let mut from = 0;
    while len - from > piece {
        let to = pauses.iter().copied().rfind(|&cut| cut > from && cut <= from + piece).unwrap_or(from + piece);
        pieces.push((from, to));
        from = to;
    }
    // a tail too short to hold a word goes with the piece before it: alone, the model makes up a letter or crashes
    match pieces.last_mut() {
        Some(last) if len - from < TAIL => last.1 = len,
        _ => pieces.push((from, len)),
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: usize = SAMPLE_RATE as usize;

    #[test]
    fn a_tail_too_short_for_a_word_joins_the_piece_before() {
        // 24 s with no pause: cut at 20 s by force, then 4 s, then 2 samples
        let len = 2 * PIECE + 2;
        let cut = pieces(len, &[(0, len)], PIECE);
        assert_eq!(cut.last().unwrap().1, len);
        assert!(cut.iter().all(|(from, to)| to - from >= TAIL), "{cut:?}");
    }

    #[test]
    fn most_dictations_are_read_whole() {
        assert_eq!(pieces(44 * S, &[(0, S), (5 * S, 40 * S)], PIECE), [(0, 44 * S)]);
    }

    #[test]
    fn a_long_one_is_cut_in_pauses() {
        let speech = [(0, 19 * S), (20 * S, 37 * S), (41 * S, 58 * S), (59 * S, 77 * S)];
        assert_eq!(pieces(78 * S, &speech, PIECE), [(0, 39 * S), (39 * S, 78 * S)]);
    }

    #[test]
    fn short_pieces_cut_from_their_own_length() {
        let speech = [(0, 5 * S), (6 * S, 11 * S), (12 * S, 20 * S)];
        assert_eq!(pieces(12 * S, &speech, 12 * S), [(0, 12 * S)]);
        assert_eq!(pieces(20 * S, &speech, 12 * S), [(0, 11 * S + S / 2), (11 * S + S / 2, 20 * S)]);
    }

    #[test]
    fn talking_without_a_break_is_cut_anyway() {
        assert_eq!(pieces(90 * S, &[(0, 90 * S)], PIECE), [(0, 40 * S), (40 * S, 80 * S), (80 * S, 90 * S)]);
    }
}
