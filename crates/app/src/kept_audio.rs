// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The sound of a meeting, kept on this computer: what each side said as the app heard it, and each line as it was
//! first read.
//!
//! Kept for as many days as they chose, to listen to again, made small once the meeting is over: an hour is about
//! 30 MB. Never longer than [`MOST_AUDIO_DAYS`]. In builds for development it can also be kept as it was heard, for a
//! number of meetings, so that how they're read can be checked and made better.
//!
//! Written as it comes, on a thread of its own: an hour of two sides is 230 MB on disk, and none of it waits in memory.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, SystemTime},
};
use voice_core::{
    Language, Millis,
    session::SAMPLE_RATE,
    settings::{MOST_AUDIO_DAYS, Settings},
    transcript::Track,
};

/// How many meetings are kept when it's turned on from the menu.
pub const MEETINGS: u32 = 10;
/// A meeting shorter than this was a try: not counted, and not kept.
pub const LEAST_MS: Millis = 60_000;
/// With less free space than this, 2 GB, no more is kept: the notes themselves need room too.
const LEAST_FREE_KB: u64 = 2 * 1024 * 1024;
/// Free space is looked at, and the files' lengths are set right, after this much sound: a crash loses no more.
const SETTLE_SAMPLES: usize = 10 * SAMPLE_RATE;
const WAV_HEADER: usize = 44;
/// Bits a second of the small copy: 32 kbps of AAC, 14 MB an hour a side, still reads as well as the sound heard.
const SMALL_BITS: &str = "32000";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Held while a meeting's sound files are made small, joined up again or opened: one of those at a time.
static FILES: Mutex<()> = Mutex::new(());

enum Part {
    Sound(Track, Vec<f32>),
    Line(String),
    /// A side's sound starts, this far into the meeting.
    Starts(Track, Millis),
    /// Not to be kept after all.
    Discard,
}

/// Keeps a meeting's sound until dropped.
pub struct KeptAudio {
    parts: Sender<Part>,
    small: bool,
    /// How long the meeting had run before it was gone on with: what's heard now comes after that.
    after: Millis,
    /// No more is kept, and that hasn't been said yet.
    filled: Arc<AtomicBool>,
}

/// Where the sound of the meeting with these notes is kept: beside the Meetings folder, under the notes' own name,
/// also once they're in a folder inside it.
pub fn folder(notes: &Path) -> Option<PathBuf> {
    let root = crate::meetings_window::folder().filter(|root| notes.starts_with(root));
    let root = root.or_else(|| notes.parent().map(Path::to_path_buf))?;
    Some(root.parent()?.join("Meeting audio").join(notes.file_stem()?))
}

/// Where every meeting's sound is kept.
fn all_folder() -> Option<PathBuf> {
    Some(crate::meetings_window::folder()?.parent()?.join("Meeting audio"))
}

/// How long sound may be kept now: as long as they chose, or the longest there is if they haven't chosen or keep none,
/// for what was kept before.
pub fn days_kept(settings: &Settings) -> u32 {
    settings.meeting_audio_days.filter(|days| *days > 0).unwrap_or(MOST_AUDIO_DAYS).min(MOST_AUDIO_DAYS)
}

/// How a choice of days to keep it is shown.
pub fn days_name(days: u32) -> String {
    match days {
        0 => "Don’t keep".into(),
        days => format!("{days} days"),
    }
}

/// Deletes, on a thread of its own, the sound of meetings that ended longer ago than they keep it for. As the app
/// starts, `unfinished` too: makes small what was to be, but the app quit or stopped before it was.
pub fn forget_old(days: u32, unfinished: bool) {
    let Some(all) = all_folder() else { return };
    thread::spawn(move || {
        if unfinished {
            finish_small(&all);
            clear_copies();
        }
        for gone in old(&all, DAY * days, SystemTime::now()) {
            match fs::remove_dir_all(&gone) {
                Ok(()) => eprintln!("meeting audio: deleted one more than {days} days old"),
                Err(error) => eprintln!("meeting audio: {error}"),
            }
        }
    });
}

/// Makes small the sides in `all` still as they were heard that were to be made small. Not while a meeting goes on.
fn finish_small(all: &Path) {
    let _files = FILES.lock();
    for folder in fs::read_dir(all).into_iter().flatten().flatten().map(|entry| entry.path()) {
        let lines = fs::read_to_string(folder.join("lines.tsv")).unwrap_or_default();
        for track in [Track::Me, Track::Them] {
            let wav = folder.join(format!("{}.wav", name(track)));
            if lines.contains(".m4a starts at") && wav.is_file() {
                match make_small(&wav) {
                    Ok(()) => eprintln!("meeting audio: made small, as the app quit before it was"),
                    Err(error) => eprintln!("meeting audio: {error}"),
                }
            }
        }
    }
}

/// The meetings' folders in `all` with nothing in them newer than `longest` before `now`.
fn old(all: &Path, longest: Duration, now: SystemTime) -> Vec<PathBuf> {
    let Ok(folders) = fs::read_dir(all) else { return Vec::new() };
    folders
        .flatten()
        .map(|entry| entry.path())
        .filter(|folder| folder.is_dir())
        .filter(|folder| {
            // by the meeting's own files: the notes kept from before it was read again don't make it younger
            let files = fs::read_dir(folder).into_iter().flatten().flatten().filter(|file| {
                let name = file.file_name().to_string_lossy().into_owned();
                name.starts_with("you.") || name.starts_with("them.") || name == "lines.tsv"
            });
            let newest = files.filter_map(|file| file.metadata().ok()?.modified().ok()).max();
            // an empty one too, left by a meeting that kept nothing
            newest.is_none_or(|at| now.duration_since(at).is_ok_and(|age| age > longest))
        })
        .collect()
}

impl KeptAudio {
    /// `small`: made small once the meeting is over, to listen to again. Otherwise kept as it was heard.
    pub fn start(notes: &Path, small: bool) -> io::Result<Self> {
        let folder = folder(notes).ok_or_else(|| io::Error::other("no folder for meeting audio"))?;
        fs::create_dir_all(&folder)?;
        if free_kb(&folder).is_some_and(|free| free < LEAST_FREE_KB) {
            let _ = fs::remove_dir(&folder);
            return Err(io::Error::other("less than 2 GB free"));
        }
        let files = Files::new(folder, small)?;
        Ok(Self::write(small, 0, move || Ok(files)))
    }

    /// Goes on keeping the sound of a meeting gone on with, after the `after` it had run: in the same files, so the
    /// whole of it can be read again. A small copy is first made into a WAV file again, which takes a few seconds for
    /// an hour: what's heard meanwhile waits.
    pub fn go_on(notes: &Path, small: bool, after: Millis) -> io::Result<Self> {
        let folder = folder(notes).ok_or_else(|| io::Error::other("no folder for meeting audio"))?;
        if free_kb(&folder).is_some_and(|free| free < LEAST_FREE_KB) {
            return Err(io::Error::other("less than 2 GB free"));
        }
        Ok(Self::write(small, after, move || Files::go_on(folder, small)))
    }

    fn write(small: bool, after: Millis, files: impl FnOnce() -> io::Result<Files> + Send + 'static) -> Self {
        let (parts, coming) = channel();
        let filled = Arc::new(AtomicBool::new(false));
        let told = filled.clone();
        thread::spawn(move || match files() {
            Ok(files) => files.write(&coming, &told),
            Err(error) => {
                eprintln!("meeting audio: the rest isn't kept: {error}");
                told.store(true, Ordering::Relaxed);
            }
        });
        Self { parts, small, after, filled }
    }

    /// Whether it stopped being kept since last asked: the disk is nearly full, or couldn't be written to.
    pub fn just_filled(&self) -> bool {
        self.filled.swap(false, Ordering::Relaxed)
    }

    /// Made small once the meeting is over, to listen to again, rather than kept as it was heard.
    pub fn is_small(&self) -> bool {
        self.small
    }

    /// Sound as the echo check had it: end to end, each side from where it started.
    pub fn sound(&self, track: Track, samples: &[f32]) {
        if !samples.is_empty() {
            let _ = self.parts.send(Part::Sound(track, samples.to_vec()));
        }
    }

    /// A side's sound started this far into the meeting.
    pub fn starts(&self, track: Track, ms: Millis) {
        let _ = self.parts.send(Part::Starts(track, ms + self.after));
    }

    /// A line as it was read, before any is left out or put in English letters.
    pub fn line(&self, track: Track, start_ms: Millis, end_ms: Millis, language: Language, text: &str) {
        let text = text.replace(['\t', '\n'], " ");
        let (start_ms, end_ms) = (start_ms + self.after, end_ms + self.after);
        let _ = self.parts.send(Part::Line(format!("{}\t{start_ms}\t{end_ms}\t{language:?}\t{text}", name(track))));
    }

    /// Deletes what was kept of this meeting.
    pub fn discard(self) {
        let _ = self.parts.send(Part::Discard);
    }
}

fn name(track: Track) -> &'static str {
    if track == Track::Me { "you" } else { "them" }
}

struct Files {
    folder: PathBuf,
    sides: [Wav; 2],
    /// How far into the meeting each side's sound started, once it has.
    from: [Option<Millis>; 2],
    lines: File,
    small: bool,
}

impl Files {
    fn new(folder: PathBuf, small: bool) -> io::Result<Self> {
        let wav = |track| Wav::new(&folder.join(format!("{}.wav", name(track))));
        let sides = [wav(Track::Me)?, wav(Track::Them)?];
        let mut lines = File::create(folder.join("lines.tsv"))?;
        writeln!(lines, "# side\tstart ms\tend ms\tlanguage\twords")?;
        Ok(Self { folder, sides, from: [None, None], lines, small })
    }

    /// The files a meeting had, to write on at their ends.
    fn go_on(folder: PathBuf, small: bool) -> io::Result<Self> {
        let _files = FILES.lock();
        let list = folder.join("lines.tsv");
        let said = fs::read_to_string(&list).unwrap_or_default();
        let from = [Track::Me, Track::Them].map(|track| starts_at(&said, name(track)));
        let side = |track| {
            let wav = folder.join(format!("{}.wav", name(track)));
            let m4a = wav.with_extension("m4a");
            // a side that never started had nothing in it
            if starts_at(&said, name(track)).is_none() {
                let _ = fs::remove_file(&m4a);
                return Wav::new(&wav);
            }
            if !wav.is_file() && m4a.is_file() {
                make_big(&m4a, &wav)?;
            }
            if wav.is_file() { Wav::go_on(&wav) } else { Wav::new(&wav) }
        };
        let sides = [side(Track::Me)?, side(Track::Them)?];
        let lines = fs::OpenOptions::new().create(true).append(true).open(list)?;
        Ok(Self { folder, sides, from, lines, small })
    }

    /// A side starts, this far in. One that had sound before is silent from where that ended until then.
    fn start(&mut self, track: Track, ms: Millis) -> io::Result<()> {
        let n = usize::from(track == Track::Them);
        let Some(from) = self.from[n] else {
            self.from[n] = Some(ms);
            let kind = if self.small { "m4a" } else { "wav" };
            return writeln!(self.lines, "# {}.{kind} starts at {ms} ms", name(track));
        };
        let there = u64::from(self.sides[n].bytes) / 2;
        let mut missing = (ms.saturating_sub(from) * SAMPLE_RATE as u64 / 1_000).saturating_sub(there) as usize;
        while missing > 0 {
            let some = missing.min(SAMPLE_RATE);
            self.sides[n].push(&vec![0.; some])?;
            missing -= some;
        }
        Ok(())
    }

    fn write(mut self, coming: &Receiver<Part>, filled: &AtomicBool) {
        let (mut since, mut full) = (0, false);
        for part in coming {
            let written = match part {
                Part::Discard => {
                    if let Err(error) = fs::remove_dir_all(&self.folder) {
                        eprintln!("meeting audio: {error}");
                    }
                    return;
                }
                Part::Line(line) => writeln!(self.lines, "{line}"),
                Part::Starts(..) if full => Ok(()),
                Part::Starts(track, ms) => self.start(track, ms),
                Part::Sound(..) if full => Ok(()),
                Part::Sound(track, samples) => {
                    since += samples.len();
                    self.sides[usize::from(track == Track::Them)].push(&samples)
                }
            };
            let settled = if since >= SETTLE_SAMPLES {
                since = 0;
                full = free_kb(&self.folder).is_some_and(|free| free < LEAST_FREE_KB);
                if full {
                    filled.store(true, Ordering::Relaxed);
                    eprintln!("meeting audio: less than 2 GB free, so no more is kept");
                }
                self.settle()
            } else {
                Ok(())
            };
            if let Err(error) = written.and(settled) {
                eprintln!("meeting audio: no more is kept: {error}");
                if !full {
                    filled.store(true, Ordering::Relaxed);
                }
                full = true;
            }
        }
        let _files = FILES.lock();
        if let Err(error) = self.settle() {
            eprintln!("meeting audio: {error}");
        }
        if self.small {
            let heard = self.sides.map(|side| side.bytes > 0);
            for (track, heard) in [Track::Me, Track::Them].into_iter().zip(heard) {
                let wav = self.folder.join(format!("{}.wav", name(track)));
                // macOS can't read a small copy of nothing
                let done = if heard { make_small(&wav) } else { fs::remove_file(&wav) };
                if let Err(error) = done {
                    eprintln!("meeting audio: kept as it was heard: {error}");
                }
            }
        }
    }

    fn settle(&mut self) -> io::Result<()> {
        self.sides.iter_mut().try_for_each(Wav::settle)
    }
}

/// A 16 kHz mono WAV file, 16 bits a sample, that grows.
struct Wav {
    file: File,
    bytes: u32,
}

impl Wav {
    fn new(path: &Path) -> io::Result<Self> {
        let mut wav = Self { file: File::create(path)?, bytes: 0 };
        wav.settle()?;
        Ok(wav)
    }

    /// One written by [`Self::new`], to go on at its end.
    fn go_on(path: &Path) -> io::Result<Self> {
        let mut file = fs::OpenOptions::new().read(true).write(true).open(path)?;
        let bytes = file.metadata()?.len().saturating_sub(WAV_HEADER as u64) & !1;
        file.set_len(WAV_HEADER as u64 + bytes)?;
        let bytes = u32::try_from(bytes).map_err(io::Error::other)?;
        file.seek(SeekFrom::End(0))?;
        let mut wav = Self { file, bytes };
        wav.settle()?;
        Ok(wav)
    }

    fn push(&mut self, samples: &[f32]) -> io::Result<()> {
        let bytes: Vec<u8> =
            samples.iter().flat_map(|s| ((s.clamp(-1., 1.) * f32::from(i16::MAX)) as i16).to_le_bytes()).collect();
        self.file.write_all(&bytes)?;
        self.bytes += bytes.len() as u32;
        Ok(())
    }

    /// Writes the header for the length so far.
    fn settle(&mut self) -> io::Result<()> {
        let rate = SAMPLE_RATE as u32;
        let mut header = Vec::with_capacity(WAV_HEADER);
        header.extend(b"RIFF");
        header.extend((self.bytes + WAV_HEADER as u32 - 8).to_le_bytes());
        header.extend(b"WAVEfmt ");
        header.extend(16_u32.to_le_bytes());
        header.extend([1_u16, 1].map(u16::to_le_bytes).concat());
        header.extend([rate, rate * 2].map(u32::to_le_bytes).concat());
        header.extend([2_u16, 16].map(u16::to_le_bytes).concat());
        header.extend(b"data");
        header.extend(self.bytes.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.seek(SeekFrom::End(0))?;
        Ok(())
    }
}

/// Puts an AAC copy beside a WAV file, about an eighth of its size, and deletes the WAV once it's there.
fn make_small(wav: &Path) -> io::Result<()> {
    let small = wav.with_extension("m4a");
    // half made, if the app quit while it was being made
    let _ = fs::remove_file(&small);
    // TODO(windows): another way to make it small
    let made = Command::new("/usr/bin/afconvert")
        .args(["-f", "m4af", "-d", "aac", "-b", SMALL_BITS])
        .arg(wav)
        .arg(&small)
        .output()?;
    if !made.status.success() || !small.is_file() {
        let _ = fs::remove_file(&small);
        return Err(io::Error::other(String::from_utf8_lossy(&made.stderr).trim().to_string()));
    }
    fs::remove_file(wav)
}

/// The other way: a small copy as a WAV file like the ones written here, to go on with. The small one goes.
fn make_big(small: &Path, wav: &Path) -> io::Result<()> {
    let (made, whole) = (wav.with_extension("made"), wav.with_extension("whole"));
    let done = big_copy(small, &made).and_then(|()| {
        let mut from = Side::open(&made)?;
        from.file.seek(SeekFrom::Start(from.data))?;
        let mut to = Wav::new(&whole)?;
        let bytes = io::copy(&mut from.file.take(from.samples * 2), &mut to.file)?;
        to.bytes = u32::try_from(bytes).map_err(io::Error::other)?;
        to.settle()?;
        fs::rename(&whole, wav)?;
        fs::remove_file(small)
    });
    let _ = fs::remove_file(&made);
    let _ = fs::remove_file(&whole);
    done
}

/// macOS makes a WAV file of a small copy.
fn big_copy(small: &Path, to: &Path) -> io::Result<()> {
    let out = Command::new("/usr/bin/afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
        .arg(small)
        .arg(to)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

/// How far into the meeting with these notes its kept sound goes; 0 with none.
pub fn ends_at(notes: &Path) -> Millis {
    let Some(folder) = folder(notes) else { return 0 };
    let lines = fs::read_to_string(folder.join("lines.tsv")).unwrap_or_default();
    let ends = ["you", "them"].map(|side| {
        let (wav, small) = (folder.join(format!("{side}.wav")), folder.join(format!("{side}.m4a")));
        let long = Side::open(&wav)
            .ok()
            .map(|side| side.samples * 1_000 / SAMPLE_RATE as u64)
            .or_else(|| small.is_file().then(|| small_length(&small)).flatten());
        long.map_or(0, |long| starts_at(&lines, side).unwrap_or(0) + long)
    });
    ends.into_iter().max().unwrap_or(0)
}

fn small_length(small: &Path) -> Option<Millis> {
    let out = Command::new("/usr/bin/afinfo").arg("-b").arg(small).output().ok()?;
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let words: Vec<&str> = said.split_whitespace().collect();
    let sec = words.iter().position(|word| word.starts_with("sec"))?;
    Some((words.get(sec.checked_sub(1)?)?.parse::<f64>().ok()? * 1_000.).ceil() as Millis)
}

/// A meeting's kept sound, to read again: each side from the file it was kept in, a little at a time.
pub struct Kept {
    sides: [Option<Side>; 2],
    /// How far into the meeting each side's sound started.
    pub from: [Millis; 2],
    /// Copies made to read the small files from, deleted once done.
    made: Vec<PathBuf>,
}

/// One side's sound in a 16 kHz mono WAV file of 16 bits a sample.
struct Side {
    file: File,
    data: u64,
    samples: u64,
}

/// Whether any sound was kept of the meeting with these notes, to read again.
pub fn has_sound(notes: &Path) -> bool {
    folder(notes).is_some_and(|folder| {
        ["you", "them"]
            .iter()
            .any(|side| ["wav", "m4a"].iter().any(|ext| folder.join(format!("{side}.{ext}")).is_file()))
    })
}

impl Kept {
    /// The sound kept of the meeting with these notes. A small copy is first made into a WAV file beside it, which
    /// takes a few seconds for an hour: not on the app's own thread.
    pub fn open(notes: &Path) -> io::Result<Self> {
        let folder = folder(notes).ok_or_else(|| io::Error::other("no folder for meeting audio"))?;
        let lines = fs::read_to_string(folder.join("lines.tsv")).unwrap_or_default();
        let mut kept = Self { sides: [None, None], from: [0, 0], made: Vec::new() };
        // one gone on with is made small once more as it ends
        let _files = FILES.lock();
        for (n, track) in [Track::Me, Track::Them].into_iter().enumerate() {
            let (wav, small) =
                (folder.join(format!("{}.wav", name(track))), folder.join(format!("{}.m4a", name(track))));
            let path = if wav.is_file() {
                wav
            } else if small.is_file() {
                let made = copy_path(name(track));
                kept.made.push(made.clone());
                match big_copy(&small, &made) {
                    // one side never heard, kept before 27 December 2026: a small copy of nothing, which can't be read
                    Err(_) if starts_at(&lines, name(track)).is_none() => continue,
                    done => done?,
                }
                made
            } else {
                continue;
            };
            kept.sides[n] = Some(Side::open(&path)?);
            kept.from[n] = starts_at(&lines, name(track)).unwrap_or(0);
        }
        if kept.sides.iter().all(Option::is_none) {
            return Err(io::Error::other("no sound was kept of this meeting"));
        }
        Ok(kept)
    }

    /// How many samples of a side there are.
    pub fn samples(&self, track: Track) -> u64 {
        self.sides[usize::from(track == Track::Them)].as_ref().map_or(0, |side| side.samples)
    }

    /// Up to `count` samples of a side, from sample `at`.
    pub fn read(&mut self, track: Track, at: u64, count: usize) -> io::Result<Vec<f32>> {
        let Some(side) = self.sides[usize::from(track == Track::Them)].as_mut() else { return Ok(Vec::new()) };
        let count = count.min(side.samples.saturating_sub(at) as usize);
        let mut bytes = vec![0; count * 2];
        side.file.seek(SeekFrom::Start(side.data + at * 2))?;
        side.file.read_exact(&mut bytes)?;
        Ok(bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / f32::from(i16::MAX)).collect())
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        for made in &self.made {
            let _ = fs::remove_file(made);
        }
    }
}

impl Side {
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let bad = |why: &str| io::Error::other(format!("{}: {why}", path.display()));
        let mut head = [0; 12];
        file.read_exact(&mut head)?;
        if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
            return Err(bad("not a WAV file"));
        }
        let mut at = 12;
        let mut format = None;
        loop {
            let mut chunk = [0; 8];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut chunk)?;
            let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
            match &chunk[..4] {
                b"fmt " => {
                    let mut fmt = [0; 16];
                    file.read_exact(&mut fmt)?;
                    let word = |n: usize| u16::from_le_bytes([fmt[n], fmt[n + 1]]);
                    let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                    format = Some((word(0), word(2), rate, word(14)));
                }
                b"data" => {
                    // 0xFFFE: the longer form, which macOS writes, saying the same of plain samples
                    let plain = matches!(format, Some((1 | 0xFFFE, 1, rate, 16)) if rate == SAMPLE_RATE as u32);
                    if !plain {
                        return Err(bad("not 16 kHz mono sound of 16 bits"));
                    }
                    // a file still being written says less than it has: what's there counts
                    let there = file.metadata()?.len().saturating_sub(at + 8);
                    let size = if size == 0 || size > there { there } else { size };
                    return Ok(Self { file, data: at + 8, samples: size / 2 });
                }
                _ => {}
            }
            at += 8 + size + size % 2;
        }
    }
}

/// Copies of small files made to read them, from runs of the app that are over.
fn clear_copies() {
    let mine = format!("loudpaper-{}-", std::process::id());
    for file in fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let copy =
            name.starts_with("loudpaper-") && (name.ends_with(".read.wav") || name.starts_with("loudpaper-again-"));
        if copy && !name.starts_with(&mine) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Where a side's small file is made into one to read, each time somewhere new.
pub(crate) fn copy_path(side: &str) -> PathBuf {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("loudpaper-{}-{n}-{side}.read.wav", std::process::id()))
}

/// When a side's sound started, from `# you.m4a starts at 1200 ms` in the lines kept with it.
fn starts_at(lines: &str, side: &str) -> Option<Millis> {
    lines.lines().find_map(|line| {
        let rest = line.strip_prefix(&format!("# {side}."))?;
        rest.split_once(" starts at ")?.1.strip_suffix(" ms")?.trim().parse().ok()
    })
}

/// Free space where `folder` is, in KB, as `df` says; None if it can't tell.
pub(crate) fn free_kb(folder: &Path) -> Option<u64> {
    // TODO(windows): another way to ask
    let out = Command::new("/bin/df").arg("-Pk").arg(folder).output().ok()?;
    String::from_utf8(out.stdout).ok()?.lines().last()?.split_whitespace().nth(3)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meetings_sound_is_kept_beside_its_notes_as_it_was_heard() {
        let notes = Path::new("/data/Loudpaper/Meetings/Meeting 2026-12-16 14.39.md");
        assert_eq!(folder(notes).unwrap(), Path::new("/data/Loudpaper/Meeting audio/Meeting 2026-12-16 14.39"));

        let dir = std::env::temp_dir().join(format!("loudpaper-kept-audio-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (send, coming) = channel();
        let sound: Vec<f32> = (0..SETTLE_SAMPLES + 5).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        for piece in sound.chunks(1_000) {
            send.send(Part::Sound(Track::Them, piece.to_vec())).unwrap();
        }
        KeptAudio { parts: send, small: false, after: 0, filled: Default::default() }.line(
            Track::Them,
            10,
            900,
            Language::Hindi,
            "haan\ttheek hai",
        );
        Files::new(dir.clone(), false).unwrap().write(&coming, &AtomicBool::new(false));
        let read = voice_speech::read_wav(dir.join("them.wav").to_str().unwrap()).unwrap();
        assert_eq!(read.len(), sound.len());
        assert!(read.iter().zip(&sound).all(|(a, b)| (a - b).abs() < 0.001));
        assert!(fs::read_to_string(dir.join("lines.tsv")).unwrap().ends_with("them\t10\t900\tHindi\thaan theek hai\n"));

        let (send, coming) = channel();
        KeptAudio { parts: send, small: false, after: 0, filled: Default::default() }.discard();
        Files::new(dir.clone(), false).unwrap().write(&coming, &AtomicBool::new(false));
        assert!(!dir.exists(), "nothing is left of one that isn't kept");
    }

    #[test]
    fn to_listen_to_again_it_is_made_small_once_the_meeting_is_over() {
        let dir = std::env::temp_dir().join(format!("loudpaper-small-audio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (send, coming) = channel();
        let audio = KeptAudio { parts: send, small: true, after: 0, filled: Default::default() };
        audio.starts(Track::Me, 0);
        let sound: Vec<f32> = (0..SAMPLE_RATE * 60).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        audio.sound(Track::Me, &sound);
        drop(audio);
        Files::new(dir.clone(), true).unwrap().write(&coming, &AtomicBool::new(false));

        let names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name()).collect();
        assert!(!names.iter().any(|name| name.to_string_lossy().ends_with(".wav")), "{names:?}");
        let small = fs::metadata(dir.join("you.m4a")).unwrap().len();
        assert!(small < (sound.len() * 2 / 6) as u64, "{small} bytes for {} of sound", sound.len() * 2);
        assert!(fs::read_to_string(dir.join("lines.tsv")).unwrap().contains("# you.m4a starts at 0 ms"));

        // the app quit before this one was made small, and left half of it
        let short = dir.join("cut short");
        fs::create_dir_all(&short).unwrap();
        fs::write(short.join("lines.tsv"), "# them.m4a starts at 0 ms\n").unwrap();
        let mut wav = Wav::new(&short.join("them.wav")).unwrap();
        wav.push(&sound).unwrap();
        wav.settle().unwrap();
        drop(wav);
        fs::write(short.join("them.m4a"), "half").unwrap();
        finish_small(&dir);
        assert!(!short.join("them.wav").exists());
        assert!(fs::metadata(short.join("them.m4a")).unwrap().len() > 1_000, "made again, whole");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_meeting_gone_on_with_has_all_its_sound_in_one_piece() {
        let root = std::env::temp_dir().join(format!("loudpaper-gone-on-audio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let notes = root.join("Meetings/Meeting 1.md");
        let dir = folder(&notes).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let tone = |seconds: usize, step: f32| -> Vec<f32> {
            (0..SAMPLE_RATE * seconds).map(|i| (i as f32 * step).sin() * 0.5).collect()
        };
        // one side only at first, from 1 s in, made small as the app opened again
        let (send, coming) = channel();
        let audio = KeptAudio { parts: send, small: true, after: 0, filled: Default::default() };
        audio.starts(Track::Me, 1_000);
        audio.sound(Track::Me, &tone(4, 0.05));
        drop(audio);
        Files::new(dir.clone(), true).unwrap().write(&coming, &AtomicBool::new(false));
        assert!(dir.join("you.m4a").is_file());
        let ends = ends_at(&notes);
        assert!((4_950..5_200).contains(&ends), "{ends}");

        // gone on with 10 s in: both sides, 2 s after that
        let (send, coming) = channel();
        let audio = KeptAudio { parts: send, small: true, after: 10_000, filled: Default::default() };
        audio.starts(Track::Me, 2_000);
        audio.starts(Track::Them, 2_000);
        audio.sound(Track::Me, &tone(3, 0.05));
        audio.sound(Track::Them, &tone(3, 0.03));
        audio.line(Track::Me, 2_000, 3_000, Language::English, "back again");
        drop(audio);
        Files::go_on(dir.clone(), true).unwrap().write(&coming, &AtomicBool::new(false));

        let mut kept = Kept::open(&notes).unwrap();
        assert_eq!(kept.from, [1_000, 12_000]);
        let long = kept.samples(Track::Me) as f32 / SAMPLE_RATE as f32;
        assert!((long - 14.).abs() < 0.2, "{long} s, from 1 s to 15 s");
        let mut loud = |second: usize| {
            let read = kept.read(Track::Me, (second * SAMPLE_RATE) as u64, SAMPLE_RATE / 2).unwrap();
            read.iter().fold(0_f32, |most, sample| most.max(sample.abs()))
        };
        assert!(loud(1) > 0.3 && loud(12) > 0.3, "what was there, and what came after");
        assert!(loud(7) < 0.05, "silent while the app was closed");
        let lines = fs::read_to_string(dir.join("lines.tsv")).unwrap();
        assert!(lines.contains("you\t12000\t13000\tEnglish\tback again"), "{lines}");
        assert_eq!(lines.matches("you.m4a starts at").count(), 1, "{lines}");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sound_cut_off_as_the_mac_restarted_is_gone_on_with() {
        let root = std::env::temp_dir().join(format!("loudpaper-cut-off-audio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let notes = root.join("Meetings/Meeting 1.md");
        let dir = folder(&notes).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("lines.tsv"), "# you.wav starts at 0 ms\n# them.wav starts at 0 ms\n").unwrap();
        // 5 s in the file, 4 of them in its header, and half a sample at the very end
        let tone: Vec<f32> = (0..SAMPLE_RATE * 5).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        for side in ["you.wav", "them.wav"] {
            let mut wav = Wav::new(&dir.join(side)).unwrap();
            wav.push(&tone[..SAMPLE_RATE * 4]).unwrap();
            wav.settle().unwrap();
            drop(wav);
            let mut file = fs::OpenOptions::new().append(true).open(dir.join(side)).unwrap();
            let rest: Vec<u8> =
                tone[SAMPLE_RATE * 4..].iter().flat_map(|s| ((s * 32_767.) as i16).to_le_bytes()).collect();
            file.write_all(&rest).unwrap();
            file.write_all(&[7]).unwrap();
        }
        let ends = ends_at(&notes);
        assert!((3_990..=5_010).contains(&ends), "{ends}");

        let (send, coming) = channel();
        let audio = KeptAudio { parts: send, small: false, after: 8_000, filled: Default::default() };
        for track in [Track::Me, Track::Them] {
            audio.starts(track, 500);
            audio.sound(track, &tone[..SAMPLE_RATE]);
        }
        drop(audio);
        Files::go_on(dir.clone(), false).unwrap().write(&coming, &AtomicBool::new(false));
        for side in ["you.wav", "them.wav"] {
            let read = voice_speech::read_wav(dir.join(side).to_str().unwrap()).unwrap();
            let long = read.len() as f32 / SAMPLE_RATE as f32;
            assert!((long - 9.5).abs() < 0.01, "{side}: {long} s");
            let same = |at: usize, from: usize, n: usize| (0..n).all(|i| (read[at + i] - tone[from + i]).abs() < 0.001);
            assert!(same(0, 0, SAMPLE_RATE * 4), "{side}: what was there");
            assert!(same(SAMPLE_RATE * 17 / 2, 0, SAMPLE_RATE), "{side}: what came after, in its place");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_meetings_sound_goes_once_its_days_are_up() {
        let all = std::env::temp_dir().join(format!("loudpaper-old-audio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&all);
        for meeting in ["Meeting 1", "Meeting 2", "Empty"] {
            fs::create_dir_all(all.join(meeting)).unwrap();
        }
        fs::write(all.join("Meeting 1/you.m4a"), "sound").unwrap();
        fs::write(all.join("Meeting 2/them.m4a"), "sound").unwrap();
        let now = SystemTime::now();
        // the notes kept from before it was read again, written later, don't keep its sound longer
        let backup = fs::File::create(all.join("Meeting 1/notes before reading again.md")).unwrap();
        backup.set_modified(now + DAY * 8).unwrap();
        assert_eq!(old(&all, DAY * 7, now), [all.join("Empty")], "a new one stays");
        let later = now + DAY * 8;
        let mut gone = old(&all, DAY * 7, later);
        gone.sort();
        assert_eq!(gone, [all.join("Empty"), all.join("Meeting 1"), all.join("Meeting 2")]);
        assert!(old(&all, DAY * 30, later).len() == 1, "kept for a month, only the empty one goes");
        fs::remove_dir_all(&all).unwrap();

        let chosen = |days| {
            let mut settings = Settings::default();
            settings.meeting_audio_days = days;
            settings
        };
        assert_eq!(days_kept(&chosen(Some(7))), 7);
        assert_eq!(days_kept(&chosen(None)), 30, "what there is goes within a month even if they never choose");
        assert_eq!(days_kept(&chosen(Some(0))), 30, "turned off, what was kept before still goes by then");
    }

    #[test]
    fn free_space_is_known() {
        assert!(free_kb(&std::env::temp_dir()).is_some_and(|free| free > 0));
    }

    #[test]
    fn kept_sound_is_read_back_a_piece_at_a_time_from_where_each_side_started() {
        let root = std::env::temp_dir().join(format!("loudpaper-read-back-{}", std::process::id()));
        let notes = root.join("Meetings/Meeting 2026-12-19 02.00.md");
        let dir = folder(&notes).unwrap();
        fs::create_dir_all(&dir).unwrap();
        assert!(!has_sound(&notes));
        assert!(Kept::open(&notes).is_err(), "nothing kept");
        let sound: Vec<f32> = (0..40_000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let mut wav = Wav::new(&dir.join("you.wav")).unwrap();
        wav.push(&sound).unwrap();
        wav.settle().unwrap();
        drop(wav);
        fs::write(dir.join("lines.tsv"), "# side\tstart ms\n# you.wav starts at 1250 ms\n").unwrap();
        assert!(has_sound(&notes));
        let mut kept = Kept::open(&notes).unwrap();
        assert_eq!(kept.from, [1_250, 0]);
        assert_eq!((kept.samples(Track::Me), kept.samples(Track::Them)), (40_000, 0));
        let piece = kept.read(Track::Me, 39_000, 5_000).unwrap();
        assert_eq!(piece.len(), 1_000, "no more than there is");
        assert!(piece.iter().zip(&sound[39_000..]).all(|(a, b)| (a - b).abs() < 0.001));
        assert!(kept.read(Track::Them, 0, 100).unwrap().is_empty());
        // a small copy is read through a WAV made from it, gone once done
        Command::new("/usr/bin/afconvert")
            .args(["-f", "m4af", "-d", "aac", "-b", SMALL_BITS])
            .arg(dir.join("you.wav"))
            .arg(dir.join("them.m4a"))
            .output()
            .unwrap();
        let kept = Kept::open(&notes).unwrap();
        let length = kept.samples(Track::Them) as i64;
        assert!((length - 40_000).abs() < 3_000, "{length}");
        let copy = kept.made[0].clone();
        assert!(copy.is_file() && copy.starts_with(std::env::temp_dir()));
        drop(kept);
        assert!(!copy.exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
