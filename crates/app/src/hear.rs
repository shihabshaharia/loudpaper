// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A turn of a meeting heard again, from the sound kept of it: a click on the play sign beside its time.

use crate::kept_audio::{Kept, folder};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::{Millis, session::SAMPLE_RATE, transcript::Track};

/// Played from a little before the turn starts, as its time is shown to the second,
const BEFORE_MS: Millis = 300;
/// to a little after its last line ends;
const AFTER_MS: Millis = 400;
/// and at most this much of a long turn, 2 minutes.
const LONGEST_MS: Millis = 120_000;

/// What's playing: the meeting, the turn, and the player.
static PLAYING: Mutex<Option<(PathBuf, usize, Child)>> = Mutex::new(None);
/// When that began, and how long it is in seconds.
static BEGAN: Mutex<Option<(Instant, f32)>> = Mutex::new(None);
/// The last meeting's sound, kept open while its lines stay as they were: a small copy takes a moment to make ready.
static OPEN: Mutex<Option<(PathBuf, Option<std::time::SystemTime>, Kept)>> = Mutex::new(None);
/// Clicks on a play sign so far: only the last one's turn plays, however long the ones before took to get ready.
static CLICKS: AtomicUsize = AtomicUsize::new(0);

/// Whether this turn of this meeting is playing.
pub fn is_playing(file: &Path, turn: usize) -> bool {
    let Ok(mut playing) = PLAYING.lock() else { return false };
    if let Some((_, _, child)) = playing.as_mut()
        && !matches!(child.try_wait(), Ok(None))
    {
        *playing = None;
    }
    playing.as_ref().is_some_and(|(other, n, _)| other == file && *n == turn)
}

/// How far this turn has played, 0 to 1; None while it isn't.
pub fn how_far(file: &Path, turn: usize) -> Option<f32> {
    if !is_playing(file, turn) {
        return None;
    }
    let (at, seconds) = (*BEGAN.lock().ok()?)?;
    Some((at.elapsed().as_secs_f32() / seconds.max(0.1)).min(1.))
}

/// Whether anything is playing.
pub fn is_on() -> bool {
    let on = PLAYING.lock().ok().and_then(|playing| playing.as_ref().map(|(file, turn, _)| (file.clone(), *turn)));
    on.is_some_and(|(file, turn)| is_playing(&file, turn))
}

/// Stops what's playing.
pub fn stop() {
    if let Ok(mut playing) = PLAYING.lock()
        && let Some((.., mut child)) = playing.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Plays turn `turn` of the meeting with these notes, said by `side` from `from` until `until` (the next turn, if
/// there's one), from its kept sound; stops anything else playing first. Returns at once.
pub fn play(file: PathBuf, turn: usize, side: Track, from: Millis, until: Option<Millis>) {
    play_words(file, turn, side, from, until, None);
}

/// As [`play`], only the line of it that has these words, if there's one.
pub fn play_words(file: PathBuf, turn: usize, side: Track, from: Millis, until: Option<Millis>, words: Option<String>) {
    let click = CLICKS.fetch_add(1, Ordering::SeqCst) + 1;
    stop();
    // from the speakers it would go into the call, and its notes
    if crate::sounds::hushed() {
        return eprintln!("hear: not while a meeting is being recorded");
    }
    thread::spawn(move || {
        let clip = match clip(&file, side, from, until, words.as_deref()) {
            Ok(clip) => clip,
            Err(error) => return eprintln!("hear: {error}"),
        };
        if CLICKS.load(Ordering::SeqCst) != click {
            return;
        }
        let wav = crate::kept_audio::copy_path("hear");
        if !voice_speech::write_wav(&wav.to_string_lossy(), &clip) {
            return eprintln!("hear: couldn't write {}", wav.display());
        }
        let seconds = clip.len() as f32 / SAMPLE_RATE as f32;
        // tries of the app, at night: said, not played
        let player = if std::env::var_os("LOUDPAPER_NO_SOUND").is_some() { "/usr/bin/true" } else { "/usr/bin/afplay" };
        eprintln!(
            "hear: turn {turn}, {seconds:.1} s from {from} ms of {}",
            if side == Track::Me { "you" } else { "them" }
        );
        match Command::new(player).arg(&wav).spawn() {
            Ok(mut child) => {
                if let Ok(mut playing) = PLAYING.lock() {
                    // another was clicked since: that one plays, not this
                    if CLICKS.load(Ordering::SeqCst) != click {
                        let _ = child.kill();
                        let _ = child.wait();
                    } else {
                        if let Some((.., mut before)) = playing.take() {
                            let _ = before.kill();
                            let _ = before.wait();
                        }
                        if let Ok(mut began) = BEGAN.lock() {
                            *began = Some((Instant::now(), seconds));
                        }
                        *playing = Some((file, turn, child));
                    }
                }
            }
            Err(error) => eprintln!("hear: {error}"),
        }
        // the player has the file open by now; once it ends it's not needed
        thread::sleep(Duration::from_secs_f32(seconds + 1.));
        let _ = fs::remove_file(&wav);
    });
}

/// The sound of a side from `from` until its last line before `until` ends.
fn clip(
    file: &Path,
    side: Track,
    from: Millis,
    until: Option<Millis>,
    words: Option<&str>,
) -> Result<Vec<f32>, String> {
    let mut open = OPEN.lock().map_err(|_| "busy")?;
    let lines_at = folder(file).map(|folder| folder.join("lines.tsv"));
    // a meeting just ended may still have been writing its sound when it was opened before
    let changed = lines_at.as_ref().and_then(|at| fs::metadata(at).ok()?.modified().ok());
    if open.as_ref().is_none_or(|(other, when, _)| other != file || *when != changed) {
        *open = None;
        *open = Some((file.to_path_buf(), changed, Kept::open(file).map_err(|error| error.to_string())?));
    }
    let (.., kept) = open.as_mut().ok_or("no sound")?;
    let lines = lines_at.and_then(|at| fs::read_to_string(at).ok()).unwrap_or_default();
    let line = words.and_then(|words| line_with(&lines, side, from, until, words));
    let (start, end) = line.unwrap_or_else(|| span(&lines, side, from, until));
    let n = usize::from(side == Track::Them);
    let sample = |ms: Millis| ms.saturating_sub(kept.from[n]) * SAMPLE_RATE as u64 / 1_000;
    let count = (sample(end) - sample(start)) as usize;
    let clip = kept.read(side, sample(start), count).map_err(|error| error.to_string())?;
    if clip.is_empty() {
        return Err("no sound kept for that".into());
    }
    Ok(clip)
}

/// From when to when to play a turn starting at `from`, by the lines kept with the sound: to the end of its side's last
/// line that starts before `until`. Without those, until the next turn.
fn span(lines: &str, side: Track, from: Millis, until: Option<Millis>) -> (Millis, Millis) {
    let name = if side == Track::Me { "you" } else { "them" };
    let start = from.saturating_sub(BEFORE_MS);
    let ends = lines.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        (parts.next()? == name).then_some(())?;
        let (begins, ends): (Millis, Millis) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        // shown to the second, so a line from a moment before the turn's time is in it
        (begins + 1_000 > from && until.is_none_or(|until| begins < until)).then_some(ends)
    });
    let end = ends.max().map(|end| end + AFTER_MS).or(until).unwrap_or(from + LONGEST_MS);
    (start, end.clamp(start + 500, start + LONGEST_MS))
}

/// From when to when the line of this turn was said that has most of `words`: at least half of them, as what's shown may
/// have been put in other letters since.
fn line_with(lines: &str, side: Track, from: Millis, until: Option<Millis>, words: &str) -> Option<(Millis, Millis)> {
    let name = if side == Track::Me { "you" } else { "them" };
    let split = |text: &str| -> Vec<String> {
        let bare = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        text.split_whitespace().map(bare).filter(|word| !word.is_empty()).collect()
    };
    let sought = split(words);
    let of_turn = lines.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        (parts.next()? == name).then_some(())?;
        let (begins, ends): (Millis, Millis) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let said = split(parts.nth(1)?);
        let has = sought.iter().filter(|word| said.contains(word)).count();
        let here = begins + 1_000 > from && until.is_none_or(|until| begins < until);
        (here && has * 2 >= sought.len().max(1)).then_some((has, begins, ends))
    });
    let (_, begins, ends) = of_turn.max_by_key(|(has, begins, _)| (*has, std::cmp::Reverse(*begins)))?;
    let start = begins.saturating_sub(BEFORE_MS);
    Some((start, (ends + AFTER_MS).clamp(start + 500, start + LONGEST_MS)))
}

/// How many bars the shape of something said is drawn with.
pub const BARS: usize = 26;
/// How loud something said is along it, 0 to 1 for each bar.
pub type Shape = [f32; BARS];
/// What a shape is of: the meeting, and when in it.
type Of = (PathBuf, Millis);
/// The shapes seen so far; None for one that couldn't be read, or is being read.
static SHAPES: Mutex<Vec<(Of, Option<Shape>)>> = Mutex::new(Vec::new());
/// One came in since last asked.
static CAME: AtomicBool = AtomicBool::new(false);
/// Read one at a time: a small copy takes a moment to make ready.
static READING: Mutex<()> = Mutex::new(());

/// The shape of what was said here, by the person or the other side, once it has been read, which this starts the first time. Not while a meeting
/// is being recorded, which comes first.
pub fn shape(file: &Path, side: Track, from: Millis, until: Option<Millis>, words: &str) -> Option<Shape> {
    let mut shapes = SHAPES.lock().ok()?;
    if let Some((_, shape)) = shapes.iter().find(|((of, at), _)| of == file && *at == from) {
        return *shape;
    }
    if crate::sounds::hushed() {
        return None;
    }
    shapes.push(((file.to_path_buf(), from), None));
    let (file, words) = (file.to_path_buf(), words.to_string());
    thread::spawn(move || {
        let _one = READING.lock();
        let Ok(clip) = clip(&file, side, from, until, Some(&words)) else { return };
        if let Ok(mut shapes) = SHAPES.lock()
            && let Some((_, shape)) = shapes.iter_mut().find(|((of, at), _)| *of == file && *at == from)
        {
            *shape = Some(shape_of(&clip));
            CAME.store(true, Ordering::Relaxed);
        }
    });
    None
}

/// Whether a shape came in since this was last asked.
pub fn shape_came() -> bool {
    CAME.swap(false, Ordering::Relaxed)
}

/// How loud each part of it is beside its loudest: a quiet microphone's shows as well as a loud one's.
fn shape_of(clip: &[f32]) -> Shape {
    let mut shape = [0.; BARS];
    for (n, bar) in shape.iter_mut().enumerate() {
        let part = &clip[clip.len() * n / BARS..clip.len() * (n + 1) / BARS];
        *bar = (part.iter().map(|x| x * x).sum::<f32>() / part.len().max(1) as f32).sqrt();
    }
    let loudest = shape.iter().copied().fold(1e-4, f32::max);
    shape.map(|bar| (bar / loudest).sqrt())
}

/// Forgets the sound kept open, and the copy made of it: once its window closes, or the app quits.
pub fn close() {
    stop();
    if let Ok(mut open) = OPEN.lock() {
        *open = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_plays_from_just_before_its_time_to_the_end_of_its_last_line() {
        let lines = "# side\tstart ms\tend ms\tlanguage\twords\n# you.m4a starts at 0 ms\n\
                     you\t1200\t3900\tEnglish\tHello\nthem\t4100\t6000\tEnglish\tHi\nthem\t6200\t9050\tEnglish\tSo\n\
                     you\t9300\t9800\tEnglish\tYes\n";
        assert_eq!(span(lines, Track::Them, 4_000, Some(9_000)), (3_700, 9_450), "both of their lines");
        assert_eq!(span(lines, Track::Me, 1_000, Some(4_000)), (700, 4_300));
        assert_eq!(span(lines, Track::Me, 9_000, None), (8_700, 10_200), "the last turn");
        assert_eq!(span("", Track::Them, 4_000, Some(9_000)), (3_700, 9_000), "no lines: until the next turn");
        assert_eq!(span("", Track::Them, 4_000, None), (3_700, 123_700), "nor a next turn");
    }

    #[test]
    fn an_action_item_plays_only_the_line_it_was_made_in() {
        let lines = "you\t1200\t3900\tEnglish\tHello there.\nyou\t4100\t6000\tEnglish\tI'll send the deck on Friday.\n\
                     them\t6200\t9050\tEnglish\tSend the deck on Friday, good\nyou\t9300\t9800\tEnglish\tYes\n";
        let said = "I'll send the deck on Friday";
        assert_eq!(line_with(lines, Track::Me, 1_000, Some(6_000), said), Some((3_800, 6_400)));
        assert_eq!(line_with(lines, Track::Me, 9_000, None, said), None, "another turn's");
        assert_eq!(line_with("", Track::Me, 1_000, None, said), None);
        let shape = shape_of(&[vec![0.; 26_000], vec![0.2; 26_000]].concat());
        assert_eq!((shape[0], shape[BARS - 1]), (0., 1.));
        assert_eq!(shape_of(&[]), [0.; BARS]);
    }
}
