//! A turn of a meeting heard again, from the sound kept of it: a click on the play sign beside its time.

use crate::kept_audio::{Kept, folder};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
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
    let click = CLICKS.fetch_add(1, Ordering::SeqCst) + 1;
    stop();
    // from the speakers it would go into the call, and its notes
    if crate::sounds::hushed() {
        return eprintln!("hear: not while a meeting is being recorded");
    }
    thread::spawn(move || {
        let clip = match clip(&file, side, from, until) {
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
fn clip(file: &Path, side: Track, from: Millis, until: Option<Millis>) -> Result<Vec<f32>, String> {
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
    let (start, end) = span(&lines, side, from, until);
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
}
