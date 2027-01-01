// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

//! Meeting notes: the microphone (You) and the Mac's own sound (Them), each cut into sentences by its own silence
//! filter, read by the speech helper, and kept as a live transcript in a Markdown file.
//!
// The two tracks and their names come from Yogurt (app/src/main/capture.ts and meeting.ts).
// Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).

use crate::{
    call_names::CallNames,
    kept_audio::{Kept, KeptAudio},
    meeting_bar::Others,
    meetings_window::notes::{
        HeardTwice, Notes, Section, Turn, own_section, parse, unfinished, with_call, with_invited, with_length,
        with_place, with_turns_before, write_whole,
    },
    mic::{Mic, Microphone},
    reader::Spoken,
    system_audio::SystemAudio,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};
use voice_core::{
    Language, Millis,
    calls::{CallApp, CallPlace},
    echo_detect::EchoDetector,
    known_voices::{KnownVoices, steady},
    names::{Names, Said},
    roman::romanize,
    session::{Problem, SAMPLE_RATE, TakeId},
    silent_mic::SilentMic,
    transcript::{Line, Track, Transcript, clock},
    voices::{SAME_PERSON, Voices},
};
use voice_notes::meeting::InCall;
use voice_speech::{
    Heard, Listener, Models, Voiceprints,
    regroup::{join_short, pieces as print_pieces, regroup_lines},
};

/// The Mac's sound is starting, perhaps waiting on macOS.
static STARTING: AtomicBool = AtomicBool::new(false);

/// What the Meetings window did to a meeting still being recorded.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Title(String),
    /// What the person wrote themselves, a line each.
    Mine(Vec<String>),
    Deleted,
}

/// The notes file being recorded now, until its meeting is done with.
static RECORDING: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Changes to it from the Meetings window. The recording rewrites its notes as it goes, so it takes these up
/// itself, instead of each side writing the file and undoing the other.
static CHANGES: Mutex<Vec<(PathBuf, Change)>> = Mutex::new(Vec::new());

/// Whether the meeting in this file is still being recorded.
pub fn recording(file: &Path) -> bool {
    RECORDING.lock().is_ok_and(|now| now.as_deref() == Some(file))
}

/// What each side, you and the other, has said so far of a sentence not yet ended, while a meeting is recorded: shown
/// in grey in the Meetings window, never written to the notes.
static LIVE: Mutex<[Option<String>; 2]> = Mutex::new([None, None]);

/// What each side of the meeting being recorded has said so far of a sentence not yet ended.
pub fn live_now() -> [Option<String>; 2] {
    LIVE.lock().map(|live| live.clone()).unwrap_or_default()
}

/// The file of the meeting being recorded, if one is.
pub fn recording_now() -> Option<PathBuf> {
    RECORDING.lock().ok()?.clone()
}

/// Tells the meeting recording in this file of a new title, or that it was deleted.
pub fn change(file: &Path, change: Change) {
    if let Ok(mut changes) = CHANGES.lock() {
        changes.push((file.to_path_buf(), change));
    }
}

/// A sentence so far is read once it's this long, 1 s,
const LIVE_FROM: usize = SAMPLE_RATE;
/// about this often,
const LIVE_EVERY_MS: Millis = 1_000;
/// when it has gone on by this much since, 0.5 s;
const LIVE_MORE: usize = SAMPLE_RATE / 2;
/// and only its last 15 s.
const LIVE_LONGEST: usize = 15 * SAMPLE_RATE;

/// A side's place in arrays of two: you, then the other side.
fn side(track: Track) -> usize {
    usize::from(track == Track::Them)
}

/// When a side's sound began, its first `samples` having come by `now`. Not when the app got round to them: the
/// microphone takes a moment to open, and the Mac's sound waits while the models load, which put the two a third of a
/// second apart for a whole meeting, the microphone's copy of the other side before the other side: no echo was found.
fn began(now: Millis, samples: usize) -> Millis {
    now.saturating_sub(samples as Millis * 1_000 / SAMPLE_RATE as Millis)
}

/// Nothing comes while the microphone is changed. Sound is placed by counting it, so silence has to make up for that, or
/// everything after would be too early, and the two sides out of step.
#[derive(Debug, Default)]
struct InStep {
    /// It was just changed: how much was missed shows once the new one's sound comes.
    changed: bool,
    /// Samples of silence still to make up,
    owed: u64,
    /// and the new one's sound, until they are.
    waiting: Vec<f32>,
}

impl InStep {
    /// Made up this much at a time, 5 s: hours of it at once would hold the app up.
    const AT_ONCE: u64 = 5 * SAMPLE_RATE as u64;

    /// The sound to take in now, for what came in by `now`. `from` and `heard`: when this side began, and how many
    /// samples were taken in since.
    fn next(&mut self, mine: Vec<f32>, now: Millis, from: Option<Millis>, heard: u64) -> Vec<f32> {
        if self.changed && !mine.is_empty() {
            self.changed = false;
            if let Some(from) = from {
                let taken = heard + self.owed + self.waiting.len() as u64;
                let have = from + taken * 1_000 / SAMPLE_RATE as u64;
                self.owed += began(now, mine.len()).saturating_sub(have) * SAMPLE_RATE as u64 / 1_000;
            }
        }
        if self.owed == 0 && self.waiting.is_empty() {
            return mine;
        }
        self.waiting.extend(mine);
        let silence = self.owed.min(Self::AT_ONCE);
        self.owed -= silence;
        let mut sound = vec![0.; silence as usize];
        if self.owed == 0 {
            sound.append(&mut self.waiting);
        }
        sound
    }
}

/// A sentence's sound cut at these times, each piece with the sample it starts at. The sentence starts at sample `start`,
/// `start_ms` into the meeting.
fn pieces(start: u64, samples: Vec<f32>, cuts: &[i64], start_ms: i64) -> Vec<(u64, Vec<f32>)> {
    let per_ms = SAMPLE_RATE / 1_000;
    let mut rest = samples;
    let mut done = 0;
    let mut cut = Vec::new();
    for &ms in cuts {
        let at = usize::try_from(ms - start_ms).unwrap_or(0) * per_ms;
        if at <= done || at >= done + rest.len() {
            continue;
        }
        let after = rest.split_off(at - done);
        cut.push((start + done as u64, std::mem::replace(&mut rest, after)));
        done = at;
    }
    cut.push((start + done as u64, rest));
    cut
}

/// How loud this is, 0 to 1, spread out as ears do.
fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.;
    }
    ((samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt() * 4.).sqrt().min(1.)
}

/// Why no notes are being taken.
#[derive(Debug)]
pub enum NotStarted {
    Microphone(Problem),
    Other(String),
}

/// A microphone that sends nothing at all for this long, 2 s, is gone (AirPods put away): the one there is now is opened,
const GONE_AFTER_MS: Millis = 2_000;
/// and tried again no sooner than this, 5 s, while none is there.
const REOPEN_EVERY_MS: Millis = 5_000;

/// Whether to open the microphone again, at meeting time `at`: nothing at all came from it since `sent_at`, and it wasn't
/// last tried at `tried_at`. A muted one still sends silence, so it isn't opened again.
fn gone(sent_at: Millis, tried_at: Option<Millis>, at: Millis) -> bool {
    at >= sent_at + GONE_AFTER_MS && tried_at.is_none_or(|tried| at >= tried + REOPEN_EVERY_MS)
}

/// A meeting is settled in Bangla or Hindi by its last lines that weren't English, at most this many,
const LATELY: usize = 20;
/// at least this many,
const SETTLED_LEAST: usize = 5;
/// and this share of them: a few misheard don't unsettle it, and people who do switch soon have.
const SETTLED_SHARE: f64 = 0.8;

fn settled(lately: &VecDeque<Language>) -> Option<Language> {
    let needed = SETTLED_SHARE * lately.len() as f64;
    [Language::Bangla, Language::Hindi]
        .into_iter()
        .find(|l| lately.len() >= SETTLED_LEAST && lately.iter().filter(|heard| *heard == l).count() as f64 >= needed)
}

/// Of a meeting's last lines, as many as [`LATELY`], at least this many, and [`SETTLED_SHARE`] of them in English:
/// it's settled in English.
const ENGLISH_LEAST: usize = 10;

fn settled_in_english(lines: &VecDeque<Language>) -> bool {
    let english = lines.iter().filter(|heard| **heard == Language::English).count();
    lines.len() >= ENGLISH_LEAST && english as f64 >= SETTLED_SHARE * lines.len() as f64
}

/// How much further than its kept sound a meeting's notes may go for it to be read again from it.
const SOUND_SHORT_MS: Millis = 30_000;

/// Its sentences' take ids, apart from dictations' and the wake word's.
const FIRST_TAKE: TakeId = 2 << 48;
/// Its sentences' take ids when it's read again from its kept sound, apart from those of one going on.
const AGAIN_TAKE: TakeId = 3 << 48;
/// Said where the notes say why only your side is there.
pub use voice_notes::meeting::ONLY_YOURS;
/// How long macOS's question about System Audio Recording may go unanswered, 8 s, before the notes say so.
const ANSWER_WITHIN: Millis = 8_000;
const NOT_ANSWERED: &str = "macOS hadn’t yet answered about recording the Mac’s sound, so the other side wasn’t \
                            recorded. Take notes again to get it.";
/// The heading over how many sentences couldn't be read: made again each time, so read again it goes.
const NOT_ALL_READ: &str = "Not all of it was read";
/// Sentence numbers for meetings, from one count for the app's whole run: an answer for a meeting that ended, come
/// late, isn't taken for one of the next meeting's.
static LIVE_TAKES: AtomicU64 = AtomicU64::new(FIRST_TAKE);
static AGAIN_TAKES: AtomicU64 = AtomicU64::new(AGAIN_TAKE);
/// The notes before it was read again, kept beside its sound.
/// The notes before it was read again, kept beside its sound: this, then numbered, so none is written over.
const BEFORE_AGAIN: &str = "notes before reading again";

/// How often notes that couldn't be written are tried again.
const SAVE_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the meeting with these notes was transcribed again before: its notes from then are beside its sound.
pub fn read_again_before(notes: &Path) -> bool {
    crate::kept_audio::folder(notes).is_some_and(|folder| folder.join(format!("{BEFORE_AGAIN}.md")).is_file())
}

/// A sentence with the speech helper.
struct Reading {
    track: Track,
    start_ms: Millis,
    end_ms: Millis,
    /// The voice on the other side it joined live, and its voiceprint.
    voice: Option<usize>,
    print: Option<Vec<f32>>,
    /// A long line's voiceprint for each of its pieces, with how long each is; empty for a short one.
    in_pieces: Vec<(Vec<f32>, u64)>,
}

/// Kept sound being read again, as if it were heard now.
struct Replay {
    kept: Kept,
    /// Meeting time read up to, and where the sound ends.
    at: Millis,
    end: Millis,
    ended: bool,
}

pub struct Meeting {
    /// None when it's read again from its kept sound.
    mic: Option<Mic>,
    /// Whether it sends anything at all.
    silent_mic: SilentMic,
    /// Meeting time when the microphone last sent sound, even silence, and when it was last opened again for sending none.
    mic_sent_at: Millis,
    mic_tried_at: Option<Millis>,
    silent: bool,
    in_step: InStep,
    /// The loudest of both sides since it was last asked.
    loudest: f32,
    /// None when the Mac's sound can't be recorded: the microphone alone still makes notes.
    system: Option<SystemAudio>,
    /// The Mac's sound, still starting: the first time, macOS waits for the person to allow it.
    system_coming: Option<Receiver<Result<SystemAudio, String>>>,
    /// Why the other side isn't being written down, to say so in the notes.
    system_problem: Option<String>,
    /// As System Audio Recording is turned off for Loudpaper.
    system_off: bool,
    /// Meeting time when each side's sound started, as its silence filter counts from there; None until some comes.
    from: [Option<Millis>; 2],
    listeners: [Listener; 2],
    /// The app's clock when it started: meeting time counts from here.
    started: Millis,
    /// How long it has run; once stopped, how long it ran.
    ran: Millis,
    transcript: Transcript,
    /// Tells the other side's voices apart; None without its model.
    prints: Option<Voiceprints>,
    voices: Voices,
    /// The voice of each of the other side's lines, by when it started.
    voice_of: HashMap<Millis, usize>,
    /// Whether the voices were told apart again with everything heard, which settles who they are.
    regrouped: bool,
    /// Telling them apart again at the meeting's end, on its own thread.
    regrouping: Regrouping,
    /// Reads the call's window for who is talking, when it's one that can be read.
    call_names: Option<CallNames>,
    /// What it has shown so far.
    names: Names,
    /// Hears whether the other side's voice reaches the microphone, to leave its copies out.
    echo: EchoDetector,
    /// Samples heard so far on each side, to place them on meeting time.
    heard: [u64; 2],
    /// Sentences with the helper: their side, times, and voice and voiceprint on the other side.
    reading: HashMap<TakeId, Reading>,
    /// The other side's voiceprints by when their line started, to tell the voices apart again at the end.
    heard_prints: HashMap<Millis, Vec<f32>>,
    /// The long ones' prints piece by piece, by when they started: two people can follow each other inside one.
    heard_pieces: HashMap<Millis, Vec<(Vec<f32>, u64)>>,
    /// The language each side last spoke, you and the other side: a sentence too short to tell is likeliest that.
    spoke: [Language; 2],
    /// The language last spoken on either side.
    spoke_last: Language,
    /// The languages of the last lines that weren't English, either side's.
    lately: VecDeque<Language>,
    /// The languages of its last lines, English too.
    last_lines: VecDeque<Language>,
    /// Whether Hindi and Bangla are written in English letters in the notes, as the Output setting has them.
    roman: (bool, bool),
    /// When each side's sentence so far was last sent to be read, and how long it was.
    live_asked: [(Millis, usize); 2],
    /// How many sentences each side has ended: words read of one before don't show in the next.
    ended: [u64; 2],
    /// Where its sentence numbers come from.
    takes: &'static AtomicU64,
    file: PathBuf,
    title: String,
    /// What the person wrote themselves.
    mine: Vec<String>,
    /// Deleted in the Meetings window while still going: not written again.
    deleted: bool,
    /// Keeps its sound, when that's turned on.
    audio: Option<KeptAudio>,
    /// Its sound was to be kept and couldn't be, not yet said.
    no_room: bool,
    /// Its kept sound, when it's read again from that.
    replay: Option<Replay>,
    /// Read again: the notes it takes the place of, while `file` is where it's written meanwhile.
    real: Option<PathBuf>,
    /// The other side's turns in the notes before, when each was and its name if it had one.
    old_names: Vec<(Millis, Millis, Option<String>)>,
    /// The others invited, from the calendar: the notes keep them, for the summary to spell their names.
    invited: Vec<String>,
    /// The app the call is in, as its notes keep it.
    place: Option<CallPlace>,
    /// When the browser the call is in last had the microphone.
    call_had_mic: Option<Millis>,
    /// When the call was, from the notes before, for one read again.
    call: InCall,
    /// The voices remembered from other meetings, and the names given here by them: those aren't learned again.
    known: KnownVoices,
    recognised: Vec<String>,
    /// Other sections of the notes before, to keep, as written.
    other: String,
    /// Every sentence in, and the voices told apart: notes no longer said to be still being recorded.
    over: bool,
    /// Read again from notes of a meeting whose recording stopped before the meeting did.
    cut_short: bool,
    /// What it had before it was gone on with.
    before: Option<Before>,
    /// Sentences the speech helper couldn't read.
    misread: usize,
    /// When its notes couldn't be written, the last time they were; and whether that's been said.
    unsaved: Option<std::time::Instant>,
    unsaved_said: bool,
}

impl Drop for Meeting {
    fn drop(&mut self) {
        if self.mic.is_some()
            && let Ok(mut live) = LIVE.lock()
        {
            *live = [None, None];
        }
        if let Ok(mut now) = RECORDING.lock()
            && now.as_deref() == Some(self.file.as_path())
        {
            *now = None;
        }
    }
}

impl Meeting {
    pub fn start(models: &Models, folder: &Path, title: String, now: Millis) -> Result<Self, NotStarted> {
        fs::create_dir_all(folder).map_err(|error| NotStarted::Other(format!("{}: {error}", folder.display())))?;
        let file = folder.join(format!("{}.md", title.replace([':', '/'], "-")));
        Self::listening(models, file, title, None, now)
    }

    /// Goes on with the meeting in this file, as after the app closed during it: what's said from here on is added to
    /// its notes, which stay as they are.
    pub fn go_on(models: &Models, file: &Path, now: Millis) -> Result<Self, NotStarted> {
        let text = fs::read_to_string(file).map_err(|error| NotStarted::Other(format!("its notes: {error}")))?;
        let title = file.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Self::listening(models, file.to_path_buf(), title, Some(parse(&text)), now)
    }

    fn listening(
        models: &Models,
        file: PathBuf,
        title: String,
        before: Option<Notes>,
        now: Millis,
    ) -> Result<Self, NotStarted> {
        let mic = Mic::open().map_err(NotStarted::Microphone)?;
        // never on the app's own thread: asking for System Audio Recording holds up whoever starts it. Only one start
        // waits at a time; one left over from an earlier meeting just ends when macOS answers.
        let (started, system_coming) = channel();
        let asked = ["allowed", "turned off", "not asked yet"].get(crate::system_audio::permission() as usize);
        eprintln!("meeting: System Audio Recording is {}", asked.unwrap_or(&"unknown"));
        if STARTING.swap(true, Ordering::SeqCst) {
            eprintln!("meeting: still waiting for macOS to answer about System Audio Recording");
        } else {
            thread::spawn(move || {
                let system = SystemAudio::start();
                STARTING.store(false, Ordering::SeqCst);
                let _ = started.send(system);
            });
        }
        let mut meeting = Self::new(models, file, title, Some(mic), now)?;
        meeting.system_coming = Some(system_coming);
        if let Some(notes) = before {
            meeting.take_over(notes);
        }
        if let Ok(mut now) = RECORDING.lock() {
            *now = Some(meeting.file.clone());
        }
        meeting.save();
        Ok(meeting)
    }

    fn new(models: &Models, file: PathBuf, title: String, mic: Option<Mic>, now: Millis) -> Result<Self, NotStarted> {
        let listener = || {
            Listener::new(models, None).map_err(|error| {
                eprintln!("silence filter: {error}");
                NotStarted::Microphone(Problem::ModelMissing)
            })
        };
        Ok(Self {
            mic,
            silent_mic: SilentMic::new(now),
            mic_sent_at: 0,
            mic_tried_at: None,
            silent: false,
            in_step: InStep::default(),
            loudest: 0.,
            system: None,
            system_coming: None,
            system_problem: None,
            system_off: false,
            from: [None, None],
            listeners: [listener()?, listener()?],
            started: now,
            ran: 0,
            transcript: Transcript::default(),
            prints: Voiceprints::new(models).inspect_err(|error| eprintln!("meeting: no speaker names: {error}")).ok(),
            voices: Voices::default(),
            voice_of: HashMap::new(),
            regrouped: false,
            regrouping: Regrouping::NotBegun,
            call_names: None,
            names: Names::default(),
            echo: EchoDetector::new(),
            heard: [0, 0],
            reading: HashMap::new(),
            heard_prints: HashMap::new(),
            heard_pieces: HashMap::new(),
            spoke: [Language::English; 2],
            spoke_last: Language::English,
            lately: VecDeque::new(),
            last_lines: VecDeque::new(),
            roman: (false, false),
            live_asked: [(0, 0); 2],
            ended: [0, 0],
            takes: &LIVE_TAKES,
            file,
            title,
            mine: Vec::new(),
            deleted: false,
            audio: None,
            no_room: false,
            replay: None,
            real: None,
            old_names: Vec::new(),
            invited: Vec::new(),
            place: None,
            call_had_mic: None,
            call: InCall::default(),
            known: crate::voices::known(),
            recognised: Vec::new(),
            other: String::new(),
            over: false,
            cut_short: false,
            before: None,
            misread: 0,
            unsaved: None,
            unsaved_said: false,
        })
    }

    /// What its notes had is kept: the title, what was said and what the person wrote.
    fn take_over(&mut self, notes: Notes) {
        self.before = Some(Before::new(&notes, crate::kept_audio::ends_at(&self.file)));
        self.invited = notes.invited;
        self.place = notes.place;
        self.mine = notes.mine;
        self.other = sections(&notes.sections, &[ONLY_YOURS]);
        if let Some(title) = notes.title {
            self.title = title;
        }
    }

    /// The meeting with these notes, to be read again from the sound kept of it, as it was read while it went on: fed
    /// to it with [`Self::replay`]. Its title, the person's own notes and the names of who spoke are kept.
    pub fn again(models: &Models, file: &Path, kept: Kept) -> Result<Self, String> {
        let text = fs::read_to_string(file).map_err(|error| format!("its notes: {error}"))?;
        let notes = parse(&text);
        crate::kept_audio::folder(file).ok_or("no folder for its sound")?;
        let title = notes.title.clone().or_else(|| Some(file.file_stem()?.to_string_lossy().into_owned()));
        // written meanwhile where nothing else is, and only put in place once it's all read
        let meanwhile = std::env::temp_dir().join(format!("loudpaper-again-{}.md", std::process::id()));
        let mut meeting =
            Self::new(models, meanwhile, title.unwrap_or_default(), None, 0).map_err(|error| format!("{error:?}"))?;
        let ms = |samples: u64| samples * 1_000 / SAMPLE_RATE as u64;
        let ends = [Track::Me, Track::Them].map(|track| kept.from[side(track)] + ms(kept.samples(track)));
        let end = ends.into_iter().max().unwrap_or(0);
        // kept only until the disk was nearly full: the rest of the meeting would go
        if let Some(last) = notes.turns.iter().map(|turn| turn.at).max()
            && last > end + SOUND_SHORT_MS
        {
            return Err(format!(
                "its sound was only kept up to {}, and the notes go on to {}, so they stay as they were",
                clock(end),
                clock(last)
            ));
        }
        meeting.ran = notes.ran.unwrap_or(0).max(end);
        meeting.from = kept.from.map(Some);
        meeting.takes = &AGAIN_TAKES;
        meeting.mine = notes.mine.clone();
        meeting.old_names = old_names(&notes.turns);
        meeting.invited = notes.invited.clone();
        meeting.place = notes.place;
        meeting.call = notes.call;
        meeting.cut_short = notes.unfinished;
        let only = notes.sections.iter().find(|section| section.heading == ONLY_YOURS);
        meeting.system_problem = match only.and_then(|section| section.paragraphs.first()) {
            Some(said) => Some(said.trim_end_matches(" Only what the microphone heard is here.").to_string()),
            None if kept.samples(Track::Them) == 0 => Some("The other side’s sound wasn’t kept.".into()),
            None => None,
        };
        meeting.other = sections(&notes.sections, &[ONLY_YOURS, NOT_ALL_READ]);
        meeting.real = Some(file.to_path_buf());
        meeting.replay = Some(Replay { kept, at: 0, end, ended: false });
        Ok(meeting)
    }

    /// Read again: the kept sound fed on by `step` of meeting time, as if heard now. The sentences that ended, to read.
    pub fn replay(&mut self, step: Millis) -> Vec<(TakeId, Vec<f32>)> {
        let Some(mut replay) = self.replay.take() else { return Vec::new() };
        let mut sentences = Vec::new();
        if !replay.ended {
            replay.at += step;
            let mut heard = [Vec::new(), Vec::new()];
            for track in [Track::Me, Track::Them] {
                let n = side(track);
                let from = self.from[n].unwrap_or(0);
                let upto = replay.at.saturating_sub(from) * SAMPLE_RATE as u64 / 1_000;
                let count = upto.saturating_sub(self.heard[n]) as usize;
                let samples = match replay.kept.read(track, self.heard[n], count) {
                    Ok(samples) => samples,
                    Err(error) => {
                        eprintln!("meeting: reading its sound again: {error}");
                        Vec::new()
                    }
                };
                if samples.is_empty() {
                    continue;
                }
                let ms = from + self.heard[n] * 1_000 / SAMPLE_RATE as u64;
                self.echo.push(track, ms as i64, &samples);
                self.heard[n] += samples.len() as u64;
                heard[n] = samples;
            }
            sentences = self.listen_to(|track, listener| {
                let samples = std::mem::take(&mut heard[side(track)]);
                if samples.is_empty() { Vec::new() } else { listener.push(&samples) }
            });
            if replay.at >= replay.end {
                sentences.extend(self.listen_to(|_, listener| listener.finish()));
                replay.ended = true;
            }
        }
        self.replay = Some(replay);
        sentences
    }

    /// Read again: how far through its sound, 0 to 1, and whether all of it has been fed.
    pub fn replayed(&self) -> (f32, bool) {
        self.replay.as_ref().map_or((1., true), |r| ((r.at as f32 / r.end.max(1) as f32).min(1.), r.ended))
    }

    /// How many sentences are still with the speech helper or waiting to go to it.
    pub fn unread(&self) -> usize {
        self.reading.len()
    }

    /// Read again, every sentence in: the notes take the place of those before, which are kept beside its sound. Their
    /// file, or why they stay as they were.
    pub fn finish_again(&mut self) -> Result<PathBuf, String> {
        let real = self.real.take().ok_or("it wasn't being read again")?;
        let meanwhile = std::mem::replace(&mut self.file, real.clone());
        let _ = fs::remove_file(&meanwhile);
        if self.misread > 0 {
            return Err(format!("{} sentences couldn’t be read, so the notes stay as they were", self.misread));
        }
        if !self.has_words() {
            return Err("nothing was heard in its sound".into());
        }
        if recording(&real) {
            return Err("it’s being recorded again".into());
        }
        // renamed, its speakers named, or their own notes changed, while it was being read
        let now = fs::read_to_string(&real).map_err(|_| "its notes went while it was read again")?;
        let notes = parse(&now);
        if let Some(title) = notes.title {
            self.title = title;
        }
        self.mine = notes.mine;
        self.old_names = old_names(&notes.turns);
        self.invited = notes.invited;
        self.place = notes.place;
        let audio = crate::kept_audio::folder(&real).ok_or("no folder for its sound")?;
        let before = (1..)
            .map(|n| audio.join(if n == 1 { format!("{BEFORE_AGAIN}.md") } else { format!("{BEFORE_AGAIN} {n}.md") }))
            .find(|path| !path.exists())
            .ok_or("no name for the notes before")?;
        write_whole(&before, &now)
            .map_err(|error| format!("the notes before couldn’t be kept, so they stay: {error}"))?;
        self.regroup();
        Ok(real)
    }

    /// A sentence the speech helper couldn't read: notes read again with one missing aren't put in place, and a
    /// meeting's own notes say how many are missing.
    pub fn misread(&mut self) {
        self.misread += 1;
    }

    /// Stops waiting for the sentences still being read, as the meeting closes: they're counted as not read.
    pub fn stop_waiting(&mut self) {
        self.misread += self.reading.len();
        self.reading.clear();
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Gives the notes this title, as the calendar has the meeting: the file keeps its name.
    pub fn name(&mut self, title: &str) {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if !title.is_empty() {
            self.title = title;
            self.save();
        }
    }

    /// The call it's of is in this app; `meet` when the calendar's link says it's in Google Meet.
    pub fn is_in(&mut self, app: CallApp, meet: bool) {
        // gone on with in another app: where it began is where they'd look for it
        if self.place.is_none() {
            self.place = Some(CallPlace::of(app, meet));
            self.save();
        }
    }

    /// Who else the calendar event invited, so the notes spell their names right. Never logged.
    pub fn invite(&mut self, people: &[String]) {
        self.invited = people.to_vec();
        self.save();
    }

    /// Keeps its sound from here on: `small` to listen to again, or as it was heard, to check how it's read.
    pub fn keep_audio(&mut self, small: bool) {
        let kept = match &self.before {
            None => KeptAudio::start(&self.file, small),
            Some(before) if crate::kept_audio::has_sound(&self.file) => KeptAudio::go_on(&self.file, small, before.ran),
            // kept from here on only, it would be all there is to read the whole meeting from again
            Some(_) => return eprintln!("meeting: its sound isn't kept, as none was before"),
        };
        match kept {
            Ok(audio) => {
                eprintln!("meeting: its sound is kept too");
                self.audio = Some(audio);
            }
            Err(error) => {
                eprintln!("meeting: its sound isn't kept: {error}");
                self.no_room = true;
            }
        }
    }

    /// Whether the disk got too full to keep its sound, or the rest of it: said once.
    pub fn sound_stopped(&mut self) -> bool {
        std::mem::take(&mut self.no_room) || self.audio.as_ref().is_some_and(KeptAudio::just_filled)
    }

    /// Whether its notes can't be written to the disk: said once, until they can again.
    pub fn saving_stopped(&mut self) -> bool {
        self.unsaved.is_some() && !std::mem::replace(&mut self.unsaved_said, true)
    }

    /// Whether everything heard is in its notes on the disk, trying again now and then if it isn't.
    pub fn saved(&mut self) -> bool {
        if self.unsaved.is_some_and(|at| at.elapsed() >= SAVE_AGAIN) {
            self.save();
        }
        self.unsaved.is_none()
    }

    /// Whether its sound is kept, and if so whether to listen to again (made small) rather than as it was heard.
    pub fn keeps_audio(&self) -> Option<bool> {
        self.audio.as_ref().map(KeptAudio::is_small)
    }

    /// Done keeping its sound: what there is stays only if `keep`. Whether any was being kept.
    pub fn end_audio(&mut self, keep: bool) -> bool {
        let Some(audio) = self.audio.take() else { return false };
        if !keep {
            audio.discard();
        }
        true
    }

    /// The call is in this app: its window may show who's talking.
    pub fn names_from(&mut self, app: CallApp, now: Millis) {
        if self.call_names.as_ref().is_none_or(|names| names.app() != app) {
            self.look_at_names();
            self.call_names = CallNames::start(app, self.elapsed(now));
        }
    }

    /// The call's app has the microphone now. Only a browser's says when you left: in the other apps it's let go of by
    /// muting yourself too.
    pub fn call_has_mic(&mut self, app: CallApp, now: Millis) {
        if app.is_browser() {
            self.call_had_mic = Some(self.elapsed(now));
        }
    }

    /// When the call with others in it was, for the summary to leave out a video played before it or the room after it.
    fn when_the_call_was(&self, said: &[Said]) -> InCall {
        // gone on with: seen from here on only
        if self.real.is_some() || self.before.is_some() {
            return self.call;
        }
        let let_go = self.call_had_mic.filter(|at| at + LET_GO_MS <= self.ran);
        // someone who came while the page was out of sight would have been heard
        let heard = said.iter().any(|line| line.end_ms - line.start_ms >= KNOWN_BY_MS);
        if self.names.nobody_came() && !heard && self.system_problem.is_none() {
            return InCall { nobody_came: true, ..Default::default() };
        }
        let (from, to) = self.names.with_others(let_go);
        in_call(from, to, said)
    }

    /// Whether it was a call that nobody else joined, as its notes say.
    pub fn nobody_came(&self) -> bool {
        fs::read_to_string(&self.file).is_ok_and(|text| parse(&text).call.nobody_came)
    }

    /// Meet is behind another tab, so nobody's name can be read.
    pub fn names_covered(&self) -> bool {
        self.call_names.as_ref().is_some_and(CallNames::is_covered)
    }

    fn look_at_names(&mut self) {
        for look in self.call_names.iter().flat_map(CallNames::looks) {
            // only Meet's page has these in a browser
            if self.place == Some(CallPlace::Browser) {
                self.place = Some(CallPlace::Meet);
            }
            self.names.add(look);
        }
    }

    /// Finished sentences from both sides, to read.
    pub fn listen(&mut self, now: Millis) -> Vec<(TakeId, Vec<f32>)> {
        self.ran = self.elapsed(now);
        if let Some(coming) = &self.system_coming {
            match coming.try_recv() {
                Ok(Ok(system)) => {
                    eprintln!("meeting: hearing the Mac's sound too");
                    self.system = Some(system);
                    self.system_coming = None;
                }
                Ok(Err(error)) => {
                    eprintln!("meeting: the Mac's sound: {error}");
                    self.system_coming = None;
                    self.system_off = crate::system_audio::permission() == 1;
                    self.system_problem = Some(if self.system_off {
                        "System Audio Recording is turned off for Loudpaper. To get the other side too, turn it on in \
                         System Settings → Privacy & Security → Screen & System Audio Recording, then take notes again."
                            .into()
                    } else {
                        format!("The Mac's sound couldn't be recorded ({error}).")
                    });
                    self.save();
                }
                Err(TryRecvError::Empty) => {}
                // macOS hadn't answered an earlier meeting's question yet: this one goes without the other side
                Err(TryRecvError::Disconnected) => {
                    eprintln!("meeting: the Mac's sound wasn't ready");
                    self.system_coming = None;
                    self.system_problem = Some(NOT_ANSWERED.into());
                    self.save();
                }
            }
        }
        let mine = self.mic.as_mut().map(Mic::take).unwrap_or_default();
        self.silent = self.mic.is_some() && self.silent_mic.heard(&mine, now);
        self.open_mic_if_gone(!mine.is_empty(), now);
        let theirs = self.system.as_mut().map(SystemAudio::take).unwrap_or_default();
        self.loudest = self.loudest.max(loudness(&mine)).max(loudness(&theirs));
        let mine = self.in_step.next(mine, now.saturating_sub(self.started), self.from[0], self.heard[0]);
        let mut heard = [mine, theirs];
        for (side, (track, samples)) in [Track::Me, Track::Them].into_iter().zip(&heard).enumerate() {
            if samples.is_empty() {
                continue;
            }
            let from = *self.from[side].get_or_insert_with(|| {
                let from = began(now.saturating_sub(self.started), samples.len());
                if let Some(audio) = &self.audio {
                    audio.starts(track, from);
                }
                from
            });
            let ms = from + self.heard[side] * 1_000 / SAMPLE_RATE as u64;
            self.echo.push(track, ms as i64, samples);
            if let Some(audio) = &self.audio {
                audio.sound(track, samples);
            }
            self.heard[side] += samples.len() as u64;
        }
        self.listen_to(|track, listener| {
            let samples = std::mem::take(&mut heard[usize::from(track == Track::Them)]);
            if samples.is_empty() { Vec::new() } else { listener.push(&samples) }
        })
    }

    /// Hears the microphone chosen now, from here on.
    pub fn change_mic(&mut self, now: Millis) -> Result<(), Problem> {
        self.mic = Some(Mic::open()?);
        self.silent_mic = SilentMic::new(now);
        self.silent = false;
        self.in_step.changed = true;
        Ok(())
    }

    /// None when it's read again from its kept sound.
    /// A microphone that's gone sends nothing at all: the one there is now is opened instead, the chosen one if it's
    /// still plugged in, and the sound missed made up with silence.
    fn open_mic_if_gone(&mut self, came: bool, now: Millis) {
        let at = self.elapsed(now);
        if came || self.mic.is_none() {
            self.mic_sent_at = at;
            return;
        }
        if gone(self.mic_sent_at, self.mic_tried_at, at) {
            self.mic_tried_at = Some(at);
            match self.change_mic(now) {
                Ok(()) => eprintln!(
                    "meeting: nothing at all from the microphone for {GONE_AFTER_MS} ms, so opened {}",
                    self.mic.as_ref().map_or("none", |mic| mic.microphone().name.as_str())
                ),
                Err(problem) => eprintln!("meeting: no microphone to open again: {problem:?}"),
            }
        }
    }

    pub fn microphone(&self) -> Option<&Microphone> {
        self.mic.as_ref().map(Mic::microphone)
    }

    /// Whether the call's other side is being recorded.
    pub fn others(&self) -> Others {
        match (&self.system_problem, &self.system_coming) {
            (Some(_), _) if self.system_off => Others::Off,
            (Some(_), _) => Others::Failed,
            (None, Some(_)) if self.ran >= ANSWER_WITHIN => Others::Waiting,
            _ => Others::Heard,
        }
    }

    /// Nothing at all has come from the microphone for a while.
    pub fn is_silent(&self) -> bool {
        self.silent
    }

    /// How loud either side was since the last call, 0 to 1.
    pub fn take_loudness(&mut self) -> f32 {
        std::mem::take(&mut self.loudest)
    }

    /// Whether anyone has said anything.
    pub fn has_words(&self) -> bool {
        !self.transcript.lines().is_empty() || self.before.as_ref().is_some_and(|before| !before.turns.is_empty())
    }

    /// Sentences from each side's silence filter, numbered for the helper.
    fn listen_to(&mut self, mut hear: impl FnMut(Track, &mut Listener) -> Vec<Heard>) -> Vec<(TakeId, Vec<f32>)> {
        let mut sentences = Vec::new();
        for (track, listener) in [Track::Me, Track::Them].into_iter().zip(&mut self.listeners) {
            for heard in hear(track, listener) {
                if let Heard::Sentence { start, samples } = heard {
                    // its words come from the full read now
                    if let Ok(mut live) = LIVE.lock() {
                        live[side(track)] = None;
                    }
                    self.live_asked[side(track)] = (0, 0);
                    self.ended[side(track)] += 1;
                    let from = self.from[side(track)].unwrap_or(0);
                    let at = |sample: u64| from + sample * 1_000 / SAMPLE_RATE as u64;
                    // what's yours and what's a copy of theirs, each on its own
                    let whole = (at(start), at(start + samples.len() as u64));
                    let cuts = match track {
                        Track::Me => self.echo.cuts(whole.0 as i64, whole.1 as i64),
                        Track::Them => Vec::new(),
                    };
                    for (start, samples) in pieces(start, samples, &cuts, whole.0 as i64) {
                        let take = self.takes.fetch_add(1, Ordering::Relaxed);
                        let print =
                            if track == Track::Them { self.prints.as_ref().and_then(|p| p.of(&samples)) } else { None };
                        let voice = print.as_ref().map(|print| self.voices.add(print, SAME_PERSON));
                        let in_pieces = match (&self.prints, &print) {
                            (Some(prints), Some(_)) => {
                                let cut = print_pieces(samples.len(), SAMPLE_RATE / 1_000);
                                if cut.len() > 1 {
                                    cut.into_iter()
                                        .filter_map(|piece| {
                                            let ms = (piece.len() * 1_000 / SAMPLE_RATE) as u64;
                                            Some((prints.of(&samples[piece])?, ms))
                                        })
                                        .collect()
                                } else {
                                    Vec::new()
                                }
                            }
                            _ => Vec::new(),
                        };
                        let (start_ms, end_ms) = (at(start), at(start + samples.len() as u64));
                        self.reading.insert(take, Reading { track, start_ms, end_ms, voice, print, in_pieces });
                        sentences.push((take, samples));
                    }
                }
            }
        }
        sentences
    }

    /// Stopping: what was still being said ends here, to read like the rest. The Mac's sound stops now too.
    pub fn finish(&mut self) -> Vec<(TakeId, Vec<f32>)> {
        // for the first real calls: whether the two tracks line up as the echo check expects
        let (present, offset) = (self.echo.present(), self.echo.offset_ms());
        eprintln!(
            "meeting: echo {present}, by the words {}, {} of {} windows with both sides followed each other, tracks \
             apart by {offset:?} ms",
            self.echo.leaks() && !present,
            self.echo.windows(),
            self.echo.active()
        );
        let mut sentences = self.listen_to(|_, listener| listener.finish());
        self.system = None;
        // stopped with the question still on screen: the notes say why there's only one side
        if self.system_coming.take().is_some() && self.system_problem.is_none() && self.ran >= ANSWER_WITHIN {
            self.system_problem = Some(NOT_ANSWERED.into());
            self.save();
        }
        self.look_at_names();
        self.call_names = None;
        sentences.sort_by_key(|(take, _)| *take);
        sentences
    }

    /// Whether sentences are still with the speech helper.
    pub fn is_reading(&self) -> bool {
        !self.reading.is_empty()
    }

    pub fn owns(&self, take: TakeId) -> bool {
        self.reading.contains_key(&take)
    }

    /// Hindi and Bangla in English letters in the notes, or in their own; written again if that changed.
    pub fn set_roman(&mut self, hindi: bool, bangla: bool) {
        if self.roman != (hindi, bangla) {
            self.roman = (hindi, bangla);
            self.save();
        }
    }

    /// Each side's sentence so far, to read quickly and show before it ends: about once a second while someone talks,
    /// for a side that last spoke English (the small model knows only English).
    pub fn so_far(&mut self, now: Millis) -> Vec<(usize, u64, Vec<f32>)> {
        let now = self.elapsed(now);
        let mut asked = Vec::new();
        for side in 0..2 {
            let english = self.spoke[side] == Language::English;
            match self.listeners[side].so_far(LIVE_LONGEST).filter(|_| english) {
                Some(samples) if samples.len() >= LIVE_FROM => {
                    let (at, length) = self.live_asked[side];
                    if now >= at + LIVE_EVERY_MS && samples.len() >= length + LIVE_MORE {
                        self.live_asked[side] = (now, samples.len());
                        asked.push((side, self.ended[side], samples));
                    }
                }
                Some(_) => {}
                None => self.live_said(side, None),
            }
        }
        asked
    }

    /// The words of a side's sentence so far: shown while it's still being said.
    pub fn heard_so_far(&mut self, side: usize, sentence: u64, text: String) {
        let talking = self.listeners[side].so_far(0).is_some() && sentence == self.ended[side];
        let text = text.trim();
        self.live_said(side, (talking && !text.is_empty()).then(|| text.to_string()));
    }

    fn live_said(&mut self, side: usize, text: Option<String>) {
        if text.is_none() {
            self.live_asked[side] = (0, 0);
        }
        if let Ok(mut live) = LIVE.lock()
            && live[side] != text
        {
            live[side] = text;
        }
    }

    /// What was spoken before this sentence, to tell its language by.
    pub fn spoken(&mut self, take: TakeId) -> Spoken {
        Spoken { before: self.spoke_before(take), settled: self.settled() }
    }

    /// English goes first: a call in it still has the odd line taken for Hindi, enough of them to settle it in that.
    fn settled(&self) -> Option<Language> {
        if settled_in_english(&self.last_lines) { Some(Language::English) } else { settled(&self.lately) }
    }

    /// The language the side of this sentence last spoke. Without headphones the microphone hears the other side too:
    /// then yours is the language last spoken on either side, so a copy of theirs is read as theirs was, and matches it
    /// to be left out.
    fn spoke_before(&mut self, take: TakeId) -> Language {
        match self.reading.get(&take) {
            Some(reading) if reading.track == Track::Me && self.echo.leaks() => self.spoke_last,
            Some(reading) => self.spoke[side(reading.track)],
            None => Language::English,
        }
    }

    /// A sentence the helper read, in `language`: into the transcript, and the file.
    pub fn read(&mut self, take: TakeId, text: &str, language: Language) {
        let Some(Reading { track, start_ms, end_ms, voice, print, in_pieces }) = self.reading.remove(&take) else {
            return;
        };
        if !in_pieces.is_empty() {
            self.heard_pieces.insert(start_ms, in_pieces);
        }
        if !text.trim().is_empty() {
            self.spoke[side(track)] = language;
            self.spoke_last = language;
            self.last_lines.push_back(language);
            if self.last_lines.len() > LATELY {
                self.last_lines.pop_front();
            }
            if language != Language::English {
                self.lately.push_back(language);
                if self.lately.len() > LATELY {
                    self.lately.pop_front();
                }
            }
        }
        if let Some(print) = print {
            self.heard_prints.insert(start_ms, print);
        }
        if let Some(voice) = voice {
            self.voice_of.insert(start_ms, voice);
        }
        if let Some(audio) = &self.audio {
            audio.line(track, start_ms, end_ms, language, text);
        }
        self.transcript.add(Line { track, start_ms, end_ms, speaker: None, text: text.to_string() });
        self.save();
    }

    /// Once every sentence is in: the other side's voices told apart again with everything heard, as live each one
    /// joined the voice it was most like so far. Writes the notes for the last time, with how long it all ran.
    pub fn regroup(&mut self) {
        self.over = true;
        if let Some((starts, lines)) = self.their_prints() {
            let told = regroup_lines(&as_slices(&lines));
            self.told_apart(&starts, told);
        }
        self.save();
    }

    /// As [`Meeting::regroup`], for a meeting just over, on a thread of its own: with hundreds of lines it takes
    /// seconds, and the window would stop. [`Meeting::regroup_done`] says when it's done.
    pub fn begin_regroup(&mut self) {
        if !matches!(self.regrouping, Regrouping::NotBegun) {
            return;
        }
        self.over = true;
        self.regrouping = Regrouping::Done;
        let Some((starts, lines)) = self.their_prints() else {
            self.save();
            return;
        };
        let (tell, told) = channel();
        let begun = std::thread::Builder::new().name("regroup".into()).spawn(move || {
            let _ = tell.send(regroup_lines(&as_slices(&lines)));
        });
        match begun {
            Ok(_) => self.regrouping = Regrouping::Going(starts, told),
            Err(error) => {
                eprintln!("meeting: the voices weren't told apart again: {error}");
                self.save();
            }
        }
    }

    /// Whether the regrouping begun is done, its notes saved with it.
    pub fn regroup_done(&mut self) -> bool {
        let Regrouping::Going(_, told) = &self.regrouping else {
            return matches!(self.regrouping, Regrouping::Done);
        };
        let answer = match told.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(answer) => Some(answer),
            Err(TryRecvError::Disconnected) => None,
        };
        let Regrouping::Going(starts, _) = std::mem::replace(&mut self.regrouping, Regrouping::Done) else {
            unreachable!("going, just above")
        };
        match answer {
            Some(told) => self.told_apart(&starts, told),
            None => eprintln!("meeting: the voices weren't told apart again"),
        }
        self.save();
        true
    }

    /// When each of the other side's lines with a voiceprint started, and its voiceprints with how long each covers:
    /// the whole line's, or a long line's piece by piece. None for fewer than two.
    #[allow(clippy::type_complexity)]
    fn their_prints(&self) -> Option<(Vec<Millis>, Vec<Vec<(Vec<f32>, u64)>>)> {
        let (starts, lines): (Vec<Millis>, Vec<Vec<(Vec<f32>, u64)>>) = self
            .transcript
            .lines()
            .iter()
            .filter(|line| line.track == Track::Them)
            .filter_map(|line| {
                let whole = self.heard_prints.get(&line.start_ms)?;
                let prints = match self.heard_pieces.get(&line.start_ms) {
                    Some(in_pieces) => in_pieces.clone(),
                    None => vec![(whole.clone(), line.end_ms - line.start_ms)],
                };
                Some((line.start_ms, prints))
            })
            .unzip();
        (starts.len() >= 2).then_some((starts, lines))
    }

    fn told_apart(&mut self, starts: &[Millis], (voices, count): (Vec<usize>, usize)) {
        eprintln!("meeting: {count} voices on the other side, told apart again with everything heard");
        self.voice_of.extend(starts.iter().copied().zip(voices));
        self.regrouped = true;
    }

    /// Once the meeting is over: keeps each voice of the other side's under what the notes call it, and remembers
    /// those the call named. A voice with no clear name, as two people taken for one, is kept but not learned.
    /// `notes` is where its notes are now: read again, they were written somewhere else first.
    pub fn remember_voices(&self, notes: &Path) {
        let Ok(text) = fs::read_to_string(notes) else { return };
        let turns: Vec<Turn> = parse(&text).turns.into_iter().filter(|turn| !turn.is_you()).collect();
        let them: Vec<&Line> = self.transcript.lines().iter().filter(|line| line.track == Track::Them).collect();
        let voices = self.voices_of(&them);
        type Heard<'a> = Vec<(&'a str, &'a [f32], u64)>;
        let mut by_voice: BTreeMap<usize, Heard> = BTreeMap::new();
        for (line, voice) in them.iter().zip(voices) {
            let (Some(voice), Some(print)) = (voice, self.heard_prints.get(&line.start_ms)) else { continue };
            // the turn it falls in, whose heading has whole seconds
            let said = line.start_ms + self.ran_before();
            let Some(turn) = turns.iter().rev().find(|turn| turn.at <= said) else { continue };
            by_voice.entry(voice).or_default().push((&turn.speaker, print, line.end_ms - line.start_ms));
        }
        let mut kept: Vec<(String, Vec<f32>)> = Vec::new();
        let mut learn: Vec<String> = Vec::new();
        for lines in by_voice.values() {
            let mut time: BTreeMap<&str, u64> = BTreeMap::new();
            for (label, _, ms) in lines {
                *time.entry(label).or_default() += ms;
            }
            let total: u64 = time.values().sum();
            let Some((label, most)) = time.into_iter().max_by_key(|(_, ms)| *ms) else { continue };
            let Some(print) = steady(&lines.iter().map(|(_, print, ms)| (*print, *ms)).collect::<Vec<_>>()) else {
                continue;
            };
            if kept.iter().any(|(other, _)| other == label) {
                continue;
            }
            // most of it under one name, from the call: not one Loudpaper gave by the voice itself
            if most * 10 >= total * 8
                && !is_number(label)
                && label != "Them"
                && !self.recognised.iter().any(|r| r == label)
            {
                learn.push(label.to_string());
            }
            kept.push((label.to_string(), print));
        }
        if self.before.is_some() {
            // those heard before it was gone on with can still be named by a click
            let mut earlier = crate::voices::of_these(notes);
            earlier.retain(|(label, _)| kept.iter().all(|(other, _)| other != label));
            kept.extend(earlier);
        }
        let learn: Vec<&str> = learn.iter().map(String::as_str).collect();
        match crate::voices::keep_meeting(notes, &kept, &learn) {
            Ok(()) => eprintln!("meeting: {} voices kept, {} remembered by name", kept.len(), learn.len()),
            Err(error) => eprintln!("meeting: its voices weren't kept: {error}"),
        }
    }

    /// The voice of each of these lines of the other side's, as far as it's known. Until the meeting is over, someone
    /// who only said something short isn't counted as one more person.
    fn voices_of(&self, lines: &[&Line]) -> Vec<Option<usize>> {
        let mut voices: Vec<Option<usize>> =
            lines.iter().map(|line| self.voice_of.get(&line.start_ms).copied()).collect();
        if !self.regrouped {
            let told = |(i, line): (usize, &&Line)| {
                Some((i, voices[i]?, &self.heard_prints.get(&line.start_ms)?[..], line.end_ms - line.start_ms))
            };
            let known: Vec<(usize, usize, &[f32], Millis)> = lines.iter().enumerate().filter_map(told).collect();
            let of: Vec<(usize, &[f32], Millis)> =
                known.iter().map(|(_, voice, print, ms)| (*voice, *print, *ms)).collect();
            let at: Vec<usize> = known.iter().map(|(i, ..)| *i).collect();
            for (i, voice) in at.into_iter().zip(join_short(&of)) {
                voices[i] = Some(voice);
            }
        }
        voices
    }

    /// How long it had run before it was gone on with.
    fn ran_before(&self) -> Millis {
        self.before.as_ref().map_or(0, |before| before.ran)
    }

    /// How long it has run in all, as its notes have it.
    pub fn length(&self, now: Millis) -> Millis {
        self.ran_before() + self.elapsed(now)
    }

    /// Gone on with after the app closed during it, with its sound kept from the beginning: read again once it's over,
    /// which brings back what was being said as the app closed, and tells the same voices apart all the way through.
    pub fn is_read_again_after(&self) -> bool {
        self.before.as_ref().is_some_and(|before| before.cut_short)
            && crate::kept_audio::has_sound(&self.file)
            && !read_again_before(&self.file)
    }

    /// How long it has run since the app began listening to it.
    pub fn elapsed(&self, now: Millis) -> Millis {
        now.saturating_sub(self.started)
    }

    /// Takes up what the Meetings window changed, writing the notes again if anything did.
    pub fn take_changes(&mut self) {
        if self.apply_changes() {
            self.save();
        }
    }

    fn apply_changes(&mut self) -> bool {
        let Ok(mut changes) = CHANGES.lock() else { return false };
        let mut any = false;
        changes.retain(|(file, change)| {
            if *file != self.file {
                return true;
            }
            match change {
                Change::Title(title) => self.title = title.clone(),
                Change::Mine(lines) => self.mine = lines.clone(),
                Change::Deleted => self.deleted = true,
            }
            any = true;
            false
        });
        any
    }

    fn save(&mut self) {
        // renamed or deleted in the Meetings window while still going: keep its title, and don't bring it back
        self.apply_changes();
        // put back from the Trash while still going: its notes go on being written, from all that was said
        if self.deleted && self.file.exists() {
            eprintln!("meeting: put back while still going");
            self.deleted = false;
        }
        if self.deleted {
            self.unsaved = None;
            self.end_audio(false);
            return;
        }
        self.look_at_names();
        // without headphones the microphone hears the other side too: those copies are left out, and listed at the end
        let (kept, mut copies) = self.echo.split(self.transcript.lines());
        let (kept, theirs): (Vec<Line>, Vec<Line>) =
            kept.iter().cloned().partition(|line| line.track == Track::Them || !self.names.is_theirs(line, &kept));
        copies.extend(theirs);
        copies.sort_by_key(|line| line.start_ms);
        let them: Vec<&Line> = kept.iter().filter(|line| line.track == Track::Them).collect();
        let said: Vec<Said> = them
            .iter()
            .zip(self.voices_of(&them))
            .map(|(l, voice)| Said { start_ms: l.start_ms, end_ms: l.end_ms, voice })
            .collect();
        let call = self.when_the_call_was(&said);
        let mut labels = self.names.speakers(&said);
        let given = recognise(&self.known, &self.heard_prints, &said, &them, &mut labels);
        self.recognised.extend(given.into_iter().filter(|name| !self.recognised.contains(name)).collect::<Vec<_>>());
        let mut speakers = labels.into_iter();
        let (hindi, bangla) = self.roman;
        let letters = |text: &str| romanize(text, hindi, bangla);
        let mut lines: Vec<Line> = kept
            .into_iter()
            .map(|line| {
                let text = letters(&line.text);
                let speaker = if line.track == Track::Them { speakers.next().flatten() } else { None };
                Line { speaker, text, ..line }
            })
            .collect();
        carry_names(&mut lines, &self.old_names);
        let mut shown = Transcript::default();
        for mut line in lines {
            if let Some(before) = &self.before {
                before.place(&mut line);
            }
            shown.add(line);
        }
        let mut said = shown.to_markdown(&self.title);
        if let Some(before) = &self.before {
            said = with_turns_before(&said, &before.turns);
        }
        let mut notes = with_invited(&with_length(&said, self.ran_before() + self.ran), &self.invited);
        notes = with_place(&notes, self.place);
        // once it's over: before that nobody knows whether they've left
        if self.over || self.real.is_some() {
            notes = with_call(&notes, call);
        }
        // if the app stops before the meeting does, this stays to say so
        if (self.mic.is_some() && !self.over) || self.cut_short {
            notes = unfinished(&notes);
        }
        let twice = self.before.as_ref().map_or(&[][..], |before| &before.twice);
        if !copies.is_empty() || !twice.is_empty() {
            notes += "\n## Heard twice\n\nThe microphone also picked up the other side from the speakers. These copies \
                      are left out above:\n\n";
            for copy in twice {
                let at = copy.at.map(|at| format!("{} ", clock(at))).unwrap_or_default();
                notes += &format!("- {at}{}\n", copy.text);
            }
            for line in copies {
                let at = clock(line.start_ms + self.ran_before());
                notes += &format!("- {at} {}\n", letters(&line.text));
            }
        }
        if let Some(problem) = &self.system_problem {
            notes += &format!("\n## Only your side\n\n{problem} Only what the microphone heard is here.\n");
        } else if let Some(only) = self.before.as_ref().and_then(|before| before.only_yours.as_ref()) {
            notes += &format!("\n## {ONLY_YOURS}\n\n{only}\n");
        }
        if self.misread > 0 && self.real.is_none() {
            let n = self.misread;
            let sentences = if n == 1 { "One sentence".to_string() } else { format!("{n} sentences") };
            notes += &format!(
                "\n## {NOT_ALL_READ}\n\n{sentences} couldn’t be read, so they’re missing above. \
                               Transcribe again from the kept sound may bring them back.\n"
            );
        }
        notes += &self.other;
        notes += &own_section(&self.mine);
        match write_whole(&self.file, &notes) {
            Ok(()) => (self.unsaved, self.unsaved_said) = (None, false),
            Err(error) => {
                eprintln!("meeting: {}: {error}", crate::app_log::file_name(&self.file));
                self.unsaved = Some(std::time::Instant::now());
            }
        }
    }
}

/// These sections of notes as they were written, but for those with a heading in `without`.
fn sections(sections: &[Section], without: &[&str]) -> String {
    let kept = sections.iter().filter(|section| !without.contains(&section.heading.as_str()));
    kept.map(|section| format!("\n## {}\n\n{}\n", section.heading, section.paragraphs.join("\n"))).collect()
}

/// Lines' prints as [`regroup_lines`] takes them.
fn as_slices(lines: &[Vec<(Vec<f32>, u64)>]) -> Vec<Vec<(&[f32], u64)>> {
    lines.iter().map(|pieces| pieces.iter().map(|(print, ms)| (&print[..], *ms)).collect()).collect()
}

/// Names the other side's voices that have none from the call but sound clearly like someone remembered, then
/// numbers the rest again from 1. The names it gave.
fn recognise(
    known: &KnownVoices,
    heard_prints: &HashMap<Millis, Vec<f32>>,
    said: &[Said],
    them: &[&Line],
    labels: &mut [Option<String>],
) -> Vec<String> {
    if known.is_empty() {
        return Vec::new();
    }
    let unnamed = |label: &Option<String>| label.as_deref().is_none_or(is_number);
    let mut voices: Vec<usize> = said.iter().filter_map(|s| s.voice).collect();
    voices.sort_unstable();
    voices.dedup();
    let lines_of = |voice: usize| (0..said.len()).filter(move |&i| said[i].voice == Some(voice));
    voices.retain(|&voice| lines_of(voice).all(|i| unnamed(&labels[i])));
    let prints: Vec<Option<Vec<f32>>> = voices
        .iter()
        .map(|&voice| {
            let lines: Vec<(&[f32], u64)> = lines_of(voice)
                .filter_map(|i| Some((&heard_prints.get(&them[i].start_ms)?[..], them[i].end_ms - them[i].start_ms)))
                .collect();
            steady(&lines)
        })
        .collect();
    let taken: Vec<String> = labels.iter().flatten().filter(|label| !is_number(label)).cloned().collect();
    let mut given = Vec::new();
    for (voice, name) in voices.into_iter().zip(known.names_for(&prints, &taken)) {
        let Some(name) = name else { continue };
        for i in lines_of(voice) {
            labels[i] = Some(name.clone());
        }
        given.push(name);
    }
    if !given.is_empty() {
        // Speaker 1, 2… again, in the order they first spoke
        let mut order: Vec<String> = Vec::new();
        for label in labels.iter_mut().flatten().filter(|label| is_number(label)) {
            let n = match order.iter().position(|old| old == label) {
                Some(n) => n,
                None => {
                    order.push(label.clone());
                    order.len() - 1
                }
            };
            *label = format!("Speaker {}", n + 1);
        }
    }
    given
}

/// "Speaker 2": a voice told apart by sound, not a name.
fn is_number(label: &str) -> bool {
    number(label).is_some()
}

fn number(label: &str) -> Option<u32> {
    label.strip_prefix("Speaker ")?.parse().ok()
}

/// The other side's turns in notes, from when to when each spoke, with its name if it had one; none if none had.
fn old_names(turns: &[Turn]) -> Vec<(Millis, Millis, Option<String>)> {
    let named = |who: &str| who != "Them" && !who.strip_prefix("Speaker ").is_some_and(|n| n.parse::<u32>().is_ok());
    let mut names = Vec::new();
    for (n, turn) in turns.iter().enumerate().filter(|(_, turn)| !turn.is_you()) {
        let to = turns.get(n + 1).map_or(turn.at + 60_000, |next| next.at.max(turn.at + 1_000));
        names.push((turn.at, to, named(&turn.speaker).then(|| turn.speaker.clone())));
    }
    if names.iter().all(|(.., name)| name.is_none()) {
        names.clear();
    }
    names
}

/// The browser without the microphone for this long, 5 s, has left the call, if it never takes it again.
const LET_GO_MS: Millis = 5_000;
/// A line this long, 3 s, is enough to know a voice by.
const KNOWN_BY_MS: Millis = 3_000;

/// The call from when someone was seen to come until they were seen to have left, made longer where a voice heard in it
/// spoke outside it: the page may have shown them late, or a shared screen over them.
fn in_call(from: Option<Millis>, to: Option<Millis>, said: &[Said]) -> InCall {
    let within = |line: &&Said| from.is_none_or(|at| line.end_ms > at) && to.is_none_or(|at| line.start_ms < at);
    let voices: Vec<usize> = said.iter().filter(within).filter_map(|line| line.voice).collect();
    let theirs = |line: &&Said| {
        line.end_ms - line.start_ms >= KNOWN_BY_MS && line.voice.is_some_and(|voice| voices.contains(&voice))
    };
    let first = said.iter().filter(theirs).map(|line| line.start_ms).min();
    let last = said.iter().filter(theirs).map(|line| line.end_ms).max();
    InCall {
        from: from.map(|at| first.map_or(at, |first| first.min(at))).filter(|at| *at > 0),
        to: to.map(|at| last.map_or(at, |last| last.max(at))),
        nobody_came: false,
    }
}

/// Gives the other side's lines the names they had before, so a meeting read again keeps those read from the call's
/// window, which can't be heard in its sound: each line the name of the turn it falls in, if that had one; otherwise
/// the name more than half of its voice's lines had.
fn carry_names(lines: &mut [Line], old: &[(Millis, Millis, Option<String>)]) {
    if old.is_empty() {
        return;
    }
    let before = |line: &Line| {
        let middle = (line.start_ms + line.end_ms) / 2;
        old.iter().find(|(from, to, _)| (*from..*to).contains(&middle)).map(|(.., name)| name.clone())
    };
    // for each voice now, what its lines were called before: a name, or none
    let mut votes: BTreeMap<Option<String>, BTreeMap<Option<String>, usize>> = BTreeMap::new();
    for line in lines.iter().filter(|line| line.track == Track::Them) {
        if let Some(name) = before(line) {
            *votes.entry(line.speaker.clone()).or_default().entry(name).or_default() += 1;
        }
    }
    let most: BTreeMap<Option<String>, String> = votes
        .into_iter()
        .filter_map(|(voice, names)| {
            let all: usize = names.values().sum();
            let (name, count) = names.into_iter().max_by_key(|(_, count)| *count)?;
            (count * 2 > all).then(|| Some((voice, name?)))?
        })
        .collect();
    for line in lines.iter_mut().filter(|line| line.track == Track::Them) {
        if let Some(name) = before(line).flatten().or_else(|| most.get(&line.speaker).cloned()) {
            line.speaker = Some(name);
        }
    }
}

/// What a meeting gone on with had before: kept as it was written, with what's said now after it.
struct Before {
    turns: Vec<Turn>,
    twice: Vec<HeardTwice>,
    /// How long it had run: what's said now comes after that.
    ran: Millis,
    /// Why only the microphone's side is in it, if so.
    only_yours: Option<String>,
    /// The highest number a voice without a name had. Which of them speaks now can't be known, so they count on from it.
    numbers: u32,
    /// The app closed during it, rather than the notes being stopped.
    cut_short: bool,
}

impl Before {
    fn new(notes: &Notes, sound_ends: Millis) -> Self {
        let last = notes.turns.iter().map(|turn| turn.at + 1_000).max().unwrap_or(0);
        let only = notes.sections.iter().find(|section| section.heading == ONLY_YOURS);
        Self {
            turns: notes.turns.clone(),
            twice: notes.heard_twice.clone(),
            ran: notes.ran.unwrap_or(0).max(last).max(sound_ends),
            only_yours: only.map(|section| section.paragraphs.join(" ")),
            numbers: notes.turns.iter().filter_map(|turn| number(&turn.speaker)).max().unwrap_or(0),
            cut_short: notes.unfinished,
        }
    }

    /// Places a line said since after what was there.
    fn place(&self, line: &mut Line) {
        line.start_ms += self.ran;
        line.end_ms += self.ran;
        if let Some(n) = line.speaker.as_deref().and_then(number) {
            line.speaker = Some(format!("Speaker {}", n + self.numbers));
        }
    }
}

/// Where telling the other side's voices apart again at a meeting's end has got to.
enum Regrouping {
    NotBegun,
    /// When each line told apart started, and the answer to come.
    Going(Vec<Millis>, Receiver<(Vec<usize>, usize)>),
    Done,
}

#[cfg(test)]
mod tests {
    use super::{
        CHANGES, Change, InStep, Millis, SAMPLE_RATE, began, change, pieces, recording, settled, settled_in_english,
    };
    use std::path::Path;
    use voice_core::Language::{Bangla, Hindi};

    #[test]
    fn the_call_is_longer_where_a_voice_in_it_spoke_outside_it() {
        use super::{InCall, Said, in_call};
        let said = |start_ms, end_ms, voice| Said { start_ms, end_ms, voice: Some(voice) };
        let film = said(1_000, 9_000, 0);
        let call = [film, said(30_000, 36_000, 1), said(90_000, 96_000, 2)];
        let seen = (Some(20_000), Some(60_000));
        assert_eq!(in_call(seen.0, seen.1, &call), InCall { from: seen.0, to: seen.1, ..Default::default() });
        let early = [film, said(12_000, 16_000, 1), said(30_000, 36_000, 1), said(70_000, 75_000, 1)];
        assert_eq!(
            in_call(seen.0, seen.1, &early),
            InCall { from: Some(12_000), to: Some(75_000), ..Default::default() }
        );
        // too short to know a voice by
        let short = [said(12_000, 13_000, 1), said(30_000, 36_000, 1)];
        assert_eq!(in_call(seen.0, None, &short), InCall { from: seen.0, ..Default::default() });
    }

    #[test]
    fn a_voice_remembered_from_before_is_named_and_the_rest_numbered_again() {
        use super::{HashMap, KnownVoices, Line, Millis, Said, Track, recognise};
        let voice = |n: usize| (0..8).map(|i| if i == n { 1. } else { 0.1 }).collect::<Vec<f32>>();
        let mut known = KnownVoices::default();
        known.learn("Riley Chen", &voice(1));
        let line =
            |start_ms| Line { track: Track::Them, start_ms, end_ms: start_ms + 9_000, speaker: None, text: "x".into() };
        // each voice twice, so its two halves can be told to agree
        let lines: Vec<Line> = (0..6).map(|n| line(n * 10_000)).collect();
        let them: Vec<&Line> = lines.iter().collect();
        let prints: HashMap<Millis, Vec<f32>> = (0..6).map(|n| (n as Millis * 10_000, voice(n % 3))).collect();
        let said: Vec<Said> = lines
            .iter()
            .enumerate()
            .map(|(n, l)| Said { start_ms: l.start_ms, end_ms: l.end_ms, voice: Some(n % 3) })
            .collect();
        let labels_of =
            |names: [&str; 3]| -> Vec<Option<String>> { (0..6).map(|n| Some(names[n % 3].to_string())).collect() };
        let mut labels = labels_of(["Speaker 1", "Speaker 2", "Speaker 3"]);
        assert_eq!(recognise(&known, &prints, &said, &them, &mut labels), ["Riley Chen"]);
        assert_eq!(labels, labels_of(["Speaker 1", "Riley Chen", "Speaker 2"]));
        // named by the call already: left as it is
        let mut named = labels_of(["Speaker 1", "Ana Ruiz", "Speaker 2"]);
        assert!(recognise(&known, &prints, &said, &them, &mut named).is_empty());
        assert_eq!(named[1].as_deref(), Some("Ana Ruiz"));
    }

    #[test]
    fn a_sides_sound_began_before_the_app_got_round_to_it() {
        assert_eq!(began(900, 8_000), 400, "half a second had come");
        assert_eq!(began(100, 8_000), 0, "never before the meeting");
    }

    #[test]
    fn a_sentence_is_cut_where_its_told_to_and_nothing_is_lost() {
        let sound: Vec<f32> = (0..32_000).map(|n| n as f32).collect();
        assert_eq!(pieces(160, sound.clone(), &[], 5_000), [(160, sound.clone())]);
        let cut = pieces(160, sound.clone(), &[5_500, 6_250], 5_000);
        assert_eq!(
            cut.iter().map(|(start, piece)| (*start, piece.len())).collect::<Vec<_>>(),
            [(160, 8_000), (8_160, 12_000), (20_160, 12_000)]
        );
        assert_eq!(cut.into_iter().flat_map(|(_, piece)| piece).collect::<Vec<_>>(), sound);
        // outside it: before, at its start, at its end and after
        assert_eq!(pieces(0, sound.clone(), &[4_000, 5_000, 7_000, 9_000], 5_000).len(), 1);
    }

    #[test]
    fn a_meeting_settles_in_the_language_nearly_all_of_it_is_in() {
        let said = |hindi, bangla| [vec![Hindi; hindi], vec![Bangla; bangla]].concat().into();
        assert_eq!(settled(&said(4, 0)), None, "too early to say");
        assert_eq!(settled(&said(5, 0)), Some(Hindi));
        assert_eq!(settled(&said(16, 4)), Some(Hindi));
        assert_eq!(settled(&said(15, 5)), None, "some do speak Bangla");
        assert_eq!(settled(&said(1, 9)), Some(Bangla));
        let lines = |english, hindi| [vec![voice_core::Language::English; english], vec![Hindi; hindi]].concat().into();
        assert!(!settled_in_english(&lines(9, 0)), "too early to say");
        assert!(settled_in_english(&lines(16, 4)));
        assert!(!settled_in_english(&lines(15, 5)));
    }

    #[test]
    fn a_changed_microphone_stays_in_step() {
        // a look every 20 ms; each sample says when it was really heard, in ms
        const EVERY: Millis = 20;
        let sound = |now: Millis| -> Vec<f32> {
            let count = EVERY as usize * SAMPLE_RATE / 1_000;
            (0..count).map(|n| (now - EVERY) as f32 + n as f32 * 1_000. / SAMPLE_RATE as f32).collect()
        };
        // no microphone from, to: a usual change, a slow one, and one that comes before the last is made up
        for gaps in [vec![(5_000, 5_600)], vec![(5_000, 17_000)], vec![(5_000, 17_000), (17_040, 18_000)]] {
            let (mut step, mut from, mut taken) = (InStep::default(), None, Vec::new());
            for now in (300 + EVERY..30_000).step_by(EVERY as usize) {
                if gaps.iter().any(|(_, to)| *to == now) {
                    step.changed = true;
                }
                let without = gaps.iter().any(|(from, to)| (*from..*to).contains(&(now - EVERY)));
                let mine = if without { Vec::new() } else { sound(now) };
                let came = step.next(mine, now, from, taken.len() as u64);
                if !came.is_empty() {
                    from.get_or_insert(began(now, came.len()));
                }
                taken.extend(came);
            }
            let from = from.expect("sound came") as f32;
            let off = |n: &usize| taken[*n] - (from + *n as f32 * 1_000. / SAMPLE_RATE as f32);
            let heard = |from: usize, to: usize| (from..to).filter(|n| taken[*n] != 0.).map(|n| off(&n).abs());
            let end = taken.len();
            assert!(heard(0, end / 10).chain(heard(end * 2 / 3, end)).all(|off| off < 2.), "{gaps:?}");
            assert_eq!(end, (29_980 - 300) * SAMPLE_RATE / 1_000, "nothing lost or doubled: {gaps:?}");
        }
    }

    #[test]
    fn changes_from_the_meetings_window_wait_for_the_meeting() {
        let file = Path::new("/nowhere/Meeting test.md");
        assert!(!recording(file));
        change(file, Change::Title("Release check".into()));
        change(file, Change::Deleted);
        let queued: Vec<Change> =
            CHANGES.lock().unwrap().iter().filter(|(f, _)| f == file).map(|(_, c)| c.clone()).collect();
        assert_eq!(queued, [Change::Title("Release check".into()), Change::Deleted]);
        CHANGES.lock().unwrap().retain(|(f, _)| f != file);
    }

    #[test]
    fn names_from_the_notes_before_stay_with_the_voices_that_said_those_lines() {
        use super::{Line, Track, Turn, carry_names, old_names};
        let turn = |speaker: &str, at: Millis| Turn { speaker: speaker.into(), at, paragraphs: Vec::new() };
        let turns = [turn("You", 0), turn("Mira", 5_000), turn("Speaker 2", 20_000), turn("Mira", 30_000)];
        let old = old_names(&turns);
        let mira = || Some("Mira".to_string());
        assert_eq!(old, [(5_000, 20_000, mira()), (20_000, 30_000, None), (30_000, 90_000, mira())]);
        let line = |track, start_ms: Millis, speaker: Option<&str>| Line {
            track,
            start_ms,
            end_ms: start_ms + 2_000,
            speaker: speaker.map(String::from),
            text: String::new(),
        };
        let mut lines = [
            line(Track::Me, 1_000, None),
            line(Track::Them, 6_000, Some("Speaker 1")),
            line(Track::Them, 21_000, Some("Speaker 2")),
            line(Track::Them, 31_000, Some("Speaker 1")),
            line(Track::Them, 40_000, Some("Speaker 2")),
        ];
        carry_names(&mut lines, &old);
        let who: Vec<Option<&str>> = lines.iter().map(|line| line.speaker.as_deref()).collect();
        // each line keeps the name of the turn it was in: Speaker 2's line in Mira's time was hers before
        assert_eq!(who, [None, Some("Mira"), Some("Speaker 2"), Some("Mira"), Some("Mira")]);
        let mut unnamed = [line(Track::Them, 21_000, Some("Speaker 2"))];
        carry_names(&mut unnamed, &old_names(&[turn("Speaker 2", 20_000)]));
        assert_eq!(unnamed[0].speaker.as_deref(), Some("Speaker 2"));
    }

    #[test]
    fn a_kept_meeting_is_transcribed_again_keeping_its_title_names_and_own_notes() {
        use super::{BEFORE_AGAIN, Meeting};
        use crate::kept_audio::{Kept, folder};
        use std::{fs, process::Command};
        use voice_core::Language;
        let models = voice_speech::Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
        let root = std::env::temp_dir().join(format!("loudpaper-test-again-{}", std::process::id()));
        let notes = root.join("Meetings/Meeting 2026-12-19 03.00.md");
        let audio = folder(&notes).unwrap();
        fs::create_dir_all(&audio).unwrap();
        fs::create_dir_all(notes.parent().unwrap()).unwrap();
        let before = "# Booking page\n\n<!-- 0:20 long -->\n\n**You** · 0:00\nold words\n\n**Mira** · 0:05\nold reply\n\n\
                      ## Your notes\n\n- call the bank\n";
        fs::write(&notes, before).unwrap();
        for (side, voice, script) in [
            ("you", "Samantha", "We should ship the booking page on Friday, after the last check."),
            ("them", "Daniel", "That works for me. I will tell the team this afternoon."),
        ] {
            let made = Command::new("say")
                .args(["-v", voice, "--data-format=LEI16@16000", "-o"])
                .arg(audio.join(format!("{side}.wav")))
                .arg(script)
                .status()
                .unwrap();
            assert!(made.success());
        }
        fs::write(audio.join("lines.tsv"), "# you.wav starts at 0 ms\n# them.wav starts at 6000 ms\n").unwrap();

        let mut meeting = Meeting::again(&models, &notes, Kept::open(&notes).unwrap()).unwrap();
        let mut sentences = Vec::new();
        while !meeting.replayed().1 {
            sentences.extend(meeting.replay(1_000));
        }
        assert_eq!(meeting.unread(), sentences.len());
        let starts: Vec<Millis> = sentences.iter().map(|(take, _)| meeting.reading[take].start_ms).collect();
        assert!(
            starts.iter().any(|ms| *ms < 1_500) && starts.iter().any(|ms| (5_500..8_000).contains(ms)),
            "{starts:?}"
        );
        for (n, (take, _)) in sentences.iter().enumerate() {
            meeting.read(*take, &format!("said {n}"), Language::English);
        }
        assert_eq!(fs::read_to_string(&notes).unwrap(), before, "untouched until it's all read");
        assert_eq!(meeting.finish_again().unwrap(), notes);
        let after = fs::read_to_string(&notes).unwrap();
        assert!(after.starts_with("# Booking page\n"), "{after}");
        assert!(after.contains("**Mira** · 0:0") && after.contains("said 0"), "{after}");
        assert!(after.contains("- call the bank") && !after.contains("old reply"), "{after}");
        assert_eq!(fs::read_to_string(audio.join(format!("{BEFORE_AGAIN}.md"))).unwrap(), before);
        assert!(super::read_again_before(&notes));
        // again, and the first notes before are kept too
        let mut meeting = Meeting::again(&models, &notes, Kept::open(&notes).unwrap()).unwrap();
        let mut sentences = Vec::new();
        while !meeting.replayed().1 {
            sentences.extend(meeting.replay(1_000));
        }
        meeting.misread();
        for (take, _) in sentences {
            meeting.read(take, "", Language::English);
        }
        assert!(meeting.finish_again().is_err(), "one couldn't be read");
        assert_eq!(fs::read_to_string(&notes).unwrap(), after, "so they stay");
        assert_eq!(fs::read_to_string(audio.join(format!("{BEFORE_AGAIN}.md"))).unwrap(), before);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_meeting_gone_on_with_adds_to_the_notes_it_had() {
        use super::{Meeting, parse};
        use std::fs;
        use voice_core::transcript::{Line, Track};
        let models = voice_speech::Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
        let root = std::env::temp_dir().join(format!("loudpaper-test-go-on-{}", std::process::id()));
        let notes = root.join("Meetings/Meeting 2026-12-27 15.00.md");
        fs::create_dir_all(notes.parent().unwrap()).unwrap();
        let before = "# Booking page\n\n<!-- 10:00 long -->\n<!-- still being recorded -->\n<!-- invited: Dev Patel -->\n\n\
                      **You** · 0:00\nHello, both.\nShall we start?\n\n**Dev** · 0:09\nYes.\n\n**Speaker 1** · 9:50\n\
                      One moment.\n\n## Heard twice\n\nCopies:\n\n- 0:09 Yes.\n\n## Your notes\n\n- call the bank\n";
        fs::write(&notes, before).unwrap();
        let had = parse(before);
        assert!(had.unfinished && had.turns.len() == 3);

        let mut meeting = Meeting::new(&models, notes.clone(), "a file name".into(), None, 0).unwrap();
        meeting.take_over(had.clone());
        meeting.save();
        let same = parse(&fs::read_to_string(&notes).unwrap());
        assert_eq!((&same.turns, &same.mine, &same.title), (&had.turns, &had.mine, &had.title), "nothing said yet");
        assert_eq!((same.heard_twice, same.ran), (had.heard_twice.clone(), Some(600_000)));
        assert!(meeting.has_words(), "what was said before is to be summed up");

        let line = |track, start_ms: u64, speaker: Option<&str>, text: &str| Line {
            track,
            start_ms,
            end_ms: start_ms + 1_000,
            speaker: speaker.map(String::from),
            text: text.into(),
        };
        meeting.transcript.add(line(Track::Me, 5_000, None, "I'm back."));
        meeting.ran = 70_000;
        meeting.save();
        let after = parse(&fs::read_to_string(&notes).unwrap());
        assert_eq!(after.turns[..3], had.turns);
        assert_eq!((after.turns[3].at, &after.turns[3].paragraphs[..]), (605_000, &["I'm back.".to_string()][..]));
        assert_eq!((after.ran, after.mine, after.title), (Some(670_000), had.mine, had.title));
        assert!(!after.unfinished, "over: this one has no microphone");

        // a voice without a name isn't said to be one heard before
        let mut unnamed = line(Track::Them, 0, Some("Speaker 1"), "Hi.");
        meeting.before.as_ref().unwrap().place(&mut unnamed);
        assert_eq!((unnamed.speaker.as_deref(), unnamed.start_ms), (Some("Speaker 2"), 600_000));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn notes_the_disk_wont_take_are_said_once_and_written_when_it_does() {
        use super::{Meeting, SAVE_AGAIN};
        let models = voice_speech::Models::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
        let root = std::env::temp_dir().join(format!("loudpaper-test-unsaved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = root.join("Meeting 2026-12-24 03.00.md");
        let mut meeting = Meeting::new(&models, file.clone(), "Booking page".into(), None, 0).unwrap();
        meeting.save();
        assert!(meeting.saving_stopped() && !meeting.saving_stopped(), "said once");
        assert!(!meeting.saved());
        std::fs::create_dir_all(&root).unwrap();
        assert!(!meeting.saved(), "not tried again at once");
        meeting.unsaved = std::time::Instant::now().checked_sub(SAVE_AGAIN);
        assert!(meeting.saved() && file.is_file() && !meeting.saving_stopped());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_microphone_that_sends_nothing_at_all_is_opened_again_now_and_then() {
        use super::gone;
        assert!(!gone(10_000, None, 11_999), "a moment without sound is usual");
        assert!(gone(10_000, None, 12_000));
        assert!(!gone(10_000, Some(12_000), 16_999), "not tried again at once");
        assert!(gone(10_000, Some(12_000), 17_000));
    }
}
