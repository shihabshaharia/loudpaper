// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Listening for the wake word, when it's turned on: the microphone stays open, the silence filter cuts what's said
//! into sentences, and the speech helper reads each one. Only a sentence that starts with the wake word, or one of
//! the few commands that need none, does anything.
//!
//! Reading the words works far better than sherpa's keyword spotter: with "Benji" that heard at best 31 of 72, and
//! woke 18 to 147 times an hour on a mix of ordinary and tricky sentences (mostly sentences with "Benjamin", and "Ben, G").
//! The speech model heard 133 of 144 and was fooled by 6 of 336 sentences, all of them "Ben, G is the next letter".

use crate::mic::Mic;
use std::collections::HashMap;
use voice_core::{
    Language, Millis,
    handsfree::{HandsFree, Reply, State},
    router::AppCatalog,
    session::{Problem, SAMPLE_RATE, TakeId},
    words::Word,
};
use voice_speech::{Heard, Listener, Models};

/// Its sentences' take ids, far from the dictations' own.
const FIRST_TAKE: TakeId = 1 << 48;

pub struct Wake {
    mic: Mic,
    listener: Listener,
    hands_free: HandsFree,
    wake_word: String,
    /// The app's clock when the microphone opened: the listener counts samples from then.
    opened: Millis,
    /// Sentences with the helper: when each started and ended.
    reading: HashMap<TakeId, (Millis, Millis)>,
    next_take: TakeId,
    /// The microphone chosen in Settings when it started, to start again when that changes.
    microphone: Option<String>,
    /// A dictation has the microphone.
    paused: bool,
    /// Whether the last sentence read was the wake word on its own.
    woke: bool,
    apps: AppCatalog,
    /// When the microphone last sent anything, even silence: one taken away (unplugged, AirPods put away) sends
    /// nothing at all.
    heard_at: std::time::Instant,
}

/// A microphone that's sent nothing for this long, 3 s, is gone.
const GONE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

pub enum Error {
    Microphone(Problem),
    Listener(voice_speech::Error),
    NoWakeWord,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Microphone(problem) => write!(f, "microphone: {problem:?}"),
            Self::Listener(error) => write!(f, "silence filter: {error}"),
            Self::NoWakeWord => write!(f, "the wake word is empty"),
        }
    }
}

impl Wake {
    pub fn start(
        models: &Models,
        wake_word: &str,
        words: Vec<Word>,
        apps: AppCatalog,
        now: Millis,
    ) -> Result<Self, Error> {
        let hands_free = HandsFree::new(wake_word, Language::ALL.to_vec(), words).ok_or(Error::NoWakeWord);
        let mut hands_free = hands_free?;
        hands_free.toggle();
        let listener = Listener::new(models, None).map_err(Error::Listener)?;
        let microphone = crate::settings::load().microphone;
        let mic = Mic::open().map_err(Error::Microphone)?;
        let wake_word = wake_word.to_string();
        Ok(Self {
            mic,
            listener,
            hands_free,
            wake_word,
            opened: now,
            reading: HashMap::new(),
            next_take: FIRST_TAKE,
            apps,
            microphone,
            paused: false,
            woke: false,
            heard_at: std::time::Instant::now(),
        })
    }

    pub fn microphone(&self) -> Option<&str> {
        self.microphone.as_deref()
    }

    /// Whether its microphone has gone: it sends nothing, not even silence.
    pub fn deaf(&self) -> bool {
        self.heard_at.elapsed() > GONE_AFTER
    }

    /// While a meeting goes on, only what's said with the wake word counts.
    pub fn only_by_name(&mut self, on: bool) {
        self.hands_free.only_by_name(on);
    }

    pub fn wake_word(&self) -> &str {
        &self.wake_word
    }

    /// Finished sentences to read, with their take ids. While `paused`, a dictation has the microphone: what's
    /// heard is let go.
    /// Sentences to read, each with whether it's a request: said just after the wake word, or carrying on a dictation
    /// it started. A request is read in the languages chosen; anything else in English, to look for the wake word.
    pub fn listen(&mut self, paused: bool) -> Vec<(TakeId, Vec<f32>, bool)> {
        let samples = self.mic.take();
        if !samples.is_empty() {
            self.heard_at = std::time::Instant::now();
        }
        if paused {
            // its clock stands still while a dictation has the microphone, so nothing said before counts after
            if !self.paused {
                self.paused = true;
                self.hands_free.wait();
                drop(self.listener.finish());
                // nor anything still being read: it would land in the middle of the dictation
                self.reading.clear();
            }
            return Vec::new();
        }
        self.paused = false;
        if samples.is_empty() {
            return Vec::new();
        }
        let mut sentences = Vec::new();
        for heard in self.listener.push(&samples) {
            if let Heard::Sentence { start, samples } = heard {
                let at = |sample: u64| self.opened + sample * 1_000 / SAMPLE_RATE as u64;
                let take = self.next_take;
                self.next_take += 1;
                self.reading.insert(take, (at(start), at(start + samples.len() as u64)));
                let request = matches!(
                    self.hands_free.state(),
                    State::Awake { until } | State::Dictating { until } if at(start) < until
                );
                sentences.push((take, samples, request));
            }
        }
        sentences
    }

    /// Whether the last sentence read was the wake word on its own, so it now waits for the request.
    pub fn just_woke(&self) -> bool {
        self.woke
    }

    /// Whether `take` is one of its sentences.
    pub fn owns(&self, take: TakeId) -> bool {
        self.reading.contains_key(&take)
    }

    /// A sentence the helper couldn't read: done with, and it woke nothing.
    pub fn misread(&mut self, take: TakeId) {
        self.woke = false;
        self.reading.remove(&take);
    }

    /// What to do about a sentence the helper read, if it was meant for the app.
    pub fn read(&mut self, take: TakeId, text: &str) -> Option<Reply> {
        self.woke = false;
        let (started, ended) = self.reading.remove(&take)?;
        let reply = self.hands_free.heard(text, started, ended, &self.apps);
        // a window this sentence opened, not one left over from before
        self.woke = matches!(self.hands_free.state(), State::Awake { until } if until > ended);
        reply
    }
}
