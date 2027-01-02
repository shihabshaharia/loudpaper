// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Speech to text in a helper: this same program, started with `--reader`.
//!
//! The speech model takes over half a gigabyte, and unloading it inside the app gives little of that back. Ending a process
//! gives back all of it, so the helper runs while someone is dictating and quits after a quiet spell. It starts when the
//! key goes down, so the model loads while they talk.

use std::collections::{HashMap, HashSet, VecDeque};
use std::{
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::{
    Language,
    common_words::{commonness, english_commonness, is_english_word, zipf},
    session::{ReadError, TakeId},
    sounds_like::{with_words_heard, worth_hearing_again},
    spelled_english::in_english,
    words::built_in_hints,
};
use voice_speech::{English, Error, LanguageId, Models, Spotter, Transcriber};

/// How long after the last dictation the helper, and its memory, goes away.
const QUIET: Duration = Duration::from_secs(3 * 60);

/// The same, for this computer. On Windows reading the model in again took the longest of all: a laptop's disk and
/// processor are slower, and the memory it was in is soon given to something else. So it stays there: the small English
/// model, a quarter of a gigabyte, all day, and the bigger ones for half an hour.
fn quiet() -> Duration {
    if cfg!(target_os = "macos") {
        return QUIET;
    }
    let saved = crate::settings::load();
    let small = saved.languages() == [Language::English] && crate::models().english() == English::Cohere;
    Duration::from_secs(if small { 24 * 60 * 60 } else { 30 * 60 })
}
/// Told apart, a recording shorter than this is read first in the language of the one before: a second of speech is
/// too little for the spotter to go by.
const SPOT_FROM: usize = voice_core::session::SAMPLE_RATE * 3 / 2;

type Answer = Result<String, ReadError>;

/// What a meeting's sentence is told apart with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spoken {
    /// The language its side spoke last, for one too short to tell.
    pub before: Language,
    /// Bangla or Hindi, when nearly all that wasn't English lately was in that one: the other then has to be heard
    /// clearly.
    pub settled: Option<Language>,
}

enum Ask {
    /// A dictation started: have the model ready for when it ends.
    Warm,
    Read {
        take: TakeId,
        samples: Vec<f32>,
        hints: Vec<String>,
        /// One language, or several to tell apart.
        languages: Vec<Language>,
        /// For a meeting's sentence, what was spoken before it.
        meeting: Option<Spoken>,
        /// A piece of a dictation, and not its first.
        going_on: bool,
        /// All of it, when the chime was cut off its start: read if nothing is heard without it.
        whole: Option<Vec<f32>>,
    },
    /// The dictation was thrown away: its pieces, from this one on, needn't be read.
    Forget { from: TakeId },
    /// What one side of a meeting has said so far of a sentence not yet ended, to show before it ends. Only the latest
    /// of each side is read, after everything else.
    Live { side: usize, sentence: u64, samples: Vec<f32> },
    /// Models have just been fetched: the helper starts afresh, to find them.
    Reload,
}

pub struct Reader {
    ask: Sender<Ask>,
    answers: Receiver<(TakeId, Answer, Language)>,
    live: Receiver<(usize, u64, String)>,
    /// When the start chime last played.
    chimed: Mutex<Option<Instant>>,
}

impl Reader {
    pub fn start() -> Self {
        let (ask, asked) = channel();
        let (answer, answers) = channel();
        let (live_said, live) = channel();
        // talking to the helper blocks, so the screen never does it
        thread::spawn(move || {
            let mut helper = None;
            // the language of the last dictation told apart, for one too short to tell; kept while the helper comes
            // and goes
            let mut before = Language::English;
            // asked and not read yet: dictations go first, then meeting sentences, then the latest of each side so far
            let mut waiting: VecDeque<Ask> = VecDeque::new();
            let mut so_far: [Option<(u64, Vec<f32>)>; 2] = [None, None];
            let mut live_turn = 0;
            loop {
                loop {
                    match asked.try_recv() {
                        Ok(Ask::Live { side, sentence, samples }) => so_far[side] = Some((sentence, samples)),
                        Ok(Ask::Forget { from }) => {
                            waiting.retain(|ask| !matches!(ask, Ask::Read { take, meeting: None, .. } if *take >= from))
                        }
                        Ok(ask) => waiting.push_back(ask),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let first = waiting.iter().position(|ask| matches!(ask, Ask::Warm | Ask::Read { meeting: None, .. }));
                let next = match waiting.remove(first.unwrap_or(0)) {
                    Some(ask) => Ok(ask),
                    None => match [live_turn, 1 - live_turn].into_iter().find(|side| so_far[*side].is_some()) {
                        Some(side) => {
                            live_turn = 1 - side;
                            let (sentence, samples) = so_far[side].take().unwrap_or_default();
                            Ok(Ask::Live { side, sentence, samples })
                        }
                        None if helper.is_some() => asked.recv_timeout(quiet()),
                        None => asked.recv().map_err(Into::into),
                    },
                };
                match next {
                    Ok(Ask::Live { side, sentence, samples }) => {
                        let said = running(&mut helper).map(|h| h.live(&samples));
                        match said {
                            Some(Ok(text)) => {
                                if live_said.send((side, sentence, text)).is_err() {
                                    return;
                                }
                            }
                            _ => {
                                eprintln!("speech: the helper stopped");
                                helper = None;
                            }
                        }
                    }
                    // nothing was waiting
                    Ok(Ask::Forget { .. }) => {}
                    Ok(Ask::Reload) => helper = None,
                    Ok(Ask::Warm) => {
                        running(&mut helper);
                    }
                    Ok(Ask::Read { take, samples, hints, languages, meeting, going_on, whole }) => {
                        let asked_at = Instant::now();
                        let kind = match (meeting, going_on) {
                            (Some(_), _) => MEETING,
                            (None, true) => GOING_ON,
                            (None, false) => 0,
                        };
                        let spoken = meeting.unwrap_or(Spoken { before, settled: None });
                        let mut read = running(&mut helper)
                            .map(|h| h.read(&samples, &hints, &languages, spoken, kind))
                            .and_then(Result::ok);
                        // what was taken for the chime may have been words said over it ("yes", "হ্যাঁ")
                        if let Some(whole) = whole
                            && matches!(&read, Some((Ok(text), _)) if text.trim().is_empty())
                        {
                            eprintln!("speech: nothing heard without the chime, so read with it");
                            read = running(&mut helper)
                                .map(|h| h.read(&whole, &hints, &languages, spoken, kind))
                                .and_then(Result::ok);
                        }
                        if read.is_none() {
                            eprintln!("speech: the helper stopped");
                            helper = None;
                        }
                        if meeting.is_none() {
                            eprintln!(
                                "speech: {:.1} s of sound, ready {:.2} s after it was asked for",
                                samples.len() as f32 / voice_core::session::SAMPLE_RATE as f32,
                                asked_at.elapsed().as_secs_f32()
                            );
                        }
                        let (text, read_in) = read.unwrap_or((Err(ReadError::Failed), Language::English));
                        // a meeting's sides keep their own
                        if languages.len() > 1 && meeting.is_none() && text.as_ref().is_ok_and(|text| !text.is_empty())
                        {
                            before = read_in;
                        }
                        if answer.send((take, text, read_in)).is_err() {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => helper = None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { ask, answers, live, chimed: Mutex::new(None) }
    }

    /// What one side of a meeting has said so far of a sentence not yet ended, to read with the small model. Only the
    /// latest of each side waits.
    pub fn read_live(&self, side: usize, sentence: u64, samples: Vec<f32>) {
        let _ = self.ask.send(Ask::Live { side, sentence, samples });
    }

    /// The words of each side's sentence so far, with which sentence of that side it is, as read since last asked.
    pub fn live(&self) -> Vec<(usize, u64, String)> {
        self.live.try_iter().collect()
    }

    pub fn warm(&self) {
        let _ = self.ask.send(Ask::Warm);
    }

    /// Models have just been fetched: the next dictation finds them.
    pub fn reload(&self) {
        let _ = self.ask.send(Ask::Reload);
    }

    /// The start chime has just played, as the microphone opened: a dictation it's heard at the start of is read
    /// without it.
    pub fn chimed(&self) {
        if let Ok(mut chimed) = self.chimed.lock() {
            *chimed = Some(Instant::now());
        }
    }

    /// `hints` are names and words to listen for. With more than one language, it's read in whichever it sounds like.
    /// `going_on` for a piece of a dictation after its first.
    pub fn read(
        &self,
        take: TakeId,
        mut samples: Vec<f32>,
        hints: Vec<String>,
        languages: &[Language],
        going_on: bool,
    ) {
        let languages = if languages.is_empty() { vec![Language::English] } else { languages.to_vec() };
        let chimed = self.chimed.lock().ok().and_then(|at| *at);
        let whole = if !going_on
            && !WAKE_TAKES.contains(&take)
            && chimed.is_some_and(|at| lately(at, samples.len(), Instant::now()))
            && let Some(end) = chime_end(&samples).filter(|end| samples.len() - end >= AFTER_CHIME)
        {
            let whole = samples.clone();
            samples.drain(..end);
            Some(whole)
        } else {
            None
        };
        let _ = self.ask.send(Ask::Read { take, samples, hints, languages, meeting: None, going_on, whole });
    }

    /// Doesn't read the pieces of a dictation thrown away, `from` on, that haven't been yet.
    pub fn forget(&self, from: TakeId) {
        let _ = self.ask.send(Ask::Forget { from });
    }

    /// A meeting's sentence, told apart among `languages` with what was `spoken` before it.
    pub fn read_meeting(
        &self,
        take: TakeId,
        samples: Vec<f32>,
        hints: Vec<String>,
        languages: &[Language],
        spoken: Spoken,
    ) {
        let languages = if languages.is_empty() { vec![Language::English] } else { languages.to_vec() };
        let meeting = Some(spoken);
        let _ = self.ask.send(Ask::Read { take, samples, hints, languages, meeting, going_on: false, whole: None });
    }

    /// Each with the language it was read in.
    pub fn answers(&self) -> Vec<(TakeId, Answer, Language)> {
        self.answers.try_iter().collect()
    }
}

/// The wake word's sentences' take ids (`wake.rs`), up to the dictation pieces' (`ahead.rs`): a sentence said after the
/// wake word is never cut, the chime or not.
const WAKE_TAKES: std::ops::Range<TakeId> = 1 << 48..1 << 52;

/// Whether the chime played `at` may be at the start of a recording `samples` long that ends `now`: no more than 10 s
/// before it began, as a first piece is sent up to 4.5 s after it ends. Whether it is, is heard ([`chime_end`]), so a
/// time left over from a dictation thrown away, or a chime that didn't play, cuts nothing.
fn lately(at: Instant, samples: usize, now: Instant) -> bool {
    let long = Duration::from_secs_f32(samples as f32 / voice_core::session::SAMPLE_RATE as f32);
    at <= now && at + long + Duration::from_secs(10) >= now
}

/// The chime's two notes, C5 and F5.
const CHIME_NOTES: [f32; 2] = [523.25, 698.46];
/// Listened for in frames this long, 20 ms...
const CHIME_FRAME: usize = 320;
/// ...in a recording's first 0.8 s. It starts 0.08–0.12 s in, in dictations kept on 18 Dec, and rings to 0.38–0.44 s.
const CHIME_FRAMES: usize = 40;
/// It starts in the first 0.3 s, and lasts 0.1 s or more: no word does, at its two notes.
const CHIME_STARTS_BY: usize = 15;
const CHIME_LEAST: usize = 5;
/// Its frames: at least half the sound is its notes. Speech over it isn't, and is kept.
const CHIME_SHARE: f32 = 0.5;

/// What must be left once the chime is cut, a fifth of a second: a shorter tap is read whole, chime and all.
const AFTER_CHIME: usize = 16_000 / 5;

/// Where the chime the microphone heard ends at the start of `samples`, if it's there, to cut it off: short Bangla and
/// Hindi said after it came out as nothing (4 of 4 read right without it). Cut off, not made silent: silence there
/// made Hinglish read as Hindi lose a quarter of its English (27 of 99 words of the script kept, not 39; cut, 36).
fn chime_end(samples: &[f32]) -> Option<usize> {
    let shares: Vec<f32> = samples.as_chunks::<CHIME_FRAME>().0.iter().take(CHIME_FRAMES).map(notes_share).collect();
    let first = shares.iter().position(|share| *share >= CHIME_SHARE).filter(|at| *at < CHIME_STARTS_BY)?;
    let mut last = first;
    for (at, share) in shares.iter().enumerate().skip(first + 1) {
        if *share >= CHIME_SHARE {
            // a gap of a frame or two between its notes, not more
            if at - last > 3 {
                break;
            }
            last = at;
        }
    }
    // and two frames more, as it rings out
    (last + 1 - first >= CHIME_LEAST).then(|| ((last + 3) * CHIME_FRAME).min(samples.len()))
}

/// How much of a frame's sound is the chime's two notes: about 1 for them alone, near 0 for speech or noise.
fn notes_share(frame: &[f32; CHIME_FRAME]) -> f32 {
    let power = frame.iter().map(|s| s * s).sum::<f32>() / CHIME_FRAME as f32;
    if power < 1e-7 {
        return 0.;
    }
    let at = |hz: f32| {
        // Goertzel: the strength of one frequency
        let k = 2. * (2. * std::f32::consts::PI * hz / voice_core::session::SAMPLE_RATE as f32).cos();
        let (mut s1, mut s2) = (0f32, 0f32);
        for x in frame {
            (s1, s2) = (x + k * s1 - s2, s1);
        }
        s1 * s1 + s2 * s2 - k * s1 * s2
    };
    CHIME_NOTES.iter().map(|hz| at(*hz)).sum::<f32>() * 2. / (CHIME_FRAME * CHIME_FRAME) as f32 / power
}

/// The helper, started if there is none or the last one ended by itself.
fn running(helper: &mut Option<Helper>) -> Option<&mut Helper> {
    if !helper.as_mut().is_some_and(Helper::is_alive) {
        *helper = Helper::start().inspect_err(|error| eprintln!("speech helper: {error}")).ok();
    }
    helper.as_mut()
}

/// How long the helper may take over a recording, its models' loading and a busy computer included. Nothing measured
/// came near it: 30 s of speech take a few seconds on a slow laptop.
fn longest(recording: Duration, meeting: bool) -> Duration {
    if meeting { Duration::from_secs(60) + recording * 2 } else { Duration::from_secs(20) + recording }
}

struct Helper {
    process: Arc<Mutex<Child>>,
    ask: BufWriter<ChildStdin>,
    answers: BufReader<ChildStdout>,
}

impl Helper {
    fn start() -> io::Result<Self> {
        let mut process = Command::new(std::env::current_exe()?)
            .arg("--reader")
            // macOS keeps big freed blocks to hand out again, and counts them against the helper. Loading the model
            // frees a lot of them: with this it holds about 540 MB instead of 1.1 GB, and peaks lower, just as fast.
            // Read when the helper starts, so it has to be set here.
            .env("MallocLargeCache", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (Some(ask), Some(answers), Some(said)) =
            (process.stdin.take(), process.stdout.take(), process.stderr.take())
        else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        // into the app's log, less the spotter's warning that comes with every recording it hears
        thread::spawn(move || {
            for line in BufReader::new(said).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if !line.contains("decode stopped at the token limit") {
                    eprintln!("{line}");
                }
            }
        });
        Ok(Self { process: Arc::new(Mutex::new(process)), ask: BufWriter::new(ask), answers: BufReader::new(answers) })
    }

    fn is_alive(&mut self) -> bool {
        self.process.lock().is_ok_and(|mut process| matches!(process.try_wait(), Ok(None)))
    }

    /// What `ask` gets from the helper; if it takes longer than `most`, the helper is stopped, so that fails instead of
    /// keeping everything said after it waiting for ever.
    fn within<T>(&mut self, most: Duration, ask: impl FnOnce(&mut Self) -> T) -> T {
        let (done, waits) = channel::<()>();
        let process = self.process.clone();
        thread::spawn(move || {
            if waits.recv_timeout(most) == Err(RecvTimeoutError::Timeout) {
                eprintln!("speech: no answer in {} s, so the helper is stopped", most.as_secs());
                if let Ok(mut process) = process.lock() {
                    let _ = process.kill();
                }
            }
        });
        let answer = ask(self);
        drop(done);
        answer
    }

    /// Several `languages` are told apart; the one `spoken` before is tried first when the recording is too short to
    /// tell. A meeting's sentence (`kind` [`MEETING`]) is told apart more cheaply, and the one before is the language
    /// last heard on its side.
    fn read(
        &mut self,
        samples: &[f32],
        hints: &[String],
        languages: &[Language],
        spoken: Spoken,
        kind: u8,
    ) -> io::Result<(Answer, Language)> {
        let began = Instant::now();
        let long = Duration::from_secs_f32(samples.len() as f32 / voice_core::session::SAMPLE_RATE as f32);
        let answer = self.within(longest(long, kind == MEETING), |helper| {
            helper.ask.write_all(&asking(languages, spoken, kind))?;
            send_text(&mut helper.ask, &hints.join("\n"))?;
            send_samples(&mut helper.ask, samples)?;
            receive_answer(&mut helper.answers)
        });
        if kind != MEETING {
            let (long, took) = (long.as_secs_f32(), began.elapsed().as_secs_f32());
            eprintln!("speech: {long:.1} s of sound, ready {took:.2} s after it was asked for");
        }
        answer
    }
}

impl Helper {
    /// What the small model hears in a sentence not yet ended.
    fn live(&mut self, samples: &[f32]) -> io::Result<String> {
        self.within(longest(Duration::ZERO, true), |helper| {
            helper.ask.write_all(&[LIVE])?;
            send_text(&mut helper.ask, "")?;
            send_samples(&mut helper.ask, samples)?;
            Ok(receive_answer(&mut helper.answers)?.0.unwrap_or_default())
        })
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Ok(mut process) = self.process.lock() {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

/// Marks the byte sent in place of a language as several to tell apart, one bit each by [`code`]. The language to
/// try first if it can't be told follows.
const AMONG: u8 = 0x80;

/// Sent in place of a language: a sentence not yet ended, read quickly by the small English model.
const LIVE: u8 = 0x20;

/// With [`AMONG`]: a sentence of a meeting, and the one before is the language last heard on its side.
const MEETING: u8 = 0x40;

/// With [`AMONG`]: a piece of a dictation going on, and the one before is the language of the piece before.
const GOING_ON: u8 = 0x10;

/// What goes before a recording: its language, or the languages to tell apart, with its `kind` ([`MEETING`],
/// [`GOING_ON`] or 0), and the one before, with the one a meeting is settled in above it ([`SETTLED`]).
fn asking(languages: &[Language], spoken: Spoken, kind: u8) -> Vec<u8> {
    match languages {
        [one] => vec![code(*one)],
        _ => {
            let mask = languages.iter().fold(AMONG, |mask, l| mask | 1 << code(*l));
            vec![mask | kind, code(spoken.before) | spoken.settled.map_or(0, settled_code) << SETTLED]
        }
    }
}

/// How far up the byte of the language before the one a meeting is settled in is, by [`settled_code`].
const SETTLED: u8 = 4;

/// The language a meeting is settled in: 0 is none, so English goes after the others.
fn settled_code(language: Language) -> u8 {
    match language {
        Language::English => Language::ALL.len() as u8,
        _ => code(language),
    }
}

fn from_settled_code(settled: u8) -> Option<Language> {
    Language::ALL.into_iter().find(|l| settled_code(*l) == settled)
}

/// The languages in a byte sent with [`AMONG`].
fn among(mask: u8) -> Vec<Language> {
    Language::ALL.into_iter().filter(|l| mask & 1 << code(*l) != 0).collect()
}

/// Whisper's name for a language.
fn spoken_code(language: Language) -> &'static str {
    match language {
        Language::English => "en",
        Language::Bangla => "bn",
        Language::Hindi => "hi",
    }
}

/// A language as the one byte sent before each recording, and its place among the loaded models.
fn code(language: Language) -> u8 {
    match language {
        Language::English => 0,
        Language::Bangla => 1,
        Language::Hindi => 2,
    }
}

/// Anything unknown reads as English, as before there were other languages.
fn from_code(code: u8) -> Language {
    Language::ALL.into_iter().find(|l| self::code(*l) == code).unwrap_or(Language::English)
}

type Loaded = Option<Result<Transcriber, ReadError>>;

/// The model for a language, loaded the first time it's needed.
fn transcriber<'a>(
    loaded: &'a mut [Loaded; Language::ALL.len()],
    models: &Models,
    language: Language,
) -> &'a Result<Transcriber, ReadError> {
    loaded[usize::from(code(language))].get_or_insert_with(|| {
        let transcriber = match language {
            Language::English => Transcriber::english(models),
            Language::Bangla => Transcriber::bangla(models),
            Language::Hindi => Transcriber::hindi(models),
        };
        transcriber.map_err(|error| {
            eprintln!("speech: {error}");
            if matches!(error, Error::ModelMissing(_)) { ReadError::ModelMissing } else { ReadError::Failed }
        })
    })
}

/// The spotter, loaded the first time it's needed. `None` if it can't be: then the language before is kept.
/// What tells the chosen languages apart, each loaded when first needed: Whisper tiny says whether a dictation is
/// English, VoxLingua which of the others it is.
#[derive(Default)]
struct Tellers {
    whisper: Option<Option<Spotter>>,
    vox: Option<Option<LanguageId>>,
}

impl Tellers {
    fn whisper(&mut self, models: &Models) -> Option<&Spotter> {
        self.whisper
            .get_or_insert_with(|| Spotter::new(models).inspect_err(|error| eprintln!("speech: {error}")).ok())
            .as_ref()
    }

    fn vox(&mut self, models: &Models) -> Option<&LanguageId> {
        self.vox
            .get_or_insert_with(|| LanguageId::new(models).inspect_err(|error| eprintln!("speech: {error}")).ok())
            .as_ref()
    }

    /// Loads what telling `languages` apart takes, while the person talks.
    fn load_for(&mut self, models: &Models, languages: &[Language]) {
        let others = languages.iter().filter(|l| **l != Language::English).count();
        if languages.contains(&Language::English) && others > 0 {
            self.whisper(models);
        }
        // with English and one other too: it finds where a dictation switches far quicker than Whisper
        if languages.len() > 1 && others > 0 {
            self.vox(models);
        }
    }
}

/// Whisper tiny's chance of English from which a dictation is English. Chosen on this app's own 29 recordings before
/// any other data was tried: English came out at 0.44 and up, Bangla and Hindi at 0.23 at most. Then on 180 clips of
/// other speakers from FLEURS it told all 180 right (English 0.75 and up, the rest 0.18 at most). Counting the English
/// model's words, tried before, sent a third of their Bangla and Hindi to English.
const ENGLISH_FROM: f32 = 0.35;

/// Told apart, a recording shorter than this is read in every chosen language, and the one whose model wrote the most
/// common words wins: three seconds are too little for Whisper or VoxLingua to go by. On 30 short phrases of this
/// app's own speaker ("undo", "ঠিক আছে", "kya hua"), said in that order, it was right 28 times where they managed 17;
/// on 100 one-word English clips from Speech Commands, 93 (85 when the dictation before was Bangla), where Whisper
/// alone managed about 72.
const SHORT: usize = voice_core::session::SAMPLE_RATE * 3;
/// How close to the best another language's words may be and still count as a tie, which the language before wins:
/// আচ্ছা and अच्छा, চলো and चलो are the same word, 0.9 apart at most on the 30 phrases; where English was said, it led
/// by 1.2 or more.
const NEAR: f32 = 1.0;

/// Dictations this long or more and shorter than [`SWITCH_UNTIL`] are judged in windows, so one that changes language
/// ("Let's push the release to Friday, কারণ testing এখনো শেষ হয়নি") comes out in each. People switch without pausing,
/// so pauses can't find where: a 25 s dictation in all three, said in one breath, had no pause of even 0.2 s. Its
/// windows heard English to 9 s (Whisper 0.7 to 0.9), then Bangla (VoxLingua bn, as), then Hindi (ur, hi), and it
/// came out "…Let's see how it goes. তো এখন একটু বাংলা… इसके बाद मैं हिंदी में…".
const SWITCH_FROM: usize = SHORT * 2;
const SWITCH_UNTIL: usize = voice_core::session::SAMPLE_RATE * 30;
const SECOND: usize = voice_core::session::SAMPLE_RATE;
const WINDOW: usize = SECOND * 3;
/// Whisper takes as long for a short window as for 30 s, about a tenth of a second, so windows are a second apart and
/// it's asked only where VoxLingua (a hundredth) isn't sure.
const HOP: usize = SECOND;
/// Less speech than this in one language is a word ("Uh", "What's up"), not a switch: to or from English, and between
/// Bangla and Hindi, which sound closer. A window alone in the middle is a stray too.
const LEAST_SWITCH: usize = SECOND * 3 / 2;
const LEAST_BANGLA_HINDI: usize = SECOND * 5 / 2;
/// Whisper's English chance from which a window is English, and up to which it isn't: between, it's unclear.
const WINDOW_ENGLISH: f32 = 0.5;
const WINDOW_NOT_ENGLISH: f32 = 0.2;

/// What a window sounds like, or `None` if it's unclear. `english` is Whisper's chance, if English is chosen;
/// `chances` VoxLingua's, if two others are. Assamese counts for Bangla and Urdu for Hindi: they sound alike, and
/// VoxLingua hears them in each other's place.
fn window_language(languages: &[Language], english: Option<f32>, chances: &[(String, f32)]) -> Option<Language> {
    if let Some(p) = english {
        if p >= WINDOW_ENGLISH {
            return Some(Language::English);
        }
        if p > WINDOW_NOT_ENGLISH {
            return None;
        }
    }
    let others: Vec<Language> = languages.iter().copied().filter(|l| *l != Language::English).collect();
    match others[..] {
        [] => None,
        [only] => Some(only),
        _ => {
            let mut heard: Vec<(Language, f32)> = others.iter().map(|l| (*l, group_chance(chances, *l))).collect();
            heard.sort_by(|a, b| b.1.total_cmp(&a.1));
            (heard[0].1 >= 0.5 && heard[0].1 >= 2. * heard[1].1).then_some(heard[0].0)
        }
    }
}

/// VoxLingua's chance of `language`, with the ones it hears in its place: Assamese for Bangla; Urdu, Sindhi, Punjabi
/// and Marathi for Hindi (Hindi said with English in it came out sd 0.69, hi 0.17; pa 0.52; mr 0.34).
fn group_chance(chances: &[(String, f32)], language: Language) -> f32 {
    let like: &[&str] = match language {
        Language::Bangla => &["as"],
        Language::Hindi => &["ur", "sd", "pa", "mr"],
        Language::English => return chance(chances, language),
    };
    chance(chances, language) + chances.iter().filter(|(c, _)| like.contains(&c.as_str())).map(|(_, p)| *p).sum::<f32>()
}

/// In a meeting settled in Bangla or Hindi, VoxLingua's chance of the other from which a sentence may be in it. A call in
/// Hindi and English, on loudspeaker, had 38 sentences taken for Bangla, 34 of them under this: "Telugu 0.53, Bangla
/// 0.17". Of 4 s pieces, 97% of Bangla and 61% of Bangla with English in it reach it, and 0.3% of Hindi with English;
/// the other way round, 82%, 86% and 2%.
const OTHER_HEARD: f32 = 0.4;

/// The languages a meeting's sentence may be in: without the other of Bangla and Hindi when the meeting is `settled` in
/// one and that isn't clearly heard. Too short to tell (no `chances`), it isn't.
fn may_be(mut among: Vec<Language>, settled: Option<Language>, chances: &[(String, f32)]) -> Vec<Language> {
    if let Some(settled) = settled.filter(|l| among.contains(l)) {
        among.retain(|l| *l == Language::English || *l == settled || chance(chances, *l) >= OTHER_HEARD);
    }
    among
}

/// In a meeting settled in English, VoxLingua's chance of Bangla or Hindi from which a sentence may be in it. Of 95 lines
/// of three English calls read as one of them, 87 were under this: "Okay, so um" as "ओंकाय सो दस अ", noise as "হ".
const CLEARLY_OTHER: f32 = 0.5;
/// Under that, one the English model hears nothing in is still in it with this many common words of its own, and most
/// of them so: "তাছা একদম ইয়া হয় না কিছুই হয় না" was heard as Bangla 0.02.
const CLEARLY_OWN_WORDS: usize = 5;

/// Whether what a Bangla or Hindi model wrote, in a meeting settled in English, was in its language.
fn really_other(text: &str, language: Language, chance: f32) -> bool {
    let (own, all) = own_words(text, language);
    chance >= CLEARLY_OTHER || own >= CLEARLY_OWN_WORDS && own * 10 >= all * 6
}

/// A meeting's sentence shorter than this, 1.5 s, is read in the language its side spoke last.
const MEETING_SHORT: usize = 24_000;
/// VoxLingua's chance of English from which a meeting's sentence from a side that spoke English stays English.
const MEETING_VOX_ENGLISH: f32 = 0.5;
/// How many of its own words, at least, a meeting's sentence from a side that spoke English must have for another
/// language: as many as a dictation needs to be read as Bangla or Hindi with English in it.
const MEETING_OWN_WORDS: usize = 3;

/// VoxLingua's chance of Hindi (with Urdu and the others it hears in its place) from which a dictation that sounds more
/// Hindi than Bangla, and not English, is read whole, without looking for where its language changes.
const HINDI_LEADS: f32 = 0.3;

/// Whisper's English chance from which an English dictation is surely English, and VoxLingua's under which it surely
/// isn't: between, a dictation that sounds English is checked for Bangla or Hindi the English model left out.
const ENGLISH_SURE: f32 = 0.6;
const VOX_NOT_ENGLISH: f32 = 0.2;
/// Whisper's English chance under which there's none.
const NO_ENGLISH: f32 = 0.1;
/// Whisper's English chance from which a Bangla or Hindi dictation has English in it, enough to throw VoxLingua.
const MIXED_FROM: f32 = 0.15;

/// How common the words of its own a Bangla or Hindi model wrote are, leaving out those it wrote in English in its
/// letters ("फिनिश", "লেট"): both models write English that way, and it says nothing about which language the rest
/// is. The Hindi model's "आई हैव फिनिश द रिपोर्ट … लेकिन कल सुबह" is a reading, the Bangla model's "আই হব ফিনিশ তে
/// রিপোর্টো তো নাইটলেকিন" isn't.
fn known_words(text: &str, language: Language) -> f32 {
    let text = in_english(text);
    let scores: Vec<f32> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && !w.chars().any(|c| c.is_ascii_alphabetic()))
        .map(|w| zipf(w, language))
        .collect();
    if scores.is_empty() { 0. } else { scores.iter().sum::<f32>() / scores.len() as f32 }
}

/// Of the words a Bangla or Hindi model wrote, how many are common words of its own, not English in its letters; and
/// how many there are.
fn own_words(text: &str, language: Language) -> (usize, usize) {
    let text = in_english(text);
    let words: Vec<&str> = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let own = words.iter().filter(|w| !w.chars().any(|c| c.is_ascii_alphabetic()) && zipf(w, language) >= 4.).count();
    (own, words.len())
}

/// How much reason there is to think something that came out in Bangla or Hindi is English.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Leaning {
    No,
    /// Whisper hears some.
    Some,
    /// What came before it was English.
    Much,
}

/// Whether a stretch heard as Bangla or Hindi (`other`, what that language's model wrote) was English after all: the
/// `english` model wrote at least three real words, three quarters as many as `other` has and three quarters of its
/// own (Bangla it can't read comes out as sounds: "Ekti sobota ikti"), and half of `other` at most is its language's.
/// On 4 s stretches of labelled speech it took 4 of 239 in Bangla for English, and caught 8 in 10 of the English.
/// `leaning` to English already, whatever the other's words ("may be" comes out as মে বি, both common): then four real
/// words, and as many as `other` has or two thirds of them. As many caught 9 in 10 of the English.
fn really_english(english: &str, other: &str, language: Language, leaning: Leaning) -> bool {
    let words: Vec<&str> = english.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let real = words.iter().filter(|w| zipf(w, Language::English) >= 3.).count();
    let (own, all) = own_words(other, language);
    let enough = match leaning {
        Leaning::No => false,
        Leaning::Some => real >= all,
        Leaning::Much => real * 3 >= all * 2,
    };
    let fully = enough && real >= 4 && real * 20 >= words.len() * 17;
    fully || real >= 3 && real * 4 >= all * 3 && real * 4 >= words.len() * 3 && own * 2 <= all
}

/// Whether what was read in Bangla or Hindi could be English after all, so it's worth reading in English to see: at
/// most half of it is its language's own words, or it's `leaning` to English already.
fn maybe_english(text: &str, language: Language, leaning: Leaning) -> bool {
    let (own, all) = own_words(text, language);
    all > 0 && (leaning != Leaning::No || own * 2 <= all)
}

/// What was read in Bangla or Hindi, or what the English model `heard` if it was English after all.
fn or_english(answer: Answer, language: Language, heard: Answer, leaning: Leaning) -> (Answer, Language) {
    match (answer, heard) {
        // Cohere writes Hindi and Bangla in English letters, where Parakeet leaves them out: with enough of a language's
        // own words in what its model wrote, it's that, whatever the English model made of it
        (Ok(text), Ok(heard))
            if {
                let (own, all) = own_words(&text, language);
                own < 3 || own * 10 < all * 3
            } && really_english(&heard, &text, language, leaning) =>
        {
            eprintln!("speech: English after all, not {language:?}");
            (Ok(heard), Language::English)
        }
        (answer, _) => (answer, language),
    }
}

/// Cohere writes fluent English of whatever it's given: of 720 pieces of Bangla and Hindi, 134 came out as English by its
/// words, where Parakeet's nonsense gave 36 away. So its words alone don't make anything English. Whisper's chance of
/// English and VoxLingua's do, added up, from this.
const HEARD_ENGLISH: f32 = 0.5;
/// Under that, an accent both miss: the small English model, which writes only what it hears, wrote this much the same,
/// and Cohere was this sure (the mean log chance of its tokens).
const SAME_ENGLISH: f32 = 0.85;
const COHERE_SURE: f32 = -0.1;
/// Less the same and less sure will do if they heard a little English after all.
const SOME_ENGLISH: f32 = 0.15;
const ALIKE_ENGLISH: f32 = 0.75;
const COHERE_LESS_SURE: f32 = -0.2;
/// With fewer words than this, two models can agree by chance.
const SAME_WORDS: usize = 4;

/// Whether English was said where Cohere `wrote` some, as `sure` as it was. `heard` is Whisper's chance of English and
/// VoxLingua's together, `nearby` VoxLingua's of Bangla, Hindi and their neighbours, and `small` what the small model
/// wrote, asked for only when needed.
fn english_said(wrote: &str, sure: Option<f32>, (heard, nearby): (f32, f32), small: impl FnOnce() -> String) -> bool {
    if heard >= HEARD_ENGLISH {
        return true;
    }
    let sure = sure.unwrap_or(f32::NEG_INFINITY);
    let some = heard >= SOME_ENGLISH && nearby < CLEARLY_OTHER;
    if sure < COHERE_LESS_SURE || sure < COHERE_SURE && !some || wrote.split_whitespace().count() < SAME_WORDS {
        return false;
    }
    let same = alike(wrote, &small());
    same >= SAME_ENGLISH && sure >= COHERE_SURE || same >= ALIKE_ENGLISH && some
}

/// Languages VoxLingua hears in Bangla's and Hindi's place, and those two. It often shares its chances out among them.
const NEARBY: [&str; 10] = ["bn", "as", "hi", "ur", "sd", "pa", "mr", "ne", "gu", "sa"];

/// VoxLingua's chance of all of those together.
fn nearby(chances: &[(String, f32)]) -> f32 {
    chances.iter().filter(|(c, _)| NEARBY.contains(&c.as_str())).map(|(_, p)| *p).sum()
}

/// Which of `others` a sentence Cohere made up English for was in, and what was said: one, if VoxLingua hears them or
/// their neighbours, or its model wrote enough of its own words. `read` is what a language's model wrote. Nothing, where
/// VoxLingua hears them and no model knows the words: better than a sentence nobody said.
fn instead_of_english(
    others: &[Language],
    chances: &[(String, f32)],
    settled_english: bool,
    mut read: impl FnMut(Language) -> String,
) -> Option<(Language, String)> {
    let clearly = nearby(chances) >= CLEARLY_OTHER;
    let mut others: Vec<(Language, f32)> = others.iter().map(|l| (*l, group_chance(chances, *l))).collect();
    others.sort_by(|a, b| b.1.total_cmp(&a.1));
    // clearly one: the other needn't be read
    if others.len() > 1 && others[0].1 >= CLEARLY_OTHER && others[0].1 >= 2. * others[1].1 {
        others.truncate(1);
    }
    let likeliest = others.first()?.0;
    let read: Vec<(Language, String)> =
        others.iter().map(|(l, _)| (*l, read(*l))).filter(|(_, text)| !text.trim().is_empty()).collect();
    let best = read.into_iter().reduce(|best, next| {
        let (a, b) = (known_words(&best.1, best.0), known_words(&next.1, next.0));
        if b > a + NEAR { next } else { best }
    });
    let Some((language, text)) = best else { return clearly.then(|| (likeliest, String::new())) };
    let (own, all) = own_words(&text, language);
    let least = if settled_english { CLEARLY_OWN_WORDS } else { MEETING_OWN_WORDS };
    (clearly || own >= least && own * 10 >= all * 6).then_some((language, text))
}

/// How much of two texts is the same, from 0 to 1, letter by letter in order, whatever their capitals and punctuation.
fn alike(a: &str, b: &str) -> f32 {
    let letters = |text: &str| -> Vec<char> {
        let words = text.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>());
        let words: Vec<String> = words.filter(|w| !w.is_empty()).collect();
        words.join(" ").to_lowercase().chars().collect()
    };
    let (a, b) = (letters(a), letters(b));
    if a.is_empty() || b.is_empty() {
        return 0.;
    }
    // the longest they have in common
    let mut row = vec![0_usize; b.len() + 1];
    for x in &a {
        let mut corner = 0;
        for (n, y) in b.iter().enumerate() {
            let above = row[n + 1];
            row[n + 1] = if x == y { corner + 1 } else { above.max(row[n]) };
            corner = above;
        }
    }
    2. * row[b.len()] as f32 / (a.len() + b.len()) as f32
}

/// VoxLingua's chance of Bangla or Hindi from which a window is that, whatever Whisper would say.
const VOX_SURE: f32 = 0.8;

/// The stretches of a recording `len` samples long in each language, from what its windows sounded like (the
/// windows start [`HOP`] apart): unclear windows go with their nearest neighbour, lone ones with the longer side.
fn runs_of(len: usize, heard: &[Option<Language>]) -> Vec<(Language, usize, usize)> {
    // Whisper goes by how a window starts: "What's up, कैसे हैं आप" is English. Each speaks for its first second.
    let middle = |i: usize| i * HOP + HOP / 2;
    let mut labels: Vec<Option<Language>> = heard.to_vec();
    for (i, label) in labels.iter_mut().enumerate() {
        if label.is_none() {
            let before = (0..i).rev().find_map(|j| heard[j].map(|l| (i - j, l)));
            let after = (i + 1..heard.len()).find_map(|j| heard[j].map(|l| (j - i, l)));
            *label = match (before, after) {
                (Some(b), Some(a)) => Some(if a.0 < b.0 { a.1 } else { b.1 }),
                (b, a) => b.or(a).map(|(_, l)| l),
            };
        }
    }
    let Some(labels) = labels.into_iter().collect::<Option<Vec<Language>>>() else { return Vec::new() };
    // runs of windows: language, first and last window
    let mut runs: Vec<(Language, usize, usize)> = Vec::new();
    for (i, l) in labels.into_iter().enumerate() {
        match runs.last_mut() {
            Some(run) if run.0 == l => run.2 = i,
            _ => runs.push((l, i, i)),
        }
    }
    // stretches of samples, cut halfway between the windows' middles
    let to_samples = |runs: &[(Language, usize, usize)]| -> Vec<(Language, usize, usize)> {
        runs.iter()
            .enumerate()
            .map(|(k, &(l, first, last))| {
                let from = if k == 0 { 0 } else { (middle(runs[k - 1].2) + middle(first)) / 2 };
                let to = if k + 1 == runs.len() { len } else { (middle(last) + middle(runs[k + 1].1)) / 2 };
                (l, from, to)
            })
            .collect()
    };
    loop {
        let stretches = to_samples(&runs);
        let said = |k: usize| stretches[k].2 - stretches[k].1;
        // a window alone in the middle; at either end it stands for the stretch to the edge
        let Some(k) = (1..runs.len().saturating_sub(1)).find(|&k| runs[k].1 == runs[k].2) else {
            return stretches;
        };
        // joins the longer neighbour
        let into = if said(k - 1) >= said(k + 1) { k - 1 } else { k + 1 };
        let (first, last) = (runs[k].1.min(runs[into].1), runs[k].2.max(runs[into].2));
        runs[into].1 = first;
        runs[into].2 = last;
        runs.remove(k);
        runs = join_alike(runs);
    }
}

/// `runs` with each one that has too little speech in it (`speech(from, to)`, in samples) given to its neighbour
/// with more.
fn without_strays(
    mut runs: Vec<(Language, usize, usize)>,
    speech: impl Fn(usize, usize) -> usize,
) -> Vec<(Language, usize, usize)> {
    loop {
        if runs.len() < 2 {
            return runs;
        }
        let said = |k: usize| speech(runs[k].1, runs[k].2);
        let least = |k: usize| {
            let english = |k: Option<usize>| k.and_then(|k| runs.get(k)).is_some_and(|r| r.0 == Language::English);
            if english(Some(k)) || english(k.checked_sub(1)) || english(Some(k + 1)) {
                LEAST_SWITCH
            } else {
                LEAST_BANGLA_HINDI
            }
        };
        let Some(k) = (0..runs.len()).filter(|&k| said(k) < least(k)).min_by_key(|&k| said(k)) else {
            return runs;
        };
        let into = if k == 0 {
            1
        } else if k + 1 == runs.len() || said(k - 1) >= said(k + 1) {
            k - 1
        } else {
            k + 1
        };
        runs[into].1 = runs[into].1.min(runs[k].1);
        runs[into].2 = runs[into].2.max(runs[k].2);
        runs.remove(k);
        runs = join_alike(runs);
    }
}

/// `runs` with neighbours in the same language made one.
fn join_alike<T: Copy>(runs: Vec<(Language, T, T)>) -> Vec<(Language, T, T)> {
    let mut joined: Vec<(Language, T, T)> = Vec::new();
    for run in runs {
        match joined.last_mut() {
            Some(last) if last.0 == run.0 => last.2 = run.2,
            _ => joined.push(run),
        }
    }
    joined
}

/// The quietest moments in `from..to`, at most `most` of them and a third of a second apart: where a cut falls
/// between words.
fn quiet_points(samples: &[f32], from: usize, to: usize, most: usize) -> Vec<usize> {
    const FRAME: usize = 640;
    let loud = |x: usize| samples[x..(x + FRAME).min(samples.len())].iter().map(|s| s * s).sum::<f32>();
    let mut frames: Vec<(usize, f32)> =
        (from..to.saturating_sub(FRAME)).step_by(FRAME / 4).map(|x| (x, loud(x))).collect();
    frames.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut points: Vec<usize> = Vec::new();
    for (x, _) in frames {
        let middle = x + FRAME / 2;
        if points.iter().all(|p| p.abs_diff(middle) >= SECOND / 3) {
            points.push(middle);
            if points.len() == most {
                break;
            }
        }
    }
    points
}

/// A dictation in more than one language, each stretch read in its own: the text, and the language most of it was
/// in, and whether any was in English. `None` if it was all in one, to be read whole as before.
fn read_switching(
    loaded: &mut [Loaded; Language::ALL.len()],
    live: &mut Live,
    tells: &mut Tellers,
    models: &Models,
    languages: &[Language],
    samples: &[f32],
    hints: &[String],
) -> Option<(String, Language, bool)> {
    let english_chosen = languages.contains(&Language::English);
    // VoxLingua first, a hundredth of a second a window: where it's sure of Bangla or Hindi, Whisper isn't asked
    let others: Vec<Language> = languages.iter().copied().filter(|l| *l != Language::English).collect();
    let starts: Vec<usize> = (0..).map(|k| k * HOP).take_while(|at| at + WINDOW <= samples.len()).collect();
    let heard_by_vox: Vec<Vec<(String, f32)>> = match tells.vox(models) {
        Some(vox) => starts.iter().map(|&at| vox.chances(&samples[at..at + WINDOW])).collect(),
        None => vec![Vec::new(); starts.len()],
    };
    let sure_of = |chances: &[(String, f32)]| others.iter().copied().find(|l| group_chance(chances, *l) >= VOX_SURE);
    // nothing anywhere that sounds like Bangla or Hindi: all English
    let somewhere = heard_by_vox.iter().any(|c| others.iter().any(|l| group_chance(c, *l) >= 0.3));
    if english_chosen && heard_by_vox.first().is_some_and(|c| !c.is_empty()) && !somewhere {
        return None;
    }
    let mut heard = Vec::new();
    for (&at, chances) in starts.iter().zip(&heard_by_vox) {
        if let Some(language) = sure_of(chances) {
            heard.push(Some(language));
            continue;
        }
        let english = if english_chosen {
            tells.whisper(models).map(|w| chance(&w.chances(&samples[at..at + WINDOW]), Language::English))
        } else {
            None
        };
        heard.push(window_language(languages, english, chances));
    }
    let spoken = transcriber(loaded, models, languages[0]).as_ref().ok()?.speech(samples);
    let speech =
        |from: usize, to: usize| -> usize { spoken.iter().map(|&(a, b)| b.min(to).saturating_sub(a.max(from))).sum() };
    // lone windows go now; stretches with too little speech once the cuts are where they belong
    let mut runs = runs_of(samples.len(), &heard);
    if runs.len() < 2 {
        return None;
    }
    // The windows only say roughly where it changed, and tend to say it early. Of the quiet moments nearby, the cut
    // is where the second before sounds most like the one language and the second after most like the other.
    for k in 1..runs.len() {
        let ((before, start, _), (after, guess, end)) = (runs[k - 1], runs[k]);
        let zone = (
            guess.saturating_sub(SECOND / 2).max(start + SECOND),
            (guess + 2 * SECOND).min(end.saturating_sub(SECOND)),
        );
        if zone.0 >= zone.1 {
            continue;
        }
        let mut cuts = quiet_points(samples, zone.0, zone.1, 4);
        cuts.push(guess.clamp(zone.0, zone.1));
        let mut sounds = |language: Language, piece: &[f32]| -> f32 {
            if language == Language::English {
                return tells.whisper(models).map_or(0., |w| chance(&w.chances(piece), Language::English));
            }
            if before != Language::English
                && after != Language::English
                && let Some(vox) = tells.vox(models)
            {
                return group_chance(&vox.chances(piece), language);
            }
            1. - tells.whisper(models).map_or(0., |w| chance(&w.chances(piece), Language::English))
        };
        let mut best = (f32::MIN, guess);
        for cut in cuts {
            let left = &samples[cut.saturating_sub(3 * SECOND / 2).max(start)..cut];
            let right = &samples[cut..(cut + 3 * SECOND / 2).min(end)];
            let score = sounds(before, left) + sounds(after, right);
            if score > best.0 {
                best = (score, cut);
            }
        }
        runs[k - 1].2 = best.1;
        runs[k].1 = best.1;
    }

    runs = without_strays(runs, speech);
    // A switch stands only if its language's model writes clearly more everyday words there than the language it
    // switched from: Whisper hears English in Bangla full of English words ("লাপটপটা চার্জে দিয়ে আসছি").
    let mut said: HashMap<(usize, usize, Language), String> = HashMap::new();
    // how sure the English model was of each stretch
    let mut sure: HashMap<(usize, usize), Option<f32>> = HashMap::new();
    let mut checked = 0;
    while checked < runs.len() && runs.len() > 1 {
        let (language, from, to) = runs[checked];
        // Bangla or Hindi: VoxLingua hears some Hindi as Bangla ("सबको हमारा आईडिया बहुत पसंद आया" came out
        // "সবক আমার আইডিয়া বহুত পসন্দ আয়া"), and the other's model makes far fewer real words of it
        let other = match language {
            Language::Bangla => Some(Language::Hindi),
            Language::Hindi => Some(Language::Bangla),
            Language::English => None,
        }
        .filter(|other| languages.contains(other));
        if let Some(other) = other {
            // a model that fails writes nothing here, so loses, but isn't remembered as having heard nothing
            let mut score = |l: Language| {
                if !said.contains_key(&(from, to, l))
                    && let Ok(text) = read(loaded, models, l, &samples[from..to], hints)
                {
                    said.insert((from, to, l), text);
                }
                commonness(said.get(&(from, to, l)).map_or("", String::as_str), l)
            };
            let scores = [(language, score(language)), (other, score(other))];
            if is_rather(scores) {
                eprintln!("speech: {:.1}–{:.1} s is {other:?}, not {language:?}", from as f32 / 16e3, to as f32 / 16e3);
                runs[checked].0 = other;
                runs = join_alike(runs);
                checked = 0;
                continue;
            }
        }
        let longer = |k: Option<usize>| k.and_then(|k| runs.get(k)).map(|r| (r.0, r.2 - r.1));
        let instead = match (longer(checked.checked_sub(1)), longer(Some(checked + 1))) {
            (Some(a), Some(b)) => {
                if a.1 >= b.1 {
                    a.0
                } else {
                    b.0
                }
            }
            (a, b) => a.or(b).map(|r| r.0)?,
        };
        for l in [language, instead] {
            if !said.contains_key(&(from, to, l))
                && let Ok(text) = read(loaded, models, l, &samples[from..to], hints)
            {
                said.insert((from, to, l), text);
                if l == Language::English {
                    sure.insert((from, to), english_sureness(loaded));
                }
            }
        }
        let wrote = |l: Language| said.get(&(from, to, l)).map_or("", String::as_str);
        let score = |l: Language| commonness(wrote(l), l);
        // Not Bangla or Hindi beside English: VoxLingua and Whisper agreed, and Bangla's word list has English words in
        // its letters (ফ্রাইডে, রিলিজ), so the check would take "কারণ টেস্টিং এখনো শেষ হয়নি" for English.
        // Unless the English model wrote the stretch just as fully in real words, and the other mostly English in its
        // letters: "people in Gaza survive this winter" was "ফুল ইন গউজা survive দিস উইন্টার".
        let beside_english = language != Language::English && instead == Language::English;
        let stays = if beside_english {
            let (heard, sure) = (wrote(Language::English), sure.get(&(from, to)).copied().flatten());
            !(really_english(heard, wrote(language), language, Leaning::Much)
                && was_english((live, tells, models), &samples[from..to], (heard, sure), None))
        } else {
            pick_short(&[(language, score(language)), (instead, score(instead))], None, instead) == language
        };
        if stays {
            checked += 1;
            continue;
        }
        eprintln!("speech: {:.1}–{:.1} s isn't {language:?} after all", from as f32 / 16e3, to as f32 / 16e3);
        runs[checked].0 = instead;
        runs = join_alike(runs);
        checked = 0;
    }
    if runs.len() < 2 {
        return None;
    }
    let shown: Vec<String> = runs
        .iter()
        .map(|(l, from, to)| format!("{} {:.1}–{:.1} s", spoken_code(*l), *from as f32 / 16_000., *to as f32 / 16_000.))
        .collect();
    eprintln!("speech: in pieces: {}", shown.join(", "));
    let most = runs.iter().max_by_key(|(_, from, to)| to - from).map(|(l, _, _)| *l)?;
    let english = runs.iter().any(|(l, ..)| *l == Language::English);
    let mut text = Vec::new();
    for (language, from, to) in runs {
        let words = match said.remove(&(from, to, language)) {
            Some(words) => words,
            None => {
                let mut words = read(loaded, models, language, &samples[from..to], hints);
                if words.is_err() && most != language {
                    words = read(loaded, models, most, &samples[from..to], hints);
                }
                // no model would read this stretch: it's read whole instead, rather than left out
                words.ok()?
            }
        };
        if !words.trim().is_empty() {
            text.push(words);
        }
    }
    Some((text.join(" "), most, english))
}

/// Whether a stretch is in the second of two languages, not the first: only if its words are commoner. English said in
/// it has no common words of either, and on a tie it went from one to the other and back for ever.
fn is_rather([(language, own), (other, others)]: [(Language, f32); 2]) -> bool {
    others > own && pick_short(&[(language, own), (other, others)], None, language) == other
}

/// The language of a short recording, from how common the words each chosen language's model wrote are (`scores`, 0
/// for nothing written): English if Whisper's `english` chance says so; otherwise the commonest, or the language
/// `before` where it comes close.
fn pick_short(scores: &[(Language, f32)], english: Option<f32>, before: Language) -> Language {
    let wrote = |l: Language| scores.iter().any(|(s, score)| *s == l && *score > 0.);
    if english.is_some_and(|p| p >= ENGLISH_FROM) && wrote(Language::English) {
        return Language::English;
    }
    let Some(&(best, top)) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { return before };
    match scores.iter().find(|(l, _)| *l == before) {
        Some((_, score)) if *score > 0. && *score >= top - NEAR => before,
        _ => best,
    }
}

/// The language of a short dictation, from how common the words each chosen language's model wrote are (`scores`, 0
/// for nothing; English's real words count though they're rare, by [`english_commonness`]). English if Whisper's
/// `english` chance says so. Else the language `before`, where its words come close to the commonest and its model
/// wrote `words` (real words, not sounds spelled out); else English, likewise, where the commonest is sounds spelled
/// out ("टेलीपैथिकल दी" for "telepathically", दी a word but the least of it); else the commonest. Where no model wrote
/// a known word, the language before still, if its model wrote anything at all (`heard`), not whichever came last.
fn pick_dictation(
    scores: &[(Language, f32)],
    words: &[Language],
    heard: &[Language],
    english: Option<f32>,
    before: Language,
) -> Language {
    let Some(&(best, top)) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { return before };
    if top <= 0. {
        return if heard.contains(&before) { before } else { heard.first().copied().unwrap_or(before) };
    }
    let score = |l: Language| scores.iter().find(|(s, _)| *s == l).map_or(0., |(_, score)| *score);
    if english.is_some_and(|p| p >= ENGLISH_FROM) && score(Language::English) > 0. {
        return Language::English;
    }
    let close = |l: Language| words.contains(&l) && score(l) > 0. && score(l) >= top - NEAR;
    if close(before) {
        return before;
    }
    // over a commoner reading only if that one is sounds spelled out, not words: अच्छा stays, after Bangla too
    if close(Language::English) && !words.contains(&best) { Language::English } else { best }
}

/// The words the English model wrote that say whether it's English: not names and words from the person's word list
/// (`hints`: "Shihab", "Priya"), nor numbers, which no word list has.
fn english_counted(text: &str, hints: &[String]) -> Vec<String> {
    let theirs: HashSet<String> = hints.iter().flat_map(|h| h.split_whitespace()).map(str::to_lowercase).collect();
    text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
        .filter(|w| !w.is_empty() && !w.chars().any(|c| c.is_numeric()))
        .map(str::to_lowercase)
        .filter(|w| !theirs.contains(w))
        .collect()
}

/// Whether the English model wrote words, most of them real English ones, of those [`english_counted`]; or only names
/// and numbers.
fn mostly_english(text: &str, hints: &[String]) -> bool {
    let counted = english_counted(text, hints);
    let real = counted.iter().filter(|w| is_english_word(w)).count();
    if counted.is_empty() { text.chars().any(char::is_alphanumeric) } else { real * 2 > counted.len() }
}

/// Whether most of what a Bangla or Hindi model wrote, by letters, is its language's words, leaving out English in
/// English letters: not when it spelled out an English word's sounds, as "টালিপ্যাথিকাল দি" for "telepathically", whose
/// দি is a word but the least of it.
fn mostly_words(text: &str, language: Language) -> bool {
    let (mut known, mut all) = (0, 0);
    for word in text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())) {
        if word.is_empty() || word.chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let letters = word.chars().count();
        all += letters;
        if zipf(word, language) > 0. {
            known += letters;
        }
    }
    all > 0 && known * 2 >= all
}

/// The share of letters, in what each of the Bangla and Hindi models wrote, that are English ones in an English
/// dictation. They write English in its own letters and their languages in theirs, so for speech that mixes them they
/// tell far better than how it sounds does.
const ENGLISH_LETTERS: f32 = 0.9;

/// Under this chance of English from Whisper, it isn't where something else says so too. Of 300 sentences read aloud in
/// English none was under 0.8, but names alone, or an accent, can be.
const WHISPER_NOT_ENGLISH: f32 = 0.35;

/// Whether a dictation is English, from what the chosen Bangla and Hindi models wrote: only if each that wrote
/// anything wrote mostly English letters. `None` when none did.
fn english_by_letters<'a>(wrote: impl Iterator<Item = &'a str>) -> Option<bool> {
    let shares: Vec<f32> = wrote
        .filter_map(|text| {
            let (mut english, mut all) = (0, 0);
            for c in text.chars().filter(|c| c.is_alphabetic()) {
                all += 1;
                english += usize::from(c.is_ascii());
            }
            (all > 0).then(|| english as f32 / all as f32)
        })
        .collect();
    (!shares.is_empty()).then(|| shares.iter().all(|share| *share > ENGLISH_LETTERS))
}

/// The order to read a dictation in, among `languages`: English first if Whisper's `english` chance says so (last if
/// not, or if there's no Whisper and the dictation before wasn't English), the others by `chances`.
fn decide(
    languages: &[Language],
    english: Option<f32>,
    chances: &[(String, f32)],
    samples: usize,
    before: Language,
) -> Vec<Language> {
    let others: Vec<Language> = languages.iter().copied().filter(|l| *l != Language::English).collect();
    let mut order = order(&others, chances, samples, before);
    if languages.contains(&Language::English) {
        if english.map_or(before == Language::English, |p| p >= ENGLISH_FROM) {
            order.insert(0, Language::English);
        } else {
            order.push(Language::English);
        }
    }
    order
}

fn chance(chances: &[(String, f32)], language: Language) -> f32 {
    chances.iter().find(|(c, _)| c == spoken_code(language)).map_or(0., |(_, p)| *p)
}

fn read(
    loaded: &mut [Loaded; Language::ALL.len()],
    models: &Models,
    language: Language,
    samples: &[f32],
    hints: &[String],
) -> Answer {
    let transcriber = transcriber(loaded, models, language).as_ref().map_err(|error| *error)?;
    if language != Language::English || models.english() != English::Cohere {
        return Ok(transcriber.read(samples, hints));
    }
    // Cohere bends ordinary words to the ones it listens for, so it reads without them first. What it then writes where
    // it listens for them is only taken where something that sounds like them was read. The built-in words make it miss
    // the person's own, and are left to the spelling after.
    let text = transcriber.read(samples, &[]);
    let own = own_hints(hints);
    if !worth_hearing_again(&text, &own) {
        return Ok(text);
    }
    Ok(with_words_heard(&text, &transcriber.read(samples, &own), &own))
}

/// The person's own words among `hints`, where the built-in ones come together, after theirs.
fn own_hints(hints: &[String]) -> Vec<String> {
    let built_in = built_in_hints();
    let at = (0..hints.len()).find(|at| hints[*at..].starts_with(built_in));
    at.map_or_else(|| hints.to_vec(), |at| [&hints[..at], &hints[at + built_in.len()..]].concat())
}

/// The small English model, loaded when first asked for.
type Live = Option<Result<Transcriber, ()>>;

fn read_live(live: &mut Live, models: &Models, samples: &[f32]) -> String {
    let model = live.get_or_insert_with(|| {
        let loading = Instant::now();
        let model = Transcriber::live(models).map_err(|error| eprintln!("speech: no live model: {error}"));
        eprintln!("speech: live model loaded in {:.1} s", loading.elapsed().as_secs_f32());
        model
    });
    model.as_ref().map_or(String::new(), |model| model.read_with_sureness(samples).0)
}

/// How sure the English model was of what it last read.
fn english_sureness(loaded: &[Loaded; Language::ALL.len()]) -> Option<f32> {
    loaded[usize::from(code(Language::English))].as_ref()?.as_ref().ok()?.sureness()
}

/// Whether English was said in `samples`, where the English model `wrote` some: [`english_said`] for Cohere, and always
/// for Parakeet, whose words tell. `whisper` is Whisper's chance of English, if it was asked already.
fn was_english(
    (live, tells, models): (&mut Live, &mut Tellers, &Models),
    samples: &[f32],
    (wrote, sure): (&str, Option<f32>),
    whisper: Option<f32>,
) -> bool {
    if models.english() != English::Cohere {
        return true;
    }
    let vox = tells.vox(models).map_or(Vec::new(), |vox| vox.chances(samples));
    let heard = chance(&vox, Language::English)
        + whisper
            .unwrap_or_else(|| tells.whisper(models).map_or(0., |w| chance(&w.chances(samples), Language::English)));
    let said = english_said(wrote, sure, (heard, nearby(&vox)), || read_live(live, models, samples));
    if !said {
        eprintln!("speech: the English isn't what was said: heard {heard:.2}, sure {:.2}", sure.unwrap_or(-9.));
    }
    said
}

/// The order to try `languages` in: likeliest first by the spotter's `chances`, or the language before first when the
/// recording is too short to tell (or there's no spotter).
fn order(languages: &[Language], chances: &[(String, f32)], samples: usize, before: Language) -> Vec<Language> {
    let mut order = languages.to_vec();
    order.sort_by(|a, b| group_chance(chances, *b).total_cmp(&group_chance(chances, *a)));
    if (samples < SPOT_FROM || chances.is_empty())
        && let Some(at) = order.iter().position(|l| *l == before)
    {
        let before = order.remove(at);
        order.insert(0, before);
    }
    order
}

/// The spotter's top guesses, for the log: what it heard, never the words.
fn top(chances: &[(String, f32)]) -> String {
    chances.iter().take(3).map(|(code, p)| format!("{code} {p:.2}")).collect::<Vec<_>>().join(", ")
}

/// The helper's side: reads recordings until the app goes away. The languages dictations are in load at once, while
/// the person talks, with the spotter if there are several; the others only if asked for (the wake word and meeting
/// notes are read in English).
pub fn serve(models: &Models, languages: &[Language]) {
    let mut loaded: [Loaded; Language::ALL.len()] = Default::default();
    // the small English model, for words shown before a meeting's sentence ends: loaded when first asked for
    let mut live: Live = None;
    let mut tells = Tellers::default();
    tells.load_for(models, languages);
    crate::speed_test::full_speed();
    let loading = Instant::now();
    for language in languages {
        // and reads a moment of nearly nothing, so the first dictation doesn't wait for what's only done once
        if let Ok(model) = transcriber(&mut loaded, models, *language) {
            let hush: Vec<f32> =
                (0..voice_speech::SAMPLE_RATE).map(|n| if n % 2 == 0 { 1e-5 } else { -1e-5 }).collect();
            model.read_with_sureness(&hush);
        }
    }
    eprintln!(
        "speech: loaded in {:.2} s, English by {:?}, {} threads",
        loading.elapsed().as_secs_f32(),
        models.english(),
        voice_speech::threads()
    );
    let (mut ask, mut answers) = (io::stdin().lock(), io::stdout().lock());
    // the language, or the languages to tell apart and the one before
    let (mut which, mut before) = ([0], [0]);
    loop {
        if ask.read_exact(&mut which).is_err() || (which[0] & AMONG != 0 && ask.read_exact(&mut before).is_err()) {
            return;
        }
        let (Ok(hints), Ok(samples)) = (receive_text(&mut ask), receive_samples(&mut ask)) else { return };
        let hints: Vec<String> = hints.lines().map(String::from).collect();
        if which[0] == LIVE {
            let said = read_live(&mut live, models, &samples);
            if send_answer(&mut answers, &Ok(said), Language::English).is_err() {
                return;
            }
            continue;
        }
        // a meeting's, above the language before
        let settled = from_settled_code(before[0] >> SETTLED);
        before[0] &= (1 << SETTLED) - 1;
        let mut read_already: HashMap<Language, Answer> = HashMap::new();
        // settled in English: VoxLingua's chances, once they're needed
        let settled_english = settled == Some(Language::English);
        let mut heard_in: Option<Vec<(String, f32)>> = None;
        // Whisper's chance of English, once it was asked
        let mut whisper_english = None;
        let meeting = which[0] & AMONG != 0 && which[0] & MEETING != 0;
        let going_on = which[0] & AMONG != 0 && which[0] & GOING_ON != 0;
        // whether a dictation is English, by the letters the other models wrote it in
        let mut by_letters: Option<bool> = None;
        // whether there's a reason to think it's English, when it comes out in Bangla or Hindi
        let mut leaning =
            if going_on && from_code(before[0]) == Language::English { Leaning::Much } else { Leaning::No };
        let order = if which[0] & AMONG == 0 {
            vec![from_code(which[0])]
        } else if meeting && samples.len() < MEETING_SHORT {
            // too short to tell the others apart: most likely what the same side said last ("হ্যাঁ", "अच्छा"), unless
            // Whisper is sure it's English ("yes", "okay", "thanks")
            let all = among(which[0]);
            let mut order = may_be(all.clone(), settled, &[]);
            let english = order.contains(&Language::English)
                && from_code(before[0]) != Language::English
                && tells
                    .whisper(models)
                    .is_some_and(|w| chance(&w.chances(&samples), Language::English) >= ENGLISH_SURE);
            let mut first = if english { Language::English } else { from_code(before[0]) };
            if settled_english && first != Language::English {
                let chances = tells.vox(models).map_or(Vec::new(), |vox| vox.chances(&samples));
                if group_chance(&chances, first) < CLEARLY_OTHER {
                    first = Language::English;
                }
                heard_in = Some(chances);
            }
            order.sort_by_key(|l| *l != first);
            order.extend(all.into_iter().filter(|l| Some(*l) != settled && !order.contains(l)).collect::<Vec<_>>());
            order
        } else if samples.len() < SHORT && !meeting {
            let among = among(which[0]);
            let english = if among.contains(&Language::English) {
                tells.whisper(models).map(|w| chance(&w.chances(&samples), Language::English))
            } else {
                None
            };
            if leaning == Leaning::No && english.is_some_and(|p| p >= MIXED_FROM) {
                leaning = Leaning::Some;
            }
            let chances = tells.vox(models).map_or(Vec::new(), |vox| vox.chances(&samples));
            let reads: Vec<(Language, Answer)> =
                among.iter().map(|l| (*l, read(&mut loaded, models, *l, &samples, &hints))).collect();
            let wrote = |l: Language| {
                reads.iter().find(|(read, _)| *read == l).and_then(|(_, text)| text.as_deref().ok()).unwrap_or_default()
            };
            let score = |l: Language| match l {
                Language::English => english_commonness(&english_counted(wrote(l), &hints).join(" ")),
                _ => commonness(wrote(l), l),
            };
            let scores: Vec<(Language, f32)> = among.iter().map(|l| (*l, score(*l))).collect();
            let heard: Vec<Language> = among.iter().copied().filter(|l| !wrote(*l).trim().is_empty()).collect();
            let words: Vec<Language> = among
                .iter()
                .copied()
                .filter(|l| match l {
                    Language::English => mostly_english(wrote(*l), &hints),
                    _ => mostly_words(wrote(*l), *l),
                })
                .collect();
            let mut pick = pick_dictation(&scores, &words, &heard, english, from_code(before[0]));
            // What the others wrote is in their own letters, and it doesn't sound English. Three words or more: one or two
            // are too little to go by ("yes" is ইয়েস, and Whisper isn't sure of it).
            let others = || among.iter().copied().filter(|l| *l != Language::English);
            let not_english = english.is_some_and(|p| p < WHISPER_NOT_ENGLISH)
                && others().any(|l| wrote(l).split_whitespace().count() >= 3)
                && english_by_letters(others().map(wrote)) == Some(false);
            if pick != Language::English
                && !not_english
                && really_english(wrote(Language::English), wrote(pick), pick, leaning)
            {
                pick = Language::English;
            }
            // nor if it's only Cohere that says so, and another is clearly heard and wrote enough to go by
            let not_english = not_english
                || pick == Language::English
                    && others().any(|l| {
                        group_chance(&chances, l) >= CLEARLY_OTHER && wrote(l).split_whitespace().count() >= 3
                    })
                    && !was_english(
                        (&mut live, &mut tells, models),
                        &samples,
                        (wrote(Language::English), english_sureness(&loaded)),
                        english,
                    );
            if pick == Language::English && not_english {
                let without = |all: &[Language]| -> Vec<Language> {
                    all.iter().copied().filter(|l| *l != Language::English).collect()
                };
                let scores: Vec<_> = scores.iter().copied().filter(|(l, _)| *l != Language::English).collect();
                pick = pick_dictation(&scores, &without(&words), &without(&heard), None, from_code(before[0]));
            }
            // The end of a dictation in Bangla or Hindi is that still, if Whisper hears no English: the English model
            // wrote "Passing the hole." of "वापस आता हूँ", in common words.
            let earlier = from_code(before[0]);
            if going_on
                && earlier != Language::English
                && english.is_some_and(|p| p < NO_ENGLISH)
                && !wrote(earlier).trim().is_empty()
            {
                pick = earlier;
            }
            let shown: Vec<String> = scores.iter().map(|(l, s)| format!("{} {s:.1}", spoken_code(*l))).collect();
            let english = english.map_or("?".into(), |p| format!("{p:.2}"));
            eprintln!("speech: short; English {english}, words {}; read as {pick:?}", shown.join(", "));
            let answer = reads.into_iter().find(|(l, _)| *l == pick).map_or(Ok(String::new()), |(_, read)| read);
            let answer = finish(answer);
            if send_answer(&mut answers, &answer, pick).is_err() {
                return;
            }
            continue;
        } else {
            let among = among(which[0]);
            let english = if among.contains(&Language::English) {
                tells.whisper(models).map(|w| chance(&w.chances(&samples), Language::English))
            } else {
                None
            };
            let others = among.iter().filter(|l| **l != Language::English).count();
            let chances = if others < 2 {
                Vec::new()
            } else if let Some(vox) = tells.vox(models) {
                vox.chances(&samples)
            } else {
                tells.whisper(models).map_or(Vec::new(), |w| w.chances(&samples))
            };
            let all = among;
            let among = may_be(all.clone(), settled, &chances);
            if among.len() < all.len() {
                eprintln!("speech: the meeting is in {settled:?}, and the other isn't clearly heard");
            }
            let mut order = decide(&among, english, &chances, samples.len(), from_code(before[0]));
            let english_chance = english;
            whisper_english = english;
            if leaning == Leaning::No && english.is_some_and(|p| p >= MIXED_FROM) {
                leaning = Leaning::Some;
            }
            let english = english.map_or("?".into(), |p| format!("{p:.2}"));
            if !meeting && among.contains(&Language::English) {
                for l in among.iter().copied().filter(|l| *l != Language::English) {
                    let text = read(&mut loaded, models, l, &samples, &hints);
                    read_already.insert(l, text);
                }
                by_letters = english_by_letters(read_already.values().filter_map(|text| text.as_deref().ok()));
                // Hindi that's nearly all English words comes out in their letters, while both that go by the sound say
                // it isn't
                let other = among.iter().copied().filter(|l| *l != Language::English);
                let sounds = other.max_by(|a, b| group_chance(&chances, *a).total_cmp(&group_chance(&chances, *b)));
                let sounds = sounds.filter(|l| {
                    group_chance(&chances, *l) >= VOX_SURE && english_chance.is_some_and(|p| p < WHISPER_NOT_ENGLISH)
                });
                if let Some(language) = sounds {
                    by_letters = Some(false);
                    // its model wasn't sure of the words, but the others know the language less
                    if let Some(Ok(text)) = read_already.get_mut(&language)
                        && text.trim().is_empty()
                        && let Ok(model) = transcriber(&mut loaded, models, language)
                    {
                        *text = model.read_unsure(&samples);
                    }
                }
                if let Some(is_english) = by_letters {
                    order.retain(|l| *l != Language::English);
                    order.insert(if is_english { 0 } else { order.len() }, Language::English);
                }
            }
            eprintln!(
                "speech: English {english}, by letters {by_letters:?}, heard {}; reading as {order:?}",
                top(&chances)
            );
            // Clearly Hindi to start with, and not English: one read by the Hindi model, with the English model's for
            // its English, does as well as looking for where it switches, and saves over half a second
            let hindi_led = among.contains(&Language::Hindi)
                && group_chance(&chances, Language::Hindi) >= HINDI_LEADS
                && group_chance(&chances, Language::Hindi) > group_chance(&chances, Language::Bangla)
                && english_chance.is_none_or(|p| p < WINDOW_ENGLISH);
            if hindi_led {
                eprintln!("speech: Hindi leads, so read whole");
            }
            // In a meeting, a side that spoke English: another language only if VoxLingua doesn't hear English and its
            // model wrote enough of its own words. The others' models write English they hear in their letters, and
            // Whisper takes accents and names for them ("Chinese, Mandarin" was English 0.04).
            let mut kept_english = false;
            let in_english = settled_english
                && !among.iter().any(|l| *l != Language::English && group_chance(&chances, *l) >= CLEARLY_OTHER);
            if in_english && among.contains(&Language::English) {
                eprintln!("speech: the meeting is in English, and no other language is clearly heard");
                order.retain(|l| *l != Language::English);
                order.insert(0, Language::English);
                kept_english = true;
            }
            // and whatever the side spoke last, English when VoxLingua hears English
            if meeting && order[0] != Language::English && chance(&chances, Language::English) >= MEETING_VOX_ENGLISH {
                eprintln!("speech: in the meeting, VoxLingua hears English, not {:?}", order[0]);
                order.retain(|l| *l != Language::English);
                order.insert(0, Language::English);
                kept_english = true;
            }
            if meeting
                && from_code(before[0]) == Language::English
                && order[0] != Language::English
                && order.contains(&Language::English)
            {
                let first = order[0];
                let vox_english = chance(&chances, Language::English);
                let (own, all) = if vox_english >= MEETING_VOX_ENGLISH {
                    (0, 0)
                } else {
                    let text = read_already
                        .remove(&first)
                        .unwrap_or_else(|| read(&mut loaded, models, first, &samples, &hints));
                    let counted = text.as_ref().map_or((0, 0), |t| own_words(t, first));
                    read_already.insert(first, text);
                    counted
                };
                if own < MEETING_OWN_WORDS || own * 10 < all * 3 {
                    eprintln!(
                        "speech: in the meeting, VoxLingua English {vox_english:.2}, {own} of {all} words {first:?}: \
                         English, as before"
                    );
                    order.retain(|l| *l != Language::English);
                    order.insert(0, Language::English);
                    kept_english = true;
                }
            }
            if (SWITCH_FROM..SWITCH_UNTIL).contains(&samples.len())
                && !hindi_led
                && !kept_english
                // both others wrote English, all of it: nowhere to switch
                && by_letters != Some(true)
                && let Some((text, most, has_english)) =
                    read_switching(&mut loaded, &mut live, &mut tells, models, &among, &samples, &hints)
            {
                let (answer, most) = if has_english
                    || by_letters == Some(false)
                    || !among.contains(&Language::English)
                    || !maybe_english(&text, most, leaning)
                {
                    (Ok(text), most)
                } else {
                    let heard = read(&mut loaded, models, Language::English, &samples, &hints);
                    let wrote = (heard.as_deref().unwrap_or_default(), english_sureness(&loaded));
                    if was_english((&mut live, &mut tells, models), &samples, wrote, english_chance) {
                        or_english(Ok(text), most, heard, leaning)
                    } else {
                        (Ok(text), most)
                    }
                };
                let answer = finish(answer);
                if send_answer(&mut answers, &answer, most).is_err() {
                    return;
                }
                continue;
            }
            // English first, but VoxLingua hears none and Whisper isn't sure: the English model leaves out what isn't
            // English ("मैं अभी घर से निकल रहा हूँ, I should be there in twenty minutes" came out only the English),
            // so if the next language's model wrote plenty of its own words, it's that, English and all
            if order[0] == Language::English
                && by_letters.is_none()
                && !in_english
                && english_chance.is_some_and(|p| p < ENGLISH_SURE)
                && chance(&chances, Language::English) < VOX_NOT_ENGLISH
                && let Some(&next) = order.get(1)
                && next != Language::English
            {
                let text =
                    read_already.remove(&next).unwrap_or_else(|| read(&mut loaded, models, next, &samples, &hints));
                let (own, all) = text.as_ref().map_or((0, 0), |t| own_words(t, next));
                read_already.insert(next, text);
                if own >= 3 && own * 10 >= all * 3 {
                    eprintln!("speech: {next:?} with English in it: {own} of {all} words are {next:?}");
                    order.remove(0);
                    order.push(Language::English);
                }
            }
            // Bangla or Hindi, when there's English in it and VoxLingua isn't sure: it heard "I have finished the report
            // tonight, लेकिन कल सुबह थोड़ा late आऊंगा" as bn 0.50, as 0.15, and the Bangla model made nothing of it.
            // Without English VoxLingua tells them apart better than the words do: the Hindi model writes है, में
            // and के, common as anything, into Bangla.
            let other = match order[0] {
                Language::Bangla => order.iter().position(|l| *l == Language::Hindi),
                Language::Hindi => order.iter().position(|l| *l == Language::Bangla),
                Language::English => None,
            };
            if let Some(other) = other
                // nor from one piece of a dictation to the next, where they're as easily mixed up
                && (going_on && from_code(before[0]) == order[other]
                    || english_chance.is_some_and(|p| p >= MIXED_FROM)
                        && group_chance(&chances, order[0]) < VOX_SURE)
            {
                let (a, b) = (order[0], order[other]);
                let scores = [a, b].map(|l| {
                    let text =
                        read_already.remove(&l).unwrap_or_else(|| read(&mut loaded, models, l, &samples, &hints));
                    let score = text.as_ref().map_or(0., |t| known_words(t, l));
                    read_already.insert(l, text);
                    (l, score)
                });
                let first = if going_on && from_code(before[0]) == b { b } else { a };
                if pick_short(&scores, None, first) == b {
                    eprintln!("speech: {b:?}, not {a:?}: its model wrote commoner words");
                    order.swap(0, other);
                }
            }
            // one the meeting isn't in, last: only if nothing is heard in the others, so no words are lost
            order.extend(all.into_iter().filter(|l| !among.contains(l)));
            heard_in = Some(chances);
            order
        };
        // In the likeliest language first. If that model hears no words in it, the next: a language a model doesn't
        // know usually comes out as nothing at all.
        let mut answer = (Ok(String::new()), order[0]);
        for language in &order {
            let read =
                read_already.remove(language).unwrap_or_else(|| read(&mut loaded, models, *language, &samples, &hints));
            let heard = read.as_ref().is_ok_and(|text| !text.trim().is_empty());
            // noise and murmurs the English model hears nothing in, the others' write as something
            if heard && settled_english && *language != Language::English {
                let chances =
                    heard_in.get_or_insert_with(|| tells.vox(models).map_or(Vec::new(), |vox| vox.chances(&samples)));
                if !really_other(read.as_deref().unwrap_or_default(), *language, group_chance(chances, *language)) {
                    eprintln!("speech: the meeting is in English, and this isn't clearly {language:?}: left out");
                    continue;
                }
            }
            if heard || answer.0.as_ref().is_ok_and(String::is_empty) {
                answer = (read, *language);
            }
            if heard {
                if *language != order[0] {
                    eprintln!("speech: nothing in {:?}, so read as {language:?}", order[0]);
                }
                break;
            }
        }
        let (answer, language) = answer;
        let (answer, language) = if language != Language::English
            && by_letters != Some(false)
            && order.contains(&Language::English)
            && answer.as_ref().is_ok_and(|text| maybe_english(text, language, leaning))
        {
            let heard = read_already
                .remove(&Language::English)
                .unwrap_or_else(|| read(&mut loaded, models, Language::English, &samples, &hints));
            let wrote = (heard.as_deref().unwrap_or_default(), english_sureness(&loaded));
            if was_english((&mut live, &mut tells, models), &samples, wrote, whisper_english) {
                or_english(answer, language, heard, leaning)
            } else {
                (answer, language)
            }
        } else if language == Language::English
            && order.len() > 1
            && samples.len() >= MEETING_SHORT
            && let Ok(wrote) = &answer
            && !wrote.trim().is_empty()
            && models.english() == English::Cohere
        {
            // what Cohere made up, where Bangla or Hindi is heard
            let chances =
                heard_in.get_or_insert_with(|| tells.vox(models).map_or(Vec::new(), |vox| vox.chances(&samples)));
            let wrote = (wrote.as_str(), english_sureness(&loaded));
            let others: Vec<Language> = order.iter().copied().filter(|l| *l != Language::English).collect();
            if was_english((&mut live, &mut tells, models), &samples, wrote, whisper_english) {
                (answer, language)
            } else {
                let other = instead_of_english(&others, chances, settled_english, |l| {
                    let text = read_already
                        .remove(&l)
                        .unwrap_or_else(|| read(&mut loaded, models, l, &samples, &hints))
                        .unwrap_or_default();
                    // it leaves out what it isn't sure of, but what English there is was made up
                    match transcriber(&mut loaded, models, l) {
                        Ok(model) if text.trim().is_empty() => model.read_unsure(&samples),
                        _ => text,
                    }
                });
                match other {
                    Some((other, text)) => {
                        eprintln!("speech: {other:?}, not English");
                        (Ok(text), other)
                    }
                    None => (answer, language),
                }
            }
        } else {
            (answer, language)
        };
        let answer = finish(answer);
        if send_answer(&mut answers, &answer, language).is_err() {
            return;
        }
    }
}

/// The last touch on what the models wrote: English words Hindi's or Bangla's model wrote in its own letters go back
/// in English.
fn finish(answer: Answer) -> Answer {
    Ok(in_english(&answer?))
}

// Before each recording, its language as one byte; for several, a byte with AMONG and a second with the language to
// try first if they can't be told apart. Both
// ways: a length as four bytes, then that much. Hints, one on each line, go before their recording. An answer has two
// bytes in front: how it went, and the language it was read in.

fn send_text(to: &mut impl Write, text: &str) -> io::Result<()> {
    to.write_all(&length(text.len())?)?;
    to.write_all(text.as_bytes())
}

fn receive_text(from: &mut impl Read) -> io::Result<String> {
    String::from_utf8(receive(from, 1)?).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn send_samples(to: &mut impl Write, samples: &[f32]) -> io::Result<()> {
    to.write_all(&length(samples.len())?)?;
    for sample in samples {
        to.write_all(&sample.to_le_bytes())?;
    }
    to.flush()
}

fn receive_samples(from: &mut impl Read) -> io::Result<Vec<f32>> {
    let bytes = receive(from, 4)?;
    Ok(bytes.as_chunks().0.iter().map(|sample| f32::from_le_bytes(*sample)).collect())
}

fn send_answer(to: &mut impl Write, answer: &Answer, language: Language) -> io::Result<()> {
    let (how, text) = match answer {
        Ok(text) => (0, text.as_str()),
        Err(ReadError::ModelMissing) => (1, ""),
        Err(ReadError::Failed) => (2, ""),
    };
    to.write_all(&[how, code(language)])?;
    send_text(to, text)?;
    to.flush()
}

fn receive_answer(from: &mut impl Read) -> io::Result<(Answer, Language)> {
    let mut how = [0; 2];
    from.read_exact(&mut how)?;
    let text = receive_text(from)?;
    let answer = match how[0] {
        0 => Ok(text),
        1 => Err(ReadError::ModelMissing),
        2 => Err(ReadError::Failed),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    Ok((answer, from_code(how[1])))
}

fn length(len: usize) -> io::Result<[u8; 4]> {
    u32::try_from(len).map(u32::to_le_bytes).map_err(|_| io::ErrorKind::InvalidInput.into())
}

fn receive(from: &mut impl Read, size: u64) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let want = u64::from(u32::from_le_bytes(len)) * size;
    let mut bytes = Vec::new();
    from.take(want).read_to_end(&mut bytes)?;
    if bytes.len() as u64 == want { Ok(bytes) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coheres_english_needs_more_than_its_words() {
        let wrote = "We should ask Maya about the second part first.";
        let small = || "we should ask maya about the second part first".to_string();
        let never = || -> String { unreachable!("the small model isn't needed") };
        assert!(english_said(wrote, Some(-0.5), (0.9, 0.), never));
        // an accent: neither hears English, and the small model wrote the same
        assert!(english_said(wrote, Some(-0.05), (0.05, 0.), small));
        assert!(!english_said(wrote, Some(-0.05), (0.05, 0.), || "ami tomake bolechilam je".into()));
        // not sure of it, or too little to compare
        assert!(!english_said(wrote, Some(-0.4), (0.3, 0.), never));
        assert!(!english_said(wrote, None, (0.3, 0.), never));
        assert!(!english_said("Yes, okay.", Some(-0.01), (0.3, 0.), never));
        // a little English heard, and nearly the same written
        let nearly = || "we should ask my about a second part".to_string();
        assert!(english_said(wrote, Some(-0.15), (0.2, 0.), nearly));
        assert!(!english_said(wrote, Some(-0.15), (0.1, 0.), never));
        // not where Bangla or Hindi is clearly heard
        assert!(!english_said(wrote, Some(-0.15), (0.2, 0.9), never));
    }

    #[test]
    fn made_up_english_gives_way_to_what_was_heard() {
        use Language::{Bangla, Hindi};
        let heard = |chances: &[(&str, f32)]| chances.iter().map(|(c, p)| (c.to_string(), *p)).collect::<Vec<_>>();
        let wrote = |l: Language| {
            if l == Bangla {
                "আমি কাল যাব না".to_string()
            } else {
                "अम काल जब".to_string()
            }
        };
        // shared out among the neighbours, the words say which
        let shared = heard(&[("ur", 0.36), ("bn", 0.29), ("hi", 0.11)]);
        assert_eq!(instead_of_english(&[Hindi, Bangla], &shared, true, wrote).map(|o| o.0), Some(Bangla));
        // clearly one, and the other isn't read
        let clear = heard(&[("hi", 0.97)]);
        let only = |l: Language| if l == Hindi { "नहीं चाहिए".to_string() } else { unreachable!() };
        assert_eq!(instead_of_english(&[Bangla, Hindi], &clear, true, only).map(|o| o.0), Some(Hindi));
        // not heard: only by enough words of its own, more in an English meeting
        let none = heard(&[("hy", 0.6)]);
        assert_eq!(instead_of_english(&[Bangla], &none, false, wrote).map(|o| o.0), Some(Bangla));
        assert_eq!(instead_of_english(&[Bangla], &none, true, wrote), None);
        assert_eq!(instead_of_english(&[Bangla], &none, false, |_| String::new()), None);
        // heard, but no model knows the words
        let empty = instead_of_english(&[Bangla, Hindi], &clear, false, |_| String::new());
        assert_eq!(empty, Some((Hindi, String::new())));
    }

    #[test]
    fn alike_goes_by_letters_in_order() {
        assert_eq!(alike("Okay, so Friday.", "okay so friday"), 1.);
        assert_eq!(alike("", "okay"), 0.);
        assert!((alike("abcd", "abxd") - 0.75).abs() < 1e-6);
    }

    #[test]
    fn the_persons_own_words_are_told_from_the_built_in_ones() {
        let words = voice_core::words::parse_words("Nusrat\nRavi");
        let own = voice_core::words::hints(&words);
        let mut all = voice_core::words::all_hints(&words);
        assert_eq!(own_hints(&all), own);
        all.push("Loudpaper".into());
        assert_eq!(own_hints(&all), [own, vec!["Loudpaper".to_string()]].concat());
        assert_eq!(own_hints(&["Ravi".to_string()]), ["Ravi"]);
        assert!(own_hints(&[]).is_empty());
    }

    #[test]
    fn hints_and_samples_arrive_as_sent() {
        let mut pipe = Vec::new();
        send_text(&mut pipe, "PostHog\npost hoc").unwrap();
        send_samples(&mut pipe, &[0.5, -1.0, 0.0]).unwrap();
        send_samples(&mut pipe, &[]).unwrap();
        let mut pipe = pipe.as_slice();
        assert_eq!(receive_text(&mut pipe).unwrap(), "PostHog\npost hoc");
        assert_eq!(receive_samples(&mut pipe).unwrap(), [0.5, -1.0, 0.0]);
        assert!(receive_samples(&mut pipe).unwrap().is_empty());
        assert!(receive_samples(&mut pipe).is_err(), "the app has gone");
    }

    #[test]
    fn each_language_has_its_own_byte() {
        for language in Language::ALL {
            assert_eq!(from_code(code(language)), language);
        }
        assert_eq!((code(Language::English), code(Language::Bangla)), (0, 1), "as before Hindi");
        assert_eq!(from_code(9), Language::English);
        assert!(Language::ALL.into_iter().all(|l| code(l) & AMONG == 0));
    }

    #[test]
    fn english_in_bangla_letters_is_english() {
        use Language::*;
        let english = |english, other, language| really_english(english, other, language, Leaning::No);
        assert!(english("people in Gaza survive this winter.", "ফুল ইন গউজা survive দিস উইন্টার", Bangla));
        assert!(english(
            "in this state the pointer should be disabled and the button should",
            "ইন টে state আ টে ফোঁনট should বে ডিসিবল and টে button should",
            Bangla
        ));
        assert!(!english("Friday.", "friday কারণ testing এখনো শেষ হয়নি", Bangla));
        assert!(!english("Ekti sobota ikti akok samoskriti.", "একটি সভ্যতা একটি একক সংস্কৃতি", Bangla));
        assert!(!english("Uh automated uh goal settings.", "ऑटोमेटेड goal settings का जो option है उसका", Hindi));
        assert!(!english("", "", Bangla));
        // the same common sounds, so only when it leans to English already
        let fully = "Voice app maybe or maybe Thai";
        assert!(
            !really_english(fully, "ভয়েস আপ মে বি মে বি", Bangla, Leaning::No)
                && really_english(fully, "ভয়েস আপ মে বি মে বি", Bangla, Leaning::Some)
        );
        assert!(!really_english(
            "Uh automated uh goal settings.",
            "ऑटोमेटेड goal settings का जो option है उसका",
            Hindi,
            Leaning::Much
        ));
    }

    #[test]
    fn several_languages_go_as_one_byte() {
        use Language::*;
        let after = |before| Spoken { before, settled: None };
        assert_eq!(asking(&[Hindi], after(English), 0), [2]);
        assert_eq!(asking(&[Hindi], after(English), MEETING), [2], "a meeting in one language is just that");
        let settled = asking(&Language::ALL, Spoken { before: English, settled: Some(Hindi) }, MEETING);
        assert_eq!((settled[1] & 0xf, settled[1] >> SETTLED), (code(English), code(Hindi)));
        for languages in [vec![English, Bangla], vec![English, Bangla, Hindi], vec![Bangla, Hindi]] {
            for kind in [0, MEETING, GOING_ON] {
                let sent = asking(&languages, after(Hindi), kind);
                assert_eq!(sent.len(), 2);
                assert_eq!(among(sent[0]), languages);
                assert_eq!(sent[0] & (MEETING | GOING_ON), kind);
                assert_eq!(from_code(sent[1]), Hindi);
            }
        }
    }

    #[test]
    fn a_meeting_settled_in_english_takes_only_whats_clearly_bangla_or_hindi() {
        use Language::{Bangla, English, Hindi};
        let sent = asking(&Language::ALL, Spoken { before: Hindi, settled: Some(English) }, MEETING);
        assert_eq!((sent[1] & 0xf, from_settled_code(sent[1] >> SETTLED)), (code(Hindi), Some(English)));
        assert_eq!(from_settled_code(0), None);
        assert!(!really_other("ওকে সো আম", Bangla, 0.), "English in its letters");
        assert!(!really_other("হ", Bangla, 0.03), "a murmur");
        assert!(really_other("হ", Bangla, 0.9), "clearly heard");
        assert!(really_other("আজকে আমি কিছু করি নাই কিন্তু কাল করব", Bangla, 0.02), "plenty of its own words");
    }

    #[test]
    fn a_meeting_settled_in_one_language_hears_the_other_only_when_its_clear() {
        use Language::*;
        let heard = |l: &[(&str, f32)]| l.iter().map(|(c, p)| (c.to_string(), *p)).collect::<Vec<_>>();
        let all = || Language::ALL.to_vec();
        // as in a real call in Hindi and English
        let weak = heard(&[("te", 0.53), ("bn", 0.17)]);
        assert_eq!(may_be(all(), Some(Hindi), &weak), [English, Hindi]);
        assert_eq!(may_be(all(), None, &weak), all(), "not settled: as before");
        assert_eq!(may_be(all(), Some(Hindi), &heard(&[("bn", 0.7), ("hi", 0.2)])), all(), "they did switch");
        assert_eq!(may_be(all(), Some(Bangla), &heard(&[("hi", 0.2)])), [English, Bangla]);
        assert_eq!(may_be(all(), Some(Hindi), &[]), [English, Hindi], "too short to tell");
        assert_eq!(may_be(vec![English, Bangla], Some(Hindi), &weak), [English, Bangla], "Hindi was turned off");
    }

    #[test]
    fn the_likeliest_chosen_language_is_tried_first() {
        use Language::*;
        let long = SPOT_FROM * 2;
        let all = [English, Bangla, Hindi];
        let heard = |pairs: &[(&str, f32)]| pairs.iter().map(|(c, p)| ((*c).to_string(), *p)).collect::<Vec<_>>();
        // Urdu is likeliest of all, but not chosen
        let chances = heard(&[("ur", 0.5), ("hi", 0.3), ("en", 0.1), ("bn", 0.05)]);
        assert_eq!(order(&all, &chances, long, English), [Hindi, English, Bangla]);
        assert_eq!(order(&[English, Bangla], &chances, long, Bangla), [English, Bangla]);
        assert_eq!(order(&all, &chances, SPOT_FROM - 1, Bangla), [Bangla, Hindi, English], "too short");
        assert_eq!(order(&all, &[], long, Bangla), [Bangla, English, Hindi], "no spotter");
        assert_eq!(top(&chances), "ur 0.50, hi 0.30, en 0.10");
    }

    #[test]
    fn a_dictation_in_three_languages_comes_apart_where_each_begins() {
        use Language::{Bangla as B, English as E, Hindi as H};
        // the windows of the 25 s dictation in all three: English, unclear, Bangla, unclear, Hindi, a stray at the end
        let heard = [
            Some(E),
            Some(E),
            Some(E),
            None,
            Some(E),
            Some(E),
            Some(E),
            None,
            Some(E),
            Some(B),
            Some(B),
            Some(B),
            None,
            None,
            Some(H),
            Some(H),
            Some(H),
            Some(B),
            Some(H),
            Some(H),
            Some(H),
            Some(E),
            Some(H),
        ];
        let s = |x: f32| (x * 16_000.) as usize;
        let all = |a: usize, b: usize| b - a;
        let runs = runs_of(s(25.5), &heard);
        let langs: Vec<Language> = runs.iter().map(|r| r.0).collect();
        assert_eq!(langs, [E, B, H]);
        assert_eq!((runs[0].1, runs[2].2), (0, s(25.5)));
        assert_eq!((runs[1].1, runs[1].2), (s(9.), s(13.)));
        assert_eq!(runs_of(s(8.), &[Some(H), None, Some(H), Some(H), Some(H), Some(H)]), [(H, 0, s(8.))]);
        assert_eq!(runs_of(s(8.), &[None, None]), []);
        // "What's up" after a second and a half of quiet, then Hindi: too little English to be a switch
        let after_quiet = |a: usize, b: usize| b.saturating_sub(a.max(s(1.75)));
        let opening = vec![(E, 0, s(2.8)), (H, s(2.8), s(7.6))];
        assert_eq!(without_strays(opening, after_quiet), [(H, 0, s(7.6))]);
        let switched = vec![(E, 0, s(4.)), (B, s(4.), s(6.4))];
        assert_eq!(without_strays(switched.clone(), all), switched);
    }

    #[test]
    fn a_stretch_with_no_common_words_of_either_language_keeps_the_one_it_has() {
        use Language::{Bangla as B, Hindi as H};
        for (a, b) in [(B, H), (H, B)] {
            assert!(!is_rather([(a, 0.), (b, 0.)]), "or it never ends");
            assert!(!is_rather([(a, 4.), (b, 4.)]) && !is_rather([(a, 4.), (b, 0.)]));
            assert!(is_rather([(a, 0.), (b, 4.)]));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_never_answers_is_stopped() {
        let mut process = Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("cat");
        let (ask, answers) = (process.stdin.take().expect("its input"), process.stdout.take().expect("its output"));
        let process = Arc::new(Mutex::new(process));
        let mut helper = Helper { process, ask: BufWriter::new(ask), answers: BufReader::new(answers) };
        let began = Instant::now();
        let answer = helper.within(Duration::from_millis(200), |helper| receive_answer(&mut helper.answers));
        assert!(answer.is_err() && began.elapsed() < Duration::from_secs(5));
        // its output closes a moment before it has ended
        let ended = helper.process.lock().expect("the helper").wait().expect("its end");
        assert!(!ended.success() && !helper.is_alive());
    }

    #[test]
    fn a_dictation_is_english_only_when_every_other_model_wrote_english_letters() {
        let told = |wrote: &[&str]| english_by_letters(wrote.iter().copied());
        assert_eq!(told(&["Send the report today", "send the report today"]), Some(true));
        assert_eq!(told(&["আমি report টা পাঠাব", "ami report ta pathabo"]), Some(false));
        assert_eq!(told(&["", "Send it"]), Some(true), "one that heard nothing has no say");
        assert_eq!(told(&["", "12 …"]), None);
    }

    #[test]
    fn windows_go_by_whisper_for_english_and_voxlingua_for_the_rest() {
        let all = Language::ALL;
        let heard = |pairs: &[(&str, f32)]| pairs.iter().map(|(c, p)| (c.to_string(), *p)).collect::<Vec<_>>();
        assert_eq!(window_language(&all, Some(0.8), &[]), Some(Language::English));
        assert_eq!(window_language(&all, Some(0.3), &heard(&[("bn", 0.9)])), None);
        assert_eq!(window_language(&all, Some(0.01), &heard(&[("as", 0.59), ("bn", 0.12)])), Some(Language::Bangla));
        assert_eq!(window_language(&all, Some(0.2), &heard(&[("ur", 0.56), ("hi", 0.44)])), Some(Language::Hindi));
        assert_eq!(window_language(&all, Some(0.01), &heard(&[("sl", 0.72), ("bn", 0.05)])), None);
        let english_bangla = [Language::English, Language::Bangla];
        assert_eq!(window_language(&english_bangla, Some(0.1), &[]), Some(Language::Bangla));
        // Hindi with English in it, heard as its neighbours
        assert_eq!(window_language(&all, Some(0.03), &heard(&[("sd", 0.69), ("hi", 0.17)])), Some(Language::Hindi));
        assert_eq!(window_language(&all, Some(0.1), &heard(&[("pa", 0.52), ("hi", 0.2)])), Some(Language::Hindi));
    }

    #[test]
    fn a_short_recording_goes_by_how_common_its_words_are() {
        use Language::*;
        // "ধন্যবাদ": only Bangla's model wrote a word
        assert_eq!(pick_short(&[(English, 0.), (Bangla, 5.7), (Hindi, 5.2)], Some(0.12), English), Bangla);
        // "Delete that.": Whisper isn't sure, the words are
        assert_eq!(pick_short(&[(English, 5.6), (Bangla, 3.4), (Hindi, 2.2)], Some(0.19), Bangla), English);
        // "up" heard as अब by Hindi's model: Whisper is sure
        assert_eq!(pick_short(&[(English, 6.4), (Bangla, 0.), (Hindi, 6.5)], Some(0.6), Hindi), English);
        // আচ্ছা and अच्छा: the language before
        assert_eq!(pick_short(&[(English, 5.4), (Bangla, 4.8), (Hindi, 5.7)], Some(0.0), Bangla), Bangla);
        assert_eq!(pick_short(&[(English, 5.4), (Bangla, 4.8), (Hindi, 5.7)], Some(0.0), Hindi), Hindi);
        // the language before wrote nothing
        assert_eq!(pick_short(&[(English, 0.), (Bangla, 0.), (Hindi, 6.3)], None, English), Hindi);
    }

    #[test]
    fn a_short_dictation_in_rare_english_words_is_english_and_ties_keep_the_language_before() {
        use Language::*;
        let all = [English, Bangla, Hindi];
        let rare = voice_core::common_words::english_commonness("telepathically.");
        // "telepathically": no model wrote a common word, the English one a real word
        assert_eq!(
            pick_dictation(&[(English, rare), (Bangla, 0.), (Hindi, 0.)], &[English], &all, Some(0.), Bangla),
            English
        );
        // with the chime silenced, Bangla's and Hindi's models wrote a little word after its sounds, as common: still
        // English, as what they wrote is mostly sounds, whatever the language before
        let (bangla, hindi) = ("টালিপ্যাথিকাল দি", "टेलीपैथिकल दी");
        assert!(!mostly_words(bangla, Bangla) && !mostly_words(hindi, Hindi));
        let scores = [(English, rare), (Bangla, commonness(bangla, Bangla)), (Hindi, commonness(hindi, Hindi))];
        for before in all {
            assert_eq!(pick_dictation(&scores, &[English], &all, Some(0.01), before), English, "{before:?}");
        }
        // "Illiteracy", as "এ literacy" in Bangla: এ is a word, and English in its letters doesn't count, so the
        // commoner Bangla stays, unless English was the language before
        let rare = voice_core::common_words::english_commonness("Illiteracy");
        let (words, scores) = ([English, Bangla], [(English, rare), (Bangla, 3.3), (Hindi, 0.)]);
        assert!(mostly_words("এ literacy", Bangla));
        assert_eq!(pick_dictation(&scores, &words, &all, Some(0.29), Hindi), Bangla);
        assert_eq!(pick_dictation(&scores, &words, &all, Some(0.29), English), English);
        // nobody wrote a known word: the language before, not the last
        assert_eq!(pick_dictation(&[(English, 0.), (Bangla, 0.), (Hindi, 0.)], &[], &all, Some(0.2), English), English);
        assert_eq!(pick_dictation(&[(English, 0.), (Bangla, 0.), (Hindi, 0.)], &[], &all, Some(0.2), Bangla), Bangla);
        // unless its model wrote nothing at all
        assert_eq!(pick_dictation(&[(English, 0.), (Bangla, 0.), (Hindi, 0.)], &[], &[Hindi], None, English), Hindi);
        // আচ্ছা and अच्छा, English as close and real: the language before still
        assert!(mostly_words("আচ্ছা", Bangla) && mostly_words("अच्छा", Hindi) && mostly_words("কেমন আছো", Bangla));
        let scores = [(English, 5.4), (Bangla, 4.8), (Hindi, 5.7)];
        assert_eq!(pick_dictation(&scores, &all, &all, Some(0.), Bangla), Bangla);
        assert_eq!(pick_dictation(&scores, &all, &all, Some(0.), Hindi), Hindi);
        // Whisper sure it's English
        assert_eq!(
            pick_dictation(&[(English, 6.4), (Bangla, 0.), (Hindi, 6.5)], &all, &all, Some(0.6), Hindi),
            English
        );
    }

    #[test]
    fn names_and_numbers_dont_keep_a_dictation_from_being_english() {
        use Language::*;
        let all = [English, Bangla, Hindi];
        let theirs = ["Shihab".to_string(), "Priya Sen".to_string()];
        assert!(mostly_english("Call Shihab.", &theirs) && mostly_english("Priya", &theirs));
        assert!(mostly_english("Send 25 to Priya.", &theirs) && mostly_english("2025", &[]));
        assert_eq!(english_counted("Call Shihab at 5.", &theirs), ["call", "at"]);
        // most real, not all; nor none
        assert!(mostly_english("Send it, Rahim.", &[]));
        assert!(!mostly_english("Gamo macho.", &[]) && !mostly_english("", &[]));
        // "Call Shihab" after English, Bangla's reading as close: English
        assert_eq!(
            pick_dictation(&[(English, 5.), (Bangla, 5.6), (Hindi, 0.)], &all, &all, Some(0.2), English),
            English
        );
        // English, as close as Bangla was before, doesn't win over a commoner Hindi word: अच्छा, not "Yeah."
        let scores = [(English, 5.4), (Bangla, 3.), (Hindi, 5.7)];
        assert_eq!(pick_dictation(&scores, &all, &all, Some(0.), Bangla), Hindi);
    }

    /// The chime as the microphone hears it, `at` seconds in: its 48 kHz notes taken down to 16 kHz, quieter.
    fn chime_at(samples: &mut [f32], at: f32) {
        let wav = include_bytes!("../sounds/start.wav");
        let chime = wav[44..].as_chunks::<2>().0.iter().map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.);
        let from = (at * voice_core::session::SAMPLE_RATE as f32) as usize;
        for (sample, chime) in samples[from..].iter_mut().zip(chime.step_by(3)) {
            *sample += chime * 0.3;
        }
    }

    /// Quiet noise, the same each time, `loud` at most.
    fn noise(len: usize, loud: f32) -> Vec<f32> {
        let mut seed = 7u32;
        (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 24) as f32 * 2. * loud - loud
            })
            .collect()
    }

    /// Something like a voice: a hum at 150 Hz with its overtones.
    fn voice(samples: &mut [f32], from: f32, loud: f32) {
        let rate = voice_core::session::SAMPLE_RATE as f32;
        for (at, sample) in samples.iter_mut().enumerate().skip((from * rate) as usize) {
            let t = at as f32 / rate;
            *sample +=
                (1..20).map(|k| (2. * std::f32::consts::PI * 150. * k as f32 * t).sin() / k as f32).sum::<f32>() * loud;
        }
    }

    #[test]
    fn the_chime_is_cut_off_where_its_heard_and_nowhere_else() {
        let second = voice_core::session::SAMPLE_RATE;
        // as in dictations kept on 18 Dec: from 0.1 s, rung out by about 0.45 s
        let mut samples = noise(2 * second, 0.003);
        chime_at(&mut samples, 0.1);
        let end = chime_end(&samples).expect("heard");
        assert!((second * 2 / 5..second * 3 / 5).contains(&end), "{end}");
        // none: a dictation that began without it (sounds off, a meeting on, a time left from one thrown away)
        assert_eq!(chime_end(&noise(2 * second, 0.003)), None);
        assert_eq!(chime_end(&vec![0.; second]), None);
        // talking from the start, over it: nothing cut, so a quick "yes" isn't lost
        let mut over = noise(2 * second, 0.003);
        chime_at(&mut over, 0.1);
        voice(&mut over, 0.05, 0.1);
        assert_eq!(chime_end(&over), None);
        // a word at its notes isn't it: too short
        let mut word = noise(2 * second, 0.003);
        for (at, sample) in word.iter_mut().enumerate().skip(1600).take(960) {
            *sample += (2. * std::f32::consts::PI * 523.25 * at as f32 / second as f32).sin() * 0.1;
        }
        assert_eq!(chime_end(&word), None);
        // it starts in the first 0.3 s, or it's another sound
        let mut late = noise(2 * second, 0.003);
        chime_at(&mut late, 0.5);
        assert_eq!(chime_end(&late), None);
    }

    #[test]
    fn wake_word_sentences_and_old_chimes_are_left_alone() {
        let (now, second) = (Instant::now(), voice_core::session::SAMPLE_RATE);
        let ago = |seconds: f32| now - Duration::from_secs_f32(seconds);
        // the wake word's sentences, never; dictations and their pieces, if it's heard
        assert!(WAKE_TAKES.contains(&((1 << 48) + 3)));
        assert!(!WAKE_TAKES.contains(&12) && !WAKE_TAKES.contains(&((1 << 52) + 1)));
        // a 2 s dictation as it ends; a first piece sent 4.5 s after its end; a piece read again whole, later
        assert!(
            lately(ago(2.), 2 * second, now) && lately(ago(7.), 3 * second, now) && lately(ago(9.), 2 * second, now)
        );
        // a chime long before, or after it ended (the wake word's, before the dictation it starts)
        assert!(!lately(ago(30.), 2 * second, now));
        assert!(!lately(now + Duration::from_millis(300), 2 * second, now));
    }

    #[test]
    fn whisper_says_english_and_the_rest_go_by_their_chances() {
        use Language::*;
        let long = SPOT_FROM * 2;
        let all = [English, Bangla, Hindi];
        let vox = [("as".to_string(), 0.6), ("bn".to_string(), 0.3), ("hi".to_string(), 0.1)];
        assert_eq!(decide(&all, Some(0.44), &vox, long, Bangla), [English, Bangla, Hindi]);
        assert_eq!(decide(&all, Some(0.23), &vox, long, English), [Bangla, Hindi, English]);
        assert_eq!(decide(&[English, Hindi], Some(0.1), &[], long, English), [Hindi, English]);
        assert_eq!(decide(&all, None, &vox, long, English), [English, Bangla, Hindi], "no Whisper: as before");
        assert_eq!(decide(&all, None, &vox, long, Hindi), [Bangla, Hindi, English]);
        assert_eq!(decide(&[Bangla, Hindi], None, &vox, long, Hindi), [Bangla, Hindi]);
    }

    #[test]
    fn bangla_and_hindi_go_by_their_own_words_not_english_in_their_letters() {
        let hindi = known_words("आई हैव फिनिश द रिपोर्ट टू नाइट लेकिन कल सुबह थोड़ा लेट आऊगा", Language::Hindi);
        let bangla = known_words("আই হব ফিনিশ তে রিপোর্টো তো নাইটলেকিন কাল সুবহ তোরা লেট আগা", Language::Bangla);
        assert!(hindi > bangla + NEAR, "{hindi} {bangla}");
        assert_eq!(own_words("मैं अभी घर से निकल रहा हूँ आई शुड बी देयर इन ट्वेंटी मिनट्स", Language::Hindi).1, 14);
        assert!(own_words("मैं अभी घर से निकल रहा हूँ आई शुड बी देयर इन ट्वेंटी मिनट्स", Language::Hindi).0 >= 5);
    }

    #[test]
    fn answers_arrive_as_sent() {
        for answer in [Ok("আস্তে, okay".to_string()), Err(ReadError::ModelMissing), Err(ReadError::Failed)] {
            let mut pipe = Vec::new();
            send_answer(&mut pipe, &answer, Language::Bangla).unwrap();
            assert_eq!(receive_answer(&mut pipe.as_slice()).unwrap(), (answer, Language::Bangla));
            assert!(receive_answer(&mut &pipe[..pipe.len() - 1]).is_err(), "cut short");
        }
    }
}
