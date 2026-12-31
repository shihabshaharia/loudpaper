// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A meeting transcribed again from the sound kept of it, when its words came out wrong: read as it was while it went
//! on, a sentence or two at a time, so a dictation in between waits for no more than that.

use crate::{
    app_log::file_name, kept_audio::Kept, meeting::Meeting, meetings_window::notes::summary_path, reader::Spoken,
};
use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};
use voice_core::{Millis, session::TakeId};
use voice_speech::Models;

/// Meeting time fed to it at a go.
const STEP_MS: Millis = 1_000;
/// At most this many steps each time it's tended, so the app stays quick.
const STEPS_AT_ONCE: usize = 30;
/// Sentences waiting to be read, at most, before more of the sound is fed.
const WAITING: usize = 6;
/// Sentences with the speech helper at once, at most.
const WITH_HELPER: usize = 2;

/// The meetings asked for, from the Meetings window.
static ASKED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// Those asked for or being read again, and how far, 0 to 1.
static GOING: Mutex<Vec<(PathBuf, f32)>> = Mutex::new(Vec::new());
/// Why the last try of each couldn't be done.
static FAILED: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Transcribes the meeting with these notes again from its kept sound, after any asked for before.
pub fn ask(file: PathBuf) {
    if let Ok(mut going) = GOING.lock() {
        if going.iter().any(|(other, _)| *other == file) {
            return;
        }
        going.push((file.clone(), 0.));
    }
    if let Ok(mut failed) = FAILED.lock() {
        failed.retain(|(other, _)| *other != file);
    }
    if let Ok(mut asked) = ASKED.lock() {
        asked.push(file);
    }
}

/// How far it is with this meeting, 0 to 1, if it's asked for or going.
pub fn progress(file: &Path) -> Option<f32> {
    GOING.lock().ok()?.iter().find(|(other, _)| other == file).map(|(_, done)| *done)
}

/// Why this meeting couldn't be transcribed again, the last time it was tried.
pub fn failure(file: &Path) -> Option<String> {
    FAILED.lock().ok()?.iter().find(|(other, _)| other == file).map(|(_, why)| why.clone())
}

fn set_progress(file: &Path, done: f32) {
    if let Ok(mut going) = GOING.lock()
        && let Some((_, was)) = going.iter_mut().find(|(other, _)| other == file)
    {
        *was = done;
    }
}

/// One cut short is read again before its first summary: if it couldn't be, that's written from the notes as they are.
fn no_summary(file: PathBuf) -> Option<PathBuf> {
    (file.exists() && !summary_path(&file).exists()).then_some(file)
}

fn done(file: &Path, failed: Option<String>) {
    if let Ok(mut going) = GOING.lock() {
        going.retain(|(other, _)| other != file);
    }
    if let Some(why) = failed {
        eprintln!("again: {}: {why}", file_name(file));
        if let Ok(mut all) = FAILED.lock() {
            all.push((file.to_path_buf(), why));
        }
    }
}

/// The meetings being transcribed again, one at a time.
#[derive(Default)]
pub struct Again {
    waiting: VecDeque<PathBuf>,
    /// The sound of the next, being got ready on a thread of its own.
    opening: Option<(PathBuf, Receiver<io::Result<Kept>>)>,
    going: Option<Going>,
}

struct Going {
    meeting: Meeting,
    file: PathBuf,
    /// Sentences heard, not yet sent to be read.
    unsent: VecDeque<(TakeId, Vec<f32>)>,
}

impl Again {
    /// The meeting being read again, to give the speech helper's answers to.
    pub fn meeting(&mut self) -> Option<&mut Meeting> {
        self.going.as_mut().map(|going| &mut going.meeting)
    }

    /// Takes it on a step: `busy` while a meeting is being recorded or finished, when none is started; `read` sends a
    /// sentence to the speech helper. The notes it's done with, to have their summary written again.
    pub fn tend(
        &mut self,
        models: impl FnOnce() -> Models,
        busy: bool,
        mut read: impl FnMut(TakeId, Vec<f32>, Spoken),
    ) -> Option<PathBuf> {
        if let Ok(mut asked) = ASKED.lock() {
            self.waiting.extend(asked.drain(..));
        }
        if let Some(going) = &mut self.going {
            // a meeting being recorded comes first: this waits, its sentences with the helper still answered
            if busy {
                return None;
            }
            let (mut share, mut fed) = going.meeting.replayed();
            for _ in 0..STEPS_AT_ONCE {
                if fed || going.unsent.len() >= WAITING {
                    break;
                }
                going.unsent.extend(going.meeting.replay(STEP_MS));
                (share, fed) = going.meeting.replayed();
            }
            while going.meeting.unread() - going.unsent.len() < WITH_HELPER
                && let Some((take, samples)) = going.unsent.pop_front()
            {
                let spoken = going.meeting.spoken(take);
                read(take, samples, spoken);
            }
            // the last tenth is for the sentences still to read, and writing the notes
            set_progress(&going.file, share * 0.9);
            if fed && going.meeting.unread() == 0 {
                let mut going = self.going.take()?;
                let replaced = going.meeting.finish_again();
                // under what the notes call each voice now, so naming one later teaches Loudpaper that voice
                if let Ok(real) = &replaced {
                    going.meeting.remember_voices(real);
                }
                eprintln!("again: done with {}", file_name(&going.file));
                done(&going.file, replaced.as_ref().err().cloned());
                return replaced.ok().or_else(|| no_summary(going.file));
            }
            return None;
        }
        if let Some((file, coming)) = &self.opening {
            let kept = match coming.try_recv() {
                Ok(kept) => kept,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err(io::Error::other("its sound couldn't be read")),
            };
            let file = file.clone();
            self.opening = None;
            match kept.map_err(|error| error.to_string()).and_then(|kept| Meeting::again(&models(), &file, kept)) {
                Ok(meeting) => {
                    eprintln!("again: reading {} again", file_name(&file));
                    self.going = Some(Going { meeting, file, unsent: VecDeque::new() });
                }
                Err(why) => {
                    done(&file, Some(why));
                    return no_summary(file);
                }
            }
            return None;
        }
        if !busy && let Some(file) = self.waiting.pop_front() {
            let (send, coming) = channel();
            let path = file.clone();
            thread::spawn(move || {
                let _ = send.send(Kept::open(&path));
            });
            self.opening = Some((file, coming));
        }
        None
    }
}
