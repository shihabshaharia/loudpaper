// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Meeting summaries and Ask, from the notes model on this Mac (crates/notes), or from Gemini with their own key if
//! they chose that, or a summary by their own Claude or Codex: never one in place of the other when it fails. The model starts when first needed, is
//! shared by both, and stops after a few quiet minutes: it holds about 3.5 GB while loaded.

use crate::{
    meetings_window::{
        AskBackend, Scope,
        notes::{summary_path, write_whole},
    },
    own_ai,
    sounds::{self, Sound},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex, Once, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use voice_core::settings::OwnAi;
use voice_notes::{Engine, Error, Notes};

/// The model `scripts/fetch-notes-model.sh` downloads.
const MODEL: &str = "gemma-4-E2B_q4_0-it.gguf";
/// How the reason begins when there's no summary as its model isn't here.
const NO_MODEL: &str = "The summary model";
/// How long the model stays loaded after its last use.
const QUIET: Duration = Duration::from_secs(180);

/// The loaded model, and when it was last used.
static LOADED: Mutex<Option<(Notes, Instant)>> = Mutex::new(None);
/// The model is answering a question (or loading for one), not writing a summary: what to say to the next one.
static ANSWERING: AtomicBool = AtomicBool::new(false);

/// What asks the model, whichever it is.
type Asking<'a> = Notes<&'a mut dyn Engine>;

/// Who writes the summaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writer {
    Mac,
    Gemini,
    Own(OwnAi),
}

pub fn writer() -> Writer {
    match own_ai::writes() {
        Some(ai) => Writer::Own(ai),
        None if crate::gemini::chosen() => Writer::Gemini,
        None => Writer::Mac,
    }
}

/// The company that gets what was said, unless it stays on this Mac.
pub fn goes_to() -> Option<&'static str> {
    match writer() {
        Writer::Mac => None,
        Writer::Gemini => Some("Google"),
        Writer::Own(ai) => Some(own_ai::company(ai)),
    }
}

/// Whether this meeting may go to who writes the summaries without being asked: not one from before they were chosen.
fn may_go(path: &Path) -> bool {
    let since = match writer() {
        Writer::Mac => return true,
        Writer::Gemini => crate::gemini::since(),
        Writer::Own(_) => Some(own_ai::since()),
    };
    since.zip(fs::metadata(path).and_then(|m| m.modified()).ok()).is_some_and(|(since, at)| at >= since)
}

/// Runs `work` with who writes the summaries. One of theirs starts a program for each thing it's asked.
fn with_writer<T>(work: impl FnOnce(&mut Asking) -> Result<T, Error>) -> Result<T, String> {
    match writer() {
        Writer::Own(ai) => work(&mut Notes::new(&mut own_ai::Writes::start(ai)?)).map_err(|error| error.to_string()),
        _ => with(true, work),
    }
}

/// Runs `work` with Gemini if they chose it, or with the model on this Mac.
fn with<T>(wait: bool, work: impl FnOnce(&mut Asking) -> Result<T, Error>) -> Result<T, String> {
    if !crate::settings::load().by_gemini {
        return with_model(wait, |notes| work(&mut Notes::new(&mut notes.engine)));
    }
    // nothing to load or to share: a question needn't wait for a summary
    work(&mut Notes::new(&mut crate::gemini::start(wait)?)).map_err(|error| error.to_string())
}

/// Runs `work` with the model on this Mac even if Gemini writes the summaries, or says so if something else has it.
pub fn on_this_mac<T>(work: impl FnOnce(&mut dyn Engine) -> Result<T, Error>) -> Result<T, String> {
    with_model(false, |notes| work(&mut notes.engine))
}

/// Lets the model go now.
#[cfg(test)]
pub fn let_go() {
    *LOADED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

/// Runs `work` with the model on this Mac, starting it if it isn't running. Waits while another question or summary has it, or
/// with `wait` false says it's busy instead.
fn with_model<T>(wait: bool, work: impl FnOnce(&mut Notes) -> Result<T, Error>) -> Result<T, String> {
    let mut loaded = match LOADED.try_lock() {
        Ok(loaded) => loaded,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) if wait => LOADED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
        Err(TryLockError::WouldBlock) if ANSWERING.load(Ordering::Relaxed) => {
            return Err("Loudpaper is still answering the last question. Ask again once it has.".into());
        }
        Err(TryLockError::WouldBlock) => {
            return Err("Loudpaper is writing a meeting's summary. Ask again in a minute.".into());
        }
    };
    // a question is asked without waiting; a summary waits its turn
    ANSWERING.store(!wait, Ordering::Relaxed);
    if loaded.is_none() {
        let model = crate::models_folder().join(MODEL);
        if !model.is_file() {
            let coming = crate::fetch::fetcher().map(crate::fetch::Fetcher::status).unwrap_or_default();
            return Err(match coming.line() {
                Some(line) if coming.coming(crate::fetch::Pack::Summaries) => {
                    format!("{NO_MODEL} is still downloading ({line}).")
                }
                _ if crate::settings::load().summaries == Some(false) => {
                    "Summaries are off. In Settings, under Meetings, choose who writes them.".into()
                }
                _ if own_ai::writes().is_some() => {
                    "Loudpaper’s own model isn’t on this Mac. Choose Claude or Codex beside the question.".into()
                }
                _ => format!("{NO_MODEL} isn’t downloaded yet."),
            });
        }
        let started = Instant::now();
        let notes = Notes::start(&model).map_err(|error| error.to_string())?;
        eprintln!("notes: model loaded in {:?}", started.elapsed());
        *loaded = Some((notes, Instant::now()));
        stop_when_quiet();
    }
    let (notes, used) = loaded.as_mut().expect("loaded above");
    let done = work(notes);
    *used = Instant::now();
    if let Err(Error::Engine(error)) = &done {
        // the server may have died (it holds gigabytes, so macOS may end it): start afresh next time
        eprintln!("notes: {error}; the model starts again when next needed");
        *loaded = None;
    }
    done.map_err(|error| error.to_string())
}

/// Once: a thread that lets the model go after `QUIET` without use.
fn stop_when_quiet() {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        thread::spawn(|| {
            loop {
                thread::sleep(Duration::from_secs(20));
                let mut loaded = LOADED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if loaded.as_ref().is_some_and(|(_, used)| used.elapsed() > QUIET) {
                    // dropping it stops the server
                    *loaded = None;
                    eprintln!("notes: model stopped after {QUIET:?} unused");
                }
            }
        });
    });
}

/// Writes the meeting's summary beside its notes, in the background. One that's there stays until the new one is ready.
pub fn summarize_later(file: PathBuf) {
    if crate::settings::load().summaries == Some(false) {
        return eprintln!("notes: summaries are off; none for {}", crate::app_log::file_name(&file));
    }
    if let Ok(mut writing) = WRITING.lock() {
        if writing.contains(&file) {
            return;
        }
        writing.push(file.clone());
    }
    if let Ok(mut failed) = FAILED.lock() {
        failed.retain(|(other, _)| *other != file);
    }
    thread::spawn(move || {
        let started = Instant::now();
        let last = last_like(&file);
        match with_writer(|notes| notes.summarize(&file, last.as_deref())) {
            // deleted in the Meetings window while it was being written: no summary left behind for it
            Ok(_) if !file.exists() => eprintln!("notes: {} was deleted; no summary", crate::app_log::file_name(&file)),
            Ok(summary) if summary.trim().is_empty() => couldnt(&file, "the model had nothing to say".into()),
            Ok(summary) => match write_whole(&summary_path(&file), &summary) {
                Ok(()) => {
                    eprintln!("notes: summary written in {:?}", started.elapsed());
                    sounds::play(Sound::Ready);
                    if let Ok(mut ready) = READY.lock() {
                        ready.push(file.clone());
                    }
                }
                Err(error) => couldnt(&file, error.to_string()),
            },
            Err(error) => couldnt(&file, error),
        }
        if let Ok(mut writing) = WRITING.lock() {
            writing.retain(|other| *other != file);
        }
    });
}

/// How old the last meeting like one may be, 45 days, to be read with it.
const LAST_WITHIN: i64 = 45 * 24 * 60;

/// The last meeting before this one with its name and a summary, to understand this one by. One from before they chose
/// who writes them doesn't go there.
fn last_like(file: &Path) -> Option<PathBuf> {
    use crate::meetings_window::{folders::called, notes};
    let all = notes::list(&crate::meetings_window::folder()?);
    let this = all.iter().find(|one| one.path == file)?;
    let (name, held) = (called(this)?, this.at().minutes());
    all.iter()
        .filter(|one| (held - LAST_WITHIN..held).contains(&one.at().minutes()) && called(one).as_ref() == Some(&name))
        .filter(|one| summary_path(&one.path).exists() && may_go(&one.path))
        .max_by_key(|one| one.at().minutes())
        .map(|one| one.path.clone())
}

/// The meetings whose summaries have just been written.
static READY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Those written since it was last asked.
pub fn ready() -> Vec<PathBuf> {
    READY.lock().map(|mut ready| std::mem::take(&mut *ready)).unwrap_or_default()
}

/// Notes cut short this long ago at most, 2 days, get their summary when the app starts again: older ones were seen.
const CUT_SHORT_WITHIN: Duration = Duration::from_secs(2 * 24 * 60 * 60);

/// Notes changed this lately, 5 minutes, may be another copy of the app's meeting still going.
pub const STILL_GOING: Duration = Duration::from_secs(5 * 60);

/// Meetings under `root` that stopped being recorded when the app closed, with words in them and no summary: to be
/// given the summary they'd have had, once no meeting is being recorded.
pub fn cut_short_now(root: &Path) -> Vec<PathBuf> {
    let mut files = cut_short(root, std::time::SystemTime::now());
    // one from before they chose who writes them goes there only when they ask
    files.retain(|file| may_go(file));
    files
}

/// Notes the app closed during no longer ago than this are offered to be gone on with: the call may be going on still.
const GO_ON_WITHIN: Duration = Duration::from_secs(60 * 60);

/// The last meeting under `root` that stopped being recorded when the app closed, if that was just now.
pub fn to_go_on(root: &Path) -> Option<PathBuf> {
    last_stopped(root, std::time::SystemTime::now())
}

fn last_stopped(root: &Path, now: std::time::SystemTime) -> Option<PathBuf> {
    let at = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
    crate::meetings_window::notes::list(root)
        .into_iter()
        .filter(|m| m.notes.unfinished && !crate::meeting::recording(&m.path))
        .filter_map(|m| Some((at(&m.path)?, m.path)))
        .filter(|(at, _)| now.duration_since(*at).is_ok_and(|age| age < GO_ON_WITHIN))
        .max()
        .map(|(_, path)| path)
}

fn cut_short(root: &Path, now: std::time::SystemTime) -> Vec<PathBuf> {
    let recent = |path: &Path| {
        fs::metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| (STILL_GOING..CUT_SHORT_WITHIN).contains(&age)))
    };
    crate::meetings_window::notes::list(root)
        .into_iter()
        .filter(|m| m.notes.unfinished && !m.notes.turns.is_empty())
        .filter(|m| recent(&m.path) && !summary_path(&m.path).exists())
        .filter(|m| !crate::meeting::recording(&m.path))
        .map(|m| m.path)
        .collect()
}

/// The meetings whose summaries are being written, or wait to be.
static WRITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The meetings whose summary couldn't be written the last time it was tried, and why.
static FAILED: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

fn couldnt(file: &Path, why: String) {
    eprintln!("notes: no summary: {why}");
    if let Ok(mut failed) = FAILED.lock() {
        failed.push((file.to_path_buf(), why));
    }
}

/// Writes the summaries that only waited for their model, now that it's here.
pub fn model_came() {
    let waited = |(file, why): &(PathBuf, String)| (why.starts_with(NO_MODEL) && file.exists()).then(|| file.clone());
    let files: Vec<PathBuf> =
        FAILED.lock().map(|failed| failed.iter().filter_map(waited).collect()).unwrap_or_default();
    files.into_iter().for_each(summarize_later);
}

/// Why this meeting's summary couldn't be written, if the last try failed.
pub fn failure(file: &Path) -> Option<String> {
    FAILED.lock().ok()?.iter().find(|(other, _)| other == file).map(|(_, why)| why.clone())
}

/// Whether this meeting's summary is on its way.
pub fn is_writing(file: &Path) -> bool {
    WRITING.lock().is_ok_and(|writing| writing.iter().any(|other| other == file))
}

/// Whether any summary is on its way.
pub fn is_writing_any() -> bool {
    WRITING.lock().is_ok_and(|writing| !writing.is_empty())
}

/// Ask in the Meetings window, answered by the notes model.
pub struct LocalAsk;

impl AskBackend for LocalAsk {
    fn ask(
        &self,
        question: &str,
        before: &[(String, String)],
        scope: Scope,
        _: &dyn Fn(&str),
    ) -> Result<(String, Vec<PathBuf>), String> {
        let scope = match scope {
            Scope::Meeting(path) => voice_notes::Scope::Meeting(path),
            Scope::Folder(path) => voice_notes::Scope::Folder(path),
            Scope::All(path) => voice_notes::Scope::All(path),
        };
        let answer = with(false, |notes| notes.ask_on(question, before, scope))?;
        Ok((answer.text, answer.sources))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meeting_cut_short_lately_with_words_and_no_summary_gets_one() {
        let root = std::env::temp_dir().join(format!("loudpaper-cut-short-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Clients")).unwrap();
        let said =
            "# Booking page\n\n<!-- 3:00 long -->\n<!-- still being recorded -->\n\n**You** · 0:00\nLet's ship it.\n";
        fs::write(root.join("Clients/Meeting 2026-12-16 11.05.md"), said).unwrap();
        fs::write(root.join("Meeting 2026-12-16 12.00.md"), said.replace("<!-- still being recorded -->\n", ""))
            .unwrap();
        fs::write(root.join("Meeting 2026-12-16 13.00.md"), said).unwrap();
        fs::write(summary_path(&root.join("Meeting 2026-12-16 13.00.md")), "## Booking page").unwrap();
        let empty = "# Nothing\n\n<!-- 0:00 long -->\n<!-- still being recorded -->\n";
        fs::write(root.join("Meeting 2026-12-16 14.00.md"), empty).unwrap();
        let now = std::time::SystemTime::now() + STILL_GOING;
        assert_eq!(cut_short(&root, now), [root.join("Clients/Meeting 2026-12-16 11.05.md")]);
        assert!(cut_short(&root, now - STILL_GOING).is_empty(), "just changed: maybe still going");
        assert!(cut_short(&root, now + CUT_SHORT_WITHIN).is_empty(), "long ago: seen already");
        // to go on with: the last one written, also one nobody has spoken in yet; never one that was stopped
        let last = root.join("Meeting 2026-12-16 14.00.md");
        let later = std::time::SystemTime::now() + Duration::from_secs(2);
        fs::File::options().write(true).open(&last).unwrap().set_modified(later).unwrap();
        assert_eq!(last_stopped(&root, now), Some(last));
        assert_eq!(last_stopped(&root, now + GO_ON_WITHIN), None, "over an hour ago: that call is over");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[ignore = "needs models/"]
    fn ask_answers_from_the_meetings_with_where_it_found_it() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../notes/tests/fixtures");
        let (text, sources) =
            LocalAsk.ask("What discount did Acme get?", &[], Scope::All(fixtures.clone()), &|_| {}).expect("an answer");
        eprintln!("{text}\n{sources:?}");
        assert!(sources[0].ends_with("Clients/Meeting 2026-12-02 14.00.md"), "{sources:?}");
    }
}
