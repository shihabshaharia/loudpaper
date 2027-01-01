// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/dictation/session.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Changed: Rust, effects returned instead of callbacks, time passed in, and no start-sound removal (there is no start
// sound yet). Yogurt told a password field by that sound; here the caller says so when the take starts.

//! One push-to-talk dictation from key press to typed text.

use crate::{
    Language, Millis,
    clean::clean_spoken,
    router::{AppCatalog, Command, dictation},
    words::{Word, spell_words},
};

pub const SAMPLE_RATE: usize = 16_000;
/// Held at least this long, the shortcut is push to talk: letting go types it. Shorter is a tap: press again to finish.
pub const HOLD_MS: Millis = 400;
/// Two escapes this close throw a dictation away. One alone is just a key for the app underneath.
const ESCAPE_TWICE_MS: Millis = 800;
/// A take still being read when the next one starts is typed if its words come this soon after that press.
const QUICK_MS: Millis = 2_000;
/// How long a problem stays on the pill.
const NOTE_MS: Millis = 8_500;
/// How long the words can still be pasted by hand: the pill says so, unless they're seen to arrive. Long enough to read
/// it, click a text box and press ⌘V.
pub const PASTED_MS: Millis = 5_000;
/// How long the pill says a command was done.
pub const DONE_MS: Millis = 2_700;
/// How long the pill says the words are on the clipboard.
const COPIED_MS: Millis = 4_000;
/// How long the pill says it heard no words.
const HEARD_NOTHING_MS: Millis = 3_000;
/// How long a dictation they threw away can be brought back.
const UNDO_MS: Millis = 4_000;
/// How long the pill shows a word it learned, which can be taken back.
const LEARNED_MS: Millis = 6_000;
/// How long it asks how a dictation went, and what went wrong with it.
const ASKED_MS: Millis = 7_000;
const WHAT_MS: Millis = 20_000;
const THANKS_MS: Millis = 1_600;
/// The longest a take runs: ten minutes.
const MAX_SAMPLES: usize = 10 * 60 * SAMPLE_RATE;
/// A dictation still not read this long after it ended, 30 s plus twice its length, isn't waited for.
const GIVE_UP_MS: Millis = 30_000;
/// Under 0.3 s, the shortcut was pressed twice by mistake: nothing to read.
const TOO_SHORT: usize = SAMPLE_RATE * 3 / 10;

pub type TakeId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    MicrophoneBlocked,
    MicrophoneDevice,
    /// Another app keeps it to itself.
    MicrophoneTaken,
    /// The laptop is closed, which shuts off its own microphone.
    LidClosed,
    ModelMissing,
    ReadFailed,
    PasteFailed,
    /// Too little room to keep a meeting's sound: its notes go on.
    DiskFull,
    /// A meeting's notes can't be written to the disk.
    NotesNotSaved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Hidden,
    Listening,
    Finishing,
    /// Paste was pressed. The Mac doesn't say whether it arrived, so the pill always says where the words are.
    Pasted,
    /// The app may not press paste yet: the words are on the clipboard.
    Copied,
    /// A word they corrected went onto their list.
    Learned,
    /// A spoken command was done.
    Done,
    /// Hands-free: the wake word was heard on its own, and the request comes next.
    Awake,
    /// The take was read, but no words came out of it, so nothing was typed.
    HeardNothing,
    /// They threw it away, and can have it back for a moment.
    Cancelled,
    /// How was that dictation? With a thumb up and one down.
    HowWasIt,
    /// It wasn't good: what went wrong?
    WhatWentWrong,
    /// Thanks for saying so.
    Thanks,
    Error(Problem),
}

/// How the words reached the app in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Pasted,
    Copied,
    /// The field was a password field, so nothing was put there.
    Secure,
    /// Only a command, and it was done.
    Done,
    Failed,
}

/// Work for the caller, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Show(View),
    StartListening,
    StopListening,
    /// Read this 16 kHz mono recording, then call [`Session::read_done`]. Silence reads as empty text.
    Read {
        take: TakeId,
        samples: Vec<f32>,
    },
    /// Put this into the app in front, then do `then`, then call [`Session::delivered`]. `text` is empty when the
    /// dictation was only a command.
    Deliver {
        take: TakeId,
        text: String,
        then: Option<Command>,
    },
    /// Keep in the recent list.
    Save {
        text: String,
        ms: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    ModelMissing,
    Failed,
}

#[derive(Debug)]
struct Take {
    id: TakeId,
    samples: Vec<f32>,
    /// Length once finished; `samples` has been handed over by then.
    ms: u64,
    finishing: bool,
    escape_at: Option<Millis>,
    /// When the next take started while this one was still being read.
    replaced_at: Option<Millis>,
    /// It started in a password field, so it is never kept.
    secure: bool,
    text: String,
    /// When to stop waiting for it to be read: a helper that hangs mustn't leave the pill on "Finishing" for good.
    give_up_at: Option<Millis>,
}

#[derive(Debug)]
pub struct Session {
    language: Language,
    /// With more than one, each dictation is read in whichever of these it sounds like.
    languages: Vec<Language>,
    /// Apps that "open …" can open.
    apps: AppCatalog,
    words: Vec<Word>,
    current: Option<Take>,
    /// Takes still being read or typed after the next one started.
    replaced: Vec<Take>,
    /// Thrown away a moment ago, in case they want it back.
    cancelled: Option<Take>,
    next_id: TakeId,
    holding: bool,
    pressed_at: Millis,
    /// When any take's words last started going into the app.
    typed_at: Option<Millis>,
    note_until: Option<Millis>,
}

impl Session {
    pub fn new(language: Language, words: Vec<Word>) -> Self {
        Self {
            language,
            languages: vec![language],
            apps: AppCatalog::default(),
            words,
            current: None,
            replaced: Vec::new(),
            cancelled: None,
            next_id: 0,
            holding: false,
            pressed_at: 0,
            typed_at: None,
            note_until: None,
        }
    }

    /// The person's own words, spelled their way from the next text on.
    pub fn set_apps(&mut self, apps: AppCatalog) {
        self.apps = apps;
    }

    pub fn language(&self) -> Language {
        self.language
    }

    /// The language of the next dictation on.
    pub fn set_language(&mut self, language: Language) {
        self.set_languages(&[language]);
    }

    /// From the next dictation on, read each in whichever of these it sounds like. The first is the one to clean
    /// words in when the reader doesn't say.
    pub fn set_languages(&mut self, languages: &[Language]) {
        if let Some(first) = languages.first() {
            self.language = *first;
            self.languages = languages.to_vec();
        }
    }

    /// The languages the next recording may be in: one, or several to tell apart.
    pub fn reading(&self) -> &[Language] {
        &self.languages
    }

    pub fn set_words(&mut self, words: Vec<Word>) {
        self.words = words;
    }

    pub fn words(&self) -> &[Word] {
        &self.words
    }

    pub fn is_listening(&self) -> bool {
        self.current.as_ref().is_some_and(|t| !t.finishing)
    }

    /// The dictation begun last, until its words are delivered.
    pub fn current_take(&self) -> Option<TakeId> {
        self.current.as_ref().map(|take| take.id)
    }

    /// Whether this dictation still waits to be delivered: it wasn't cancelled.
    pub fn waits(&self, id: TakeId) -> bool {
        self.current.iter().chain(&self.replaced).any(|take| take.id == id)
    }

    /// Whether it was said into a password field.
    pub fn is_secure(&self, id: TakeId) -> bool {
        self.current.iter().chain(&self.replaced).any(|take| take.id == id && take.secure)
    }

    /// Its words were tidied before they're delivered: these are the ones kept.
    pub fn tidied(&mut self, id: TakeId, text: &str) {
        if let Some(take) = self.current.iter_mut().chain(&mut self.replaced).find(|take| take.id == id) {
            take.text = text.into();
        }
    }

    /// Whether the shortcut is down, as far as this knows.
    pub fn is_holding(&self) -> bool {
        self.holding
    }

    /// What's been said of the dictation going on.
    pub fn so_far(&self) -> &[f32] {
        self.current.as_ref().filter(|t| !t.finishing).map_or(&[], |t| &t.samples)
    }

    /// The shortcut went down: start, or finish the one going. Keys repeat while held; those presses don't count.
    pub fn press(&mut self, now: Millis, secure_field: bool) -> Vec<Effect> {
        if self.holding {
            return Vec::new();
        }
        self.holding = true;
        if self.is_listening() {
            return self.finish();
        }
        if let Some(mut take) = self.current.take() {
            take.replaced_at = Some(now);
            self.replaced.push(take);
        }
        self.pressed_at = now;
        self.note_until = None;
        self.cancelled = None;
        self.current = Some(Take {
            id: self.next_id,
            samples: Vec::new(),
            ms: 0,
            finishing: false,
            escape_at: None,
            replaced_at: None,
            secure: secure_field,
            text: String::new(),
            give_up_at: None,
        });
        self.next_id += 1;
        vec![Effect::Show(View::Listening), Effect::StartListening]
    }

    /// The shortcut came up: after a hold, that's the end of the dictation.
    pub fn release(&mut self, now: Millis) -> Vec<Effect> {
        self.holding = false;
        if self.is_listening() && now.saturating_sub(self.pressed_at) >= HOLD_MS {
            return self.finish();
        }
        Vec::new()
    }

    /// Hands-free ended: finish whatever was said, however short.
    pub fn stop(&mut self) -> Vec<Effect> {
        self.holding = false;
        if self.is_listening() { self.finish() } else { Vec::new() }
    }

    /// 16 kHz mono samples from the microphone.
    pub fn audio(&mut self, samples: &[f32]) -> Vec<Effect> {
        let Some(take) = self.current.as_mut().filter(|t| !t.finishing) else { return Vec::new() };
        take.samples.extend_from_slice(samples);
        // a tap that's never finished ends by itself: the mic doesn't stay open for good, and the next press starts one
        if take.samples.len() > MAX_SAMPLES {
            self.holding = false;
            self.finish()
        } else {
            Vec::new()
        }
    }

    pub fn escape(&mut self, now: Millis) -> Vec<Effect> {
        let Some(take) = self.current.as_mut() else { return Vec::new() };
        if take.escape_at.is_some_and(|at| now.saturating_sub(at) < ESCAPE_TWICE_MS) {
            // let go of and being read: nothing to bring back, but it's not typed, as the pill's Cancel does
            return if take.finishing { self.cancel() } else { self.throw_away(now) };
        }
        take.escape_at = Some(now);
        Vec::new()
    }

    /// They don't want this dictation. It can be brought back for a moment, unless it's for a password field.
    pub fn throw_away(&mut self, now: Millis) -> Vec<Effect> {
        let Some(take) = self.current.take_if(|t| !t.finishing && !t.secure && t.samples.len() >= TOO_SHORT) else {
            return self.cancel();
        };
        self.holding = false;
        self.cancelled = Some(take);
        self.note_until = Some(now + UNDO_MS);
        vec![Effect::StopListening, Effect::Show(View::Cancelled)]
    }

    /// Brings back the dictation just thrown away, and reads it.
    pub fn undo(&mut self) -> Vec<Effect> {
        if self.current.is_some() {
            return Vec::new();
        }
        let Some(mut take) = self.cancelled.take() else { return Vec::new() };
        // its pieces read so far were let go: it starts afresh
        take.id = self.next_id;
        self.next_id += 1;
        self.current = Some(take);
        self.note_until = None;
        self.finish()
    }

    /// Reads a dictation that was cut off when the app closed, all of it, as if it had just been said. Not while there's
    /// another.
    pub fn recover(&mut self, samples: Vec<f32>) -> Vec<Effect> {
        if self.current.is_some() {
            return Vec::new();
        }
        self.cancelled = None;
        self.note_until = None;
        self.current = Some(Take {
            id: self.next_id,
            samples,
            ms: 0,
            finishing: false,
            escape_at: None,
            replaced_at: None,
            secure: false,
            text: String::new(),
            give_up_at: None,
        });
        self.next_id += 1;
        self.finish()
    }

    /// Ends the current dictation without a word: a slip of the key, part of a shortcut, or nothing said.
    pub fn cancel(&mut self) -> Vec<Effect> {
        let mut effects = self.end();
        self.note_until = None;
        self.cancelled = None;
        effects.push(Effect::Show(View::Hidden));
        effects
    }

    /// The microphone couldn't be opened.
    pub fn microphone_failed(&mut self, problem: Problem, now: Millis) -> Vec<Effect> {
        if !self.is_listening() {
            return Vec::new();
        }
        self.end_with(problem, now)
    }

    pub fn read_done(&mut self, id: TakeId, result: Result<String, ReadError>, now: Millis) -> Vec<Effect> {
        self.read_done_in(id, result, self.language, now)
    }

    /// As [`Self::read_done`], for words read in `language`, which may not be the chosen one when it was told apart.
    pub fn read_done_in(
        &mut self,
        id: TakeId,
        result: Result<String, ReadError>,
        language: Language,
        now: Millis,
    ) -> Vec<Effect> {
        let is_current = self.current.as_ref().is_some_and(|t| t.id == id);
        if !is_current && !self.replaced.iter().any(|t| t.id == id) {
            return Vec::new(); // cancelled meanwhile
        }
        let (text, then) = match result {
            Ok(raw) => {
                dictation(&spell_words(&clean_spoken(raw.trim(), language), &self.words), &[language], &self.apps)
            }
            Err(error) if is_current => {
                let problem = match error {
                    ReadError::ModelMissing => Problem::ModelMissing,
                    ReadError::Failed => Problem::ReadFailed,
                };
                return self.end_with(problem, now);
            }
            Err(_) => (String::new(), None),
        };
        if is_current {
            if text.is_empty() && then.is_none() {
                // said, so a take that types nothing doesn't look like one that went missing
                let mut effects = self.end();
                self.note_until = Some(now + HEARD_NOTHING_MS);
                effects.push(Effect::Show(View::HeardNothing));
                return effects;
            }
        } else {
            // The next take started while this one was read. Typed only if it came quickly and ahead of any newer
            // words; otherwise kept in the recent list, so nothing lands after the person has moved on.
            let Some(at) = self.replaced.iter().position(|t| t.id == id) else { return Vec::new() };
            let replaced_at = self.replaced[at].replaced_at.unwrap_or(now);
            let late =
                now.saturating_sub(replaced_at) > QUICK_MS || self.typed_at.is_some_and(|typed| typed >= replaced_at);
            // a late command is never done: the person has moved on
            if text.is_empty() || late {
                let take = self.replaced.remove(at);
                let keep = !text.is_empty() && !take.secure;
                return if keep { vec![Effect::Save { text, ms: take.ms }] } else { Vec::new() };
            }
        }
        self.typed_at = Some(now);
        if let Some(take) = self.current.iter_mut().chain(&mut self.replaced).find(|t| t.id == id) {
            take.text.clone_from(&text);
        }
        vec![Effect::Deliver { take: id, text, then }]
    }

    pub fn delivered(&mut self, id: TakeId, how: Delivery, now: Millis) -> Vec<Effect> {
        let mut effects = Vec::new();
        let take = if self.current.as_ref().is_some_and(|t| t.id == id) {
            let take = self.current.take();
            let (view, note) = match how {
                Delivery::Failed => (View::Error(Problem::PasteFailed), Some(NOTE_MS)),
                Delivery::Copied => (View::Copied, Some(COPIED_MS)),
                Delivery::Pasted => (View::Pasted, Some(PASTED_MS)),
                Delivery::Secure => (View::Hidden, None),
                Delivery::Done => (View::Done, Some(DONE_MS)),
            };
            self.note_until = note.map(|ms| now + ms);
            effects.push(Effect::Show(view));
            take
        } else {
            // a newer take has the pill now
            self.replaced.iter().position(|t| t.id == id).map(|at| self.replaced.remove(at))
        };
        // kept after delivery, so words meant for a password field are never in the list; kept when delivery failed, so
        // they can be copied again from there
        if let Some(take) = take.filter(|t| how != Delivery::Secure && !t.secure && !t.text.is_empty()) {
            effects.push(Effect::Save { text: take.text, ms: take.ms });
        }
        effects
    }

    /// A correction went onto the list of words. Says so, unless the pill is busy with something else.
    pub fn learned(&mut self, now: Millis) -> Vec<Effect> {
        if self.current.is_some() || self.note_until.is_some() {
            return Vec::new();
        }
        self.note_until = Some(now + LEARNED_MS);
        vec![Effect::Show(View::Learned)]
    }

    /// Asks how the last dictation went. Not while the pill has anything else to say.
    pub fn ask_how(&mut self, now: Millis) -> Vec<Effect> {
        if self.current.is_some() || self.note_until.is_some() {
            return Vec::new();
        }
        self.note_until = Some(now + ASKED_MS);
        vec![Effect::Show(View::HowWasIt)]
    }

    /// They said how it went. Nothing, if they've begun another since.
    pub fn told_how(&mut self, good: bool, now: Millis) -> Vec<Effect> {
        if self.current.is_some() {
            return Vec::new();
        }
        let (view, ms) = if good { (View::Thanks, THANKS_MS) } else { (View::WhatWentWrong, WHAT_MS) };
        self.note_until = Some(now + ms);
        vec![Effect::Show(view)]
    }

    /// An earlier dictation was put on the clipboard again.
    pub fn copied(&mut self, now: Millis) -> Vec<Effect> {
        if self.current.is_some() {
            return Vec::new();
        }
        self.note_until = Some(now + COPIED_MS);
        vec![Effect::Show(View::Copied)]
    }

    /// What's on the pill is being looked at or used: it stays until then at least.
    pub fn hold_note(&mut self, until: Millis) {
        self.note_until = self.note_until.map(|at| at.max(until));
    }

    /// Takes a note off the pill now. Does nothing while a dictation has the pill.
    pub fn dismiss(&mut self) -> Vec<Effect> {
        if self.current.is_some() || self.note_until.take().is_none() {
            return Vec::new();
        }
        self.cancelled = None;
        vec![Effect::Show(View::Hidden)]
    }

    /// Call now and then: takes a problem off the pill once it has been up long enough.
    pub fn tick(&mut self, now: Millis) -> Vec<Effect> {
        if let Some(take) = self.current.as_mut().filter(|t| t.finishing) {
            match take.give_up_at {
                // half a minute, and twice as long as it took to say
                None => take.give_up_at = Some(now + GIVE_UP_MS + 2 * take.ms),
                Some(at) if now >= at => return self.end_with(Problem::ReadFailed, now),
                Some(_) => {}
            }
        }
        if self.note_until.is_some_and(|until| now >= until) {
            self.note_until = None;
            self.cancelled = None;
            return vec![Effect::Show(View::Hidden)];
        }
        Vec::new()
    }

    fn finish(&mut self) -> Vec<Effect> {
        let Some(take) = self.current.as_mut() else { return Vec::new() };
        if take.samples.len() < TOO_SHORT {
            return self.cancel();
        }
        take.finishing = true;
        take.ms = (take.samples.len() * 1000 / SAMPLE_RATE) as u64;
        let (take, samples) = (take.id, std::mem::take(&mut take.samples));
        vec![Effect::StopListening, Effect::Show(View::Finishing), Effect::Read { take, samples }]
    }

    fn end(&mut self) -> Vec<Effect> {
        self.holding = false;
        match self.current.take() {
            Some(take) if !take.finishing => vec![Effect::StopListening],
            _ => Vec::new(),
        }
    }

    fn end_with(&mut self, problem: Problem, now: Millis) -> Vec<Effect> {
        let mut effects = self.end();
        self.note_until = Some(now + NOTE_MS);
        effects.push(Effect::Show(View::Error(problem)));
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{router::Edit, words::parse_words};

    fn session() -> Session {
        Session::new(Language::English, parse_words("Frigade"))
    }
    fn seconds(s: usize) -> Vec<f32> {
        vec![0.1; SAMPLE_RATE * s]
    }
    fn read_take(effects: &[Effect]) -> Option<(TakeId, usize)> {
        effects.iter().find_map(|e| match e {
            Effect::Read { take, samples } => Some((*take, samples.len())),
            _ => None,
        })
    }
    /// Taps, talks for two seconds and taps again. Returns the take being read.
    fn tap_take(s: &mut Session, at: Millis) -> TakeId {
        s.press(at, false);
        s.release(at + 50);
        s.audio(&seconds(2));
        let effects = s.press(at + 2_000, false);
        s.release(at + 2_050);
        read_take(&effects).expect("a read").0
    }

    #[test]
    fn a_dictation_at_its_longest_ends_and_the_next_press_starts_one() {
        let mut s = session();
        s.press(0, false);
        s.release(50);
        let effects = s.audio(&vec![0.1; MAX_SAMPLES + 1]);
        assert!(read_take(&effects).is_some(), "it ended by itself");
        assert_eq!(s.press(700_000, false)[..1], [Effect::Show(View::Listening)], "not taken for a key held");
    }

    #[test]
    fn escape_twice_while_it_is_read_types_nothing() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        s.escape(2_100);
        assert_eq!(s.escape(2_300), [Effect::Show(View::Hidden)]);
        assert_eq!(s.read_done(take, Ok("Oops.".into()), 2_500), [], "cancelled meanwhile");
    }

    #[test]
    fn a_dictation_never_read_is_given_up_on() {
        let mut s = session();
        tap_take(&mut s, 0);
        assert_eq!(s.tick(2_100), []);
        let at = 2_100 + GIVE_UP_MS + 2 * 2_000;
        assert_eq!(s.tick(at - 1), []);
        assert_eq!(s.tick(at), [Effect::Show(View::Error(Problem::ReadFailed))]);
        assert_eq!(s.press(at + 100, false)[..1], [Effect::Show(View::Listening)]);
    }

    #[test]
    fn a_tap_starts_and_the_next_tap_types() {
        let mut s = session();
        assert_eq!(s.press(0, false), [Effect::Show(View::Listening), Effect::StartListening]);
        assert_eq!(s.release(100), []);
        s.audio(&seconds(2));
        s.audio(&seconds(1));
        let effects = s.press(3_000, false);
        assert_eq!(effects[..2], [Effect::StopListening, Effect::Show(View::Finishing)]);
        assert_eq!(read_take(&effects), Some((0, 3 * SAMPLE_RATE)));

        let text = "Send the report to Frigade.".to_string();
        let read = s.read_done(0, Ok(" Um, send the uh the report to frigade. ".into()), 3_200);
        assert_eq!(read, [Effect::Deliver { take: 0, text: text.clone(), then: None }]);
        assert_eq!(
            s.delivered(0, Delivery::Pasted, 3_250),
            [Effect::Show(View::Pasted), Effect::Save { text, ms: 3_000 }]
        );
        assert_eq!(s.tick(3_250 + PASTED_MS - 1), []);
        assert_eq!(s.tick(3_250 + PASTED_MS), [Effect::Show(View::Hidden)]);
    }

    #[test]
    fn a_spoken_command_types_nothing_and_isnt_kept() {
        let mut s = session();
        s.press(0, false);
        s.audio(&seconds(1));
        let (take, _) = read_take(&s.release(HOLD_MS)).unwrap();
        let effects = s.read_done(take, Ok("Undo.".into()), 1_500);
        assert_eq!(effects, [Effect::Deliver { take, text: String::new(), then: Some(Command::Edit(Edit::Undo)) }]);
        assert_eq!(s.delivered(take, Delivery::Done, 1_600), [Effect::Show(View::Done)], "nothing for the recent list");
    }

    #[test]
    fn words_told_apart_are_cleaned_in_their_own_language() {
        let mut s = session();
        s.set_languages(&[Language::English, Language::Bangla]);
        assert_eq!(s.reading(), [Language::English, Language::Bangla]);
        let take = tap_take(&mut s, 0);
        // a Bangla command, though English is the chosen language
        let effects = s.read_done_in(take, Ok("আনডু".into()), Language::Bangla, 2_100);
        assert_eq!(effects, [Effect::Deliver { take, text: String::new(), then: Some(Command::Edit(Edit::Undo)) }]);
        s.set_language(Language::Hindi);
        assert_eq!(s.reading(), [Language::Hindi]);
    }

    #[test]
    fn its_only_sent_when_they_say_so() {
        let ends = |said: &str| {
            let mut s = session();
            s.press(0, false);
            s.audio(&seconds(2));
            let (take, _) = read_take(&s.stop()).expect("read");
            s.read_done(take, Ok(said.into()), 3_000)
        };
        let then = |then| vec![Effect::Deliver { take: 0, text: String::new(), then: Some(then) }];
        assert_eq!(ends("Send it."), then(Command::Send));
        let typed = ends("see you at five");
        assert!(matches!(&typed[..], [Effect::Deliver { then: None, .. }]), "{typed:?}");
    }

    #[test]
    fn a_dictation_that_could_not_be_read_sends_nothing() {
        let mut s = session();
        s.press(0, false);
        s.audio(&seconds(2));
        let (take, _) = read_take(&s.stop()).expect("read");
        let effects = s.read_done(take, Err(ReadError::Failed), 3_000);
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Deliver { .. })), "{effects:?}");
    }

    #[test]
    fn hands_free_stops_however_soon() {
        let mut s = Session::new(Language::English, Vec::new());
        s.press(0, false);
        s.audio(&seconds(1));
        assert!(read_take(&s.stop()).is_some(), "even right after starting");
        assert_eq!(s.stop(), [], "nothing left to stop");
    }

    #[test]
    fn holding_makes_it_push_to_talk() {
        let mut s = session();
        s.press(0, false);
        assert_eq!(s.press(100, false), [], "key repeat");
        s.audio(&seconds(2));
        assert!(read_take(&s.release(HOLD_MS)).is_some());
    }

    #[test]
    fn a_slip_of_the_key_reads_nothing() {
        let mut s = session();
        s.press(0, false);
        s.release(50);
        s.audio(&[0.1; 1_000]);
        assert_eq!(s.press(120, false), [Effect::StopListening, Effect::Show(View::Hidden)]);
    }

    #[test]
    fn silence_types_nothing() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        assert_eq!(s.read_done(take, Ok("  ".into()), 2_100), [Effect::Show(View::HeardNothing)]);
        assert_eq!(s.tick(2_100 + HEARD_NOTHING_MS - 1), []);
        assert_eq!(s.tick(2_100 + HEARD_NOTHING_MS), [Effect::Show(View::Hidden)]);
        assert_eq!(s.delivered(take, Delivery::Pasted, 2_200), [], "nothing left to type or keep");
    }

    #[test]
    fn ends_by_itself_after_ten_minutes() {
        let mut s = session();
        s.press(0, false);
        s.release(50);
        for _ in 0..600 {
            assert_eq!(s.audio(&seconds(1)), []);
        }
        assert!(read_take(&s.audio(&seconds(1))).is_some());
    }

    #[test]
    fn two_quick_escapes_throw_it_away() {
        let mut s = session();
        s.press(0, false);
        s.release(50);
        assert_eq!(s.escape(1_000), []);
        assert_eq!(s.escape(2_000), [], "too far apart");
        assert_eq!(s.escape(2_500), [Effect::StopListening, Effect::Show(View::Hidden)], "nothing said to bring back");
        assert!(!s.is_listening());
    }

    #[test]
    fn thrown_away_by_mistake_it_comes_back() {
        let mut s = session();
        s.press(0, false);
        s.release(50);
        s.audio(&seconds(2));
        assert_eq!(s.throw_away(2_000), [Effect::StopListening, Effect::Show(View::Cancelled)]);
        let effects = s.undo();
        let (take, samples) = read_take(&effects).expect("a read");
        assert_eq!((take, samples), (1, 2 * SAMPLE_RATE), "all of it, as a new take");
        let typed = Effect::Deliver { take, text: "Hello there.".into(), then: None };
        assert_eq!(s.read_done(take, Ok("Hello there.".into()), 2_500), [typed]);
        assert_eq!(s.undo(), [], "once");
    }

    #[test]
    fn one_cut_off_is_read_but_never_over_another() {
        let mut s = session();
        let effects = s.recover(seconds(3));
        let (take, samples) = read_take(&effects).expect("a read");
        assert_eq!(samples, 3 * SAMPLE_RATE);
        assert!(s.recover(seconds(3)).is_empty(), "one is being read");
        let effects = s.read_done(take, Ok("the rest of it".into()), 5_000);
        assert!(matches!(&effects[..], [Effect::Deliver { take: of, .. }] if *of == take));
        let effects = s.delivered(take, Delivery::Copied, 5_010);
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Save { .. })), "and kept in the list");
        assert!(!s.waits(take));
        s.press(6_000, false);
        assert!(s.recover(seconds(3)).is_empty(), "they're saying something");
    }

    #[test]
    fn thrown_away_for_good_after_a_moment() {
        let mut s = session();
        s.press(0, false);
        s.audio(&seconds(2));
        s.throw_away(2_000);
        assert_eq!(s.tick(2_000 + UNDO_MS), [Effect::Show(View::Hidden)]);
        assert_eq!(s.undo(), []);

        s.press(9_000, false);
        s.audio(&seconds(2));
        s.throw_away(11_000);
        s.press(12_000, false);
        assert_eq!(s.undo(), [], "the next one has started");
        s.cancel();
        assert_eq!(s.undo(), []);
    }

    #[test]
    fn nothing_said_into_a_password_field_comes_back() {
        let mut s = session();
        s.press(0, true);
        s.audio(&seconds(2));
        assert_eq!(s.throw_away(2_000), [Effect::StopListening, Effect::Show(View::Hidden)]);
        assert_eq!(s.undo(), []);
    }

    #[test]
    fn a_slip_or_a_shortcut_says_nothing() {
        let mut s = session();
        s.press(0, false);
        s.audio(&seconds(1));
        assert_eq!(s.cancel(), [Effect::StopListening, Effect::Show(View::Hidden)]);
        assert_eq!(s.undo(), []);
    }

    #[test]
    fn a_note_stays_while_its_used_and_goes_when_dismissed() {
        let mut s = session();
        assert_eq!(s.copied(1_000), [Effect::Show(View::Copied)]);
        s.hold_note(9_000);
        assert_eq!(s.tick(8_999), []);
        assert_eq!(s.dismiss(), [Effect::Show(View::Hidden)]);
        assert_eq!(s.dismiss(), []);
        s.hold_note(20_000);
        assert_eq!(s.tick(30_000), [], "holding nothing up changes nothing");
        s.press(31_000, false);
        assert_eq!(s.dismiss(), [], "someone is talking");
    }

    #[test]
    fn password_fields_leave_no_trace() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        s.read_done(take, Ok("hunter two".into()), 2_100);
        assert_eq!(s.delivered(take, Delivery::Secure, 2_200), [Effect::Show(View::Hidden)]);

        s.press(5_000, true);
        s.audio(&seconds(1));
        let (take, _) = read_take(&s.release(6_000)).expect("a read");
        s.read_done(take, Ok("hunter two".into()), 6_100);
        assert_eq!(s.delivered(take, Delivery::Pasted, 6_200), [Effect::Show(View::Pasted)]);
    }

    #[test]
    fn a_failed_paste_is_kept_and_the_note_goes_away() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        s.read_done(take, Ok("Hello there.".into()), 2_100);
        assert_eq!(
            s.delivered(take, Delivery::Failed, 2_200),
            [Effect::Show(View::Error(Problem::PasteFailed)), Effect::Save { text: "Hello there.".into(), ms: 2_000 }]
        );
        assert_eq!(s.tick(3_000), []);
        assert_eq!(s.tick(2_200 + NOTE_MS), [Effect::Show(View::Hidden)]);
    }

    #[test]
    fn asking_how_it_went_never_gets_in_the_way() {
        let mut s = session();
        assert_eq!(s.ask_how(1_000), [Effect::Show(View::HowWasIt)]);
        assert_eq!(s.ask_how(1_100), [], "once");
        assert_eq!(s.told_how(false, 2_000), [Effect::Show(View::WhatWentWrong)]);
        assert_eq!(s.press(3_000, false)[..1], [Effect::Show(View::Listening)], "the next one starts at once");
        assert_eq!(s.ask_how(3_100), []);
        assert_eq!(s.told_how(true, 3_100), []);
        let mut s = session();
        s.ask_how(1_000);
        assert_eq!(s.tick(1_000 + ASKED_MS), [Effect::Show(View::Hidden)], "not answered, it goes");
        assert_eq!(s.told_how(true, 9_000), [Effect::Show(View::Thanks)]);
        assert_eq!(s.tick(9_000 + THANKS_MS), [Effect::Show(View::Hidden)]);
    }

    #[test]
    fn says_when_a_word_was_learned() {
        let mut s = session();
        assert_eq!(s.learned(1_000), [Effect::Show(View::Learned)]);
        assert_eq!(s.tick(1_000 + LEARNED_MS), [Effect::Show(View::Hidden)]);
        s.press(8_000, false);
        assert_eq!(s.learned(8_100), [], "someone is talking");
    }

    #[test]
    fn says_when_the_words_are_only_on_the_clipboard() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        s.read_done(take, Ok("Hello there.".into()), 2_100);
        assert_eq!(s.delivered(take, Delivery::Copied, 2_200)[0], Effect::Show(View::Copied));
        assert_eq!(s.tick(2_200 + COPIED_MS), [Effect::Show(View::Hidden)]);
    }

    #[test]
    fn problems_reach_the_pill() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        assert_eq!(
            s.read_done(take, Err(ReadError::ModelMissing), 2_100),
            [Effect::Show(View::Error(Problem::ModelMissing))]
        );
        s.press(3_000, false);
        assert_eq!(
            s.microphone_failed(Problem::MicrophoneBlocked, 3_010),
            [Effect::StopListening, Effect::Show(View::Error(Problem::MicrophoneBlocked))]
        );
    }

    #[test]
    fn the_next_take_can_start_while_one_is_read() {
        let mut s = session();
        let first = tap_take(&mut s, 0);
        s.press(2_500, false);
        assert!(s.is_listening());
        // quick: typed, and the pill stays with the one listening
        assert_eq!(
            s.read_done(first, Ok("First.".into()), 3_000),
            [Effect::Deliver { take: first, text: "First.".into(), then: None }]
        );
        assert_eq!(s.delivered(first, Delivery::Pasted, 3_050), [Effect::Save { text: "First.".into(), ms: 2_000 }]);
        assert!(s.is_listening());
    }

    #[test]
    fn late_words_are_kept_but_not_typed() {
        let mut s = session();
        let first = tap_take(&mut s, 0);
        s.press(2_500, false);
        assert_eq!(
            s.read_done(first, Ok("First.".into()), 2_500 + QUICK_MS + 1),
            [Effect::Save { text: "First.".into(), ms: 2_000 }]
        );
    }

    #[test]
    fn a_cancelled_take_stays_cancelled() {
        let mut s = session();
        let take = tap_take(&mut s, 0);
        s.cancel();
        assert_eq!(s.read_done(take, Ok("Too late.".into()), 2_100), []);
        assert_eq!(s.delivered(take, Delivery::Pasted, 2_100), []);
    }
}
