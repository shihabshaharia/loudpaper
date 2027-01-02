// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The sound of a dictation, on disk only until its words are typed: if the app closes in the middle of one, the next
//! time it opens it offers to finish it. Never of what's said into a password field. In a folder that Time Machine
//! leaves out, so no backup keeps what's deleted here.

use crate::settings;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, SystemTime},
};
use voice_core::session::{SAMPLE_RATE, TakeId};

/// This much is written at a time, so this much at most is lost.
const PIECE: usize = SAMPLE_RATE / 4;
/// Less than this was no dictation.
const SHORTEST: usize = SAMPLE_RATE;
/// One that nobody asked to finish is deleted after this long.
const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);
const ENDING: &str = "pcm";

pub fn folder() -> Option<PathBuf> {
    let data = settings::folder()?;
    let folder = if cfg!(target_os = "macos") {
        std::env::home_dir()?.join("Library/Caches").join(data.file_name()?)
    } else {
        data
    };
    Some(folder.join("Dictation going on"))
}

/// What's done on a thread of its own: a slow disk never holds up the microphone.
enum Do {
    Add(TakeId, Vec<i16>),
    /// Its words are typed, or nobody wants them.
    Delete(TakeId),
}

pub struct SafetyCopy {
    to: Sender<Do>,
    /// The dictations with a copy, and how much of each has been handed on.
    kept: Vec<(TakeId, usize)>,
}

impl SafetyCopy {
    pub fn new(folder: PathBuf) -> Self {
        let (to, coming) = channel();
        thread::spawn(move || write(&folder, &coming));
        Self { to, kept: Vec::new() }
    }

    /// `samples` is all that was said so far; `over`, and there won't be more.
    pub fn said(&mut self, take: TakeId, samples: &[f32], over: bool) {
        let at = self.kept.iter().position(|(of, _)| *of == take).unwrap_or_else(|| {
            self.kept.push((take, 0));
            self.kept.len() - 1
        });
        let done = &mut self.kept[at].1;
        let Some(new) = samples.get(*done..).filter(|new| new.len() >= PIECE || (over && !new.is_empty())) else {
            return;
        };
        *done = samples.len();
        let new = new.iter().map(|sample| (sample.clamp(-1., 1.) * f32::from(i16::MAX)) as i16).collect();
        let _ = self.to.send(Do::Add(take, new));
    }

    /// Deletes those of dictations that are over.
    pub fn keep_only(&mut self, goes_on: impl Fn(TakeId) -> bool) {
        self.kept.retain(|(take, _)| {
            let goes_on = goes_on(*take);
            if !goes_on {
                let _ = self.to.send(Do::Delete(*take));
            }
            goes_on
        });
    }
}

fn write(folder: &Path, coming: &Receiver<Do>) {
    // none for one that couldn't be written: the rest of it alone is no use
    let mut files: HashMap<TakeId, Option<(PathBuf, File)>> = HashMap::new();
    for what in coming {
        match what {
            Do::Add(take, samples) => {
                let file = files.entry(take).or_insert_with(|| {
                    begin(folder, take).inspect_err(|error| eprintln!("safety copy: none of this one: {error}")).ok()
                });
                let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
                if let Some((path, open)) = file
                    && let Err(error) = open.write_all(&bytes)
                {
                    eprintln!("safety copy: stopped: {error}");
                    let _ = fs::remove_file(path);
                    *file = None;
                }
            }
            Do::Delete(take) => {
                if let Some((path, open)) = files.remove(&take).flatten() {
                    drop(open);
                    delete(&path);
                }
            }
        }
    }
}

fn begin(folder: &Path, take: TakeId) -> io::Result<(PathBuf, File)> {
    let mut make = fs::DirBuilder::new();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // nobody else who uses this computer
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        make.mode(0o700);
        options.mode(0o600);
    }
    make.recursive(true).create(folder)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_millis());
    let path = folder.join(format!("{now}-{take}.{ENDING}"));
    let file = options.open(&path)?;
    // let go of when the app closes, however it does: that's how one left behind is told from one going on
    let _ = file.try_lock();
    Ok((path, file))
}

pub fn delete(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        eprintln!("safety copy: couldn't be deleted: {error}");
    }
}

/// A dictation that was going on when the app closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutOff {
    pub path: PathBuf,
    pub seconds: usize,
}

impl CutOff {
    pub fn samples(&self) -> io::Result<Vec<f32>> {
        let bytes = fs::read(&self.path)?;
        let sample = |pair: &[u8; 2]| f32::from(i16::from_le_bytes(*pair)) / f32::from(i16::MAX);
        Ok(bytes.as_chunks().0.iter().map(sample).collect())
    }

    /// As in "2 min 18 s".
    pub fn length(&self) -> String {
        match (self.seconds / 60, self.seconds % 60) {
            (0, seconds) => format!("{seconds} s"),
            (minutes, 0) => format!("{minutes} min"),
            (minutes, seconds) => format!("{minutes} min {seconds} s"),
        }
    }
}

/// Those left behind, oldest first. Deletes the ones too old or too short to ask about.
pub fn cut_off(folder: &Path, now: SystemTime) -> Vec<CutOff> {
    let mut found = Vec::new();
    for path in fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if path.extension().is_none_or(|ending| ending != ENDING) {
            continue;
        }
        // another copy of the app is writing it
        let Ok(file) = OpenOptions::new().write(true).open(&path) else { continue };
        if file.try_lock().is_err() {
            continue;
        }
        let Ok(about) = file.metadata() else { continue };
        drop(file);
        let samples = about.len() as usize / 2;
        let old = about.modified().is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > KEPT_FOR));
        if old || samples < SHORTEST {
            delete(&path);
        } else {
            found.push(CutOff { path, seconds: samples / SAMPLE_RATE });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRASHES_IN: &str = "LOUDPAPER_TEST_CRASHES_IN";

    fn here(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("loudpaper-safety-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn voice(seconds: usize) -> Vec<f32> {
        (0..seconds * SAMPLE_RATE).map(|at| (at as f32 / 20.).sin() * 0.5).collect()
    }

    fn files(folder: &Path) -> usize {
        fs::read_dir(folder).map_or(0, Iterator::count)
    }

    fn soon(is: impl Fn() -> bool) -> bool {
        (0..500).any(|_| {
            is() || {
                thread::sleep(Duration::from_millis(10));
                false
            }
        })
    }

    /// Not a test by itself: the app the next one lets crash while somebody talks.
    #[test]
    #[ignore = "run by a_crash_leaves_what_was_said"]
    fn crashes_while_they_talk() {
        let Some(folder) = std::env::var_os(CRASHES_IN).map(PathBuf::from) else { return };
        let mut copy = SafetyCopy::new(folder.clone());
        let voice = voice(3);
        for said in (0..=voice.len()).step_by(SAMPLE_RATE / 60) {
            copy.said(7, &voice[..said], false);
        }
        let written = || {
            let all = fs::read_dir(&folder).into_iter().flatten().flatten();
            all.filter_map(|file| file.metadata().ok()).map(|about| about.len() as usize / 2).sum::<usize>()
        };
        assert!(soon(|| written() + PIECE + SAMPLE_RATE / 60 >= voice.len()));
        std::process::abort();
    }

    #[test]
    fn a_crash_leaves_what_was_said() {
        let folder = here("crash");
        let crashed = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "safety_copy::tests::crashes_while_they_talk", "--ignored"])
            .env(CRASHES_IN, &folder)
            .output()
            .expect("it ran");
        assert!(!crashed.status.success(), "it was meant to crash");
        let found = cut_off(&folder, SystemTime::now());
        assert_eq!(found.len(), 1);
        let (said, heard) = (voice(3), found[0].samples().expect("its sound"));
        assert!(heard.len() + PIECE + SAMPLE_RATE / 60 >= said.len(), "{} of {}", heard.len(), said.len());
        assert!(heard.iter().zip(&said).all(|(heard, said)| (heard - said).abs() < 0.001));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn its_deleted_once_its_over_and_not_before() {
        let folder = here("over");
        let mut copy = SafetyCopy::new(folder.clone());
        copy.said(1, &voice(2), true);
        copy.said(2, &voice(2), false);
        assert!(soon(|| files(&folder) == 2));
        assert_eq!(cut_off(&folder, SystemTime::now()), [], "both still go on");
        copy.keep_only(|take| take == 2);
        assert!(soon(|| files(&folder) == 1));
        copy.keep_only(|take| take == 2);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(files(&folder), 1);
        copy.keep_only(|_| false);
        assert!(soon(|| files(&folder) == 0));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn old_ones_and_slips_are_deleted_unasked() {
        let folder = here("old");
        fs::create_dir_all(&folder).expect("a folder");
        fs::write(folder.join("1-1.pcm"), vec![0; 2 * SAMPLE_RATE * 138]).expect("written");
        fs::write(folder.join("2-1.pcm"), vec![0; 100]).expect("written");
        let found = cut_off(&folder, SystemTime::now());
        assert_eq!(found.iter().map(CutOff::length).collect::<Vec<_>>(), ["2 min 18 s"]);
        assert_eq!(files(&folder), 1, "the slip is gone");
        assert_eq!(cut_off(&folder, SystemTime::now() + KEPT_FOR + Duration::from_secs(60)), []);
        assert_eq!(files(&folder), 0);
        let _ = fs::remove_dir_all(folder);
    }
}
