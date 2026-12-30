// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Meeting summaries and questions about meetings, answered by a model on this computer, or by Gemini with the
//! person's own key if they choose it.
//!
//! Everything here blocks while the model writes (seconds to a minute): call it off the app's own thread.
//! [`Notes`] holds the model; [`Notes::summarize`] writes one meeting's notes, and [`Notes::ask`] answers a question
//! about one meeting, a folder of them, or all of them, with the meetings it drew from.

pub mod ask;
pub mod chat;
pub mod day;
pub mod engine;
pub mod gemini;
pub mod library;
pub mod meeting;
mod promise;
pub mod server;
pub mod summary;
pub mod to_do;
pub mod yours;

use std::fmt;
use std::path::{Path, PathBuf};

pub use engine::{Engine, Message, Role};
pub use meeting::Meeting;
pub use server::Server;

#[derive(Debug)]
pub enum Error {
    /// A meeting file or folder that couldn't be read.
    Read(PathBuf, std::io::Error),
    /// The model couldn't start or answer.
    Engine(String),
    /// Google gave no answer: why, in words for the person.
    Service(String),
    /// A meeting with nothing said in it: nothing to summarise.
    NothingSaid(PathBuf),
}

impl Error {
    /// What went wrong, without the file's name: safe for a log.
    pub fn why(&self) -> String {
        match self {
            Error::Read(_, e) => e.kind().to_string(),
            Error::Engine(message) | Error::Service(message) => message.clone(),
            Error::NothingSaid(_) => "nothing was said".into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Read(path, e) => write!(f, "{}: {e}", path.display()),
            Error::Engine(e) => write!(f, "the notes model: {e}"),
            Error::Service(why) => f.write_str(why),
            Error::NothingSaid(path) => write!(f, "{}: nothing was said in this meeting", path.display()),
        }
    }
}

impl std::error::Error for Error {}

/// What a question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// One meeting's notes file.
    Meeting(PathBuf),
    /// The meetings in a folder and its subfolders.
    Folder(PathBuf),
    /// Every meeting: the app's Meetings folder.
    All(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The answer as Markdown. Across meetings, [1] or [1, 2] after a fact name the `sources` it came from.
    pub text: String,
    /// The meetings' notes files the answer drew from, in the order it cites them; the one meeting for one meeting.
    pub sources: Vec<PathBuf>,
}

/// The model, kept loaded between questions.
pub struct Notes<E: Engine = Server> {
    pub engine: E,
}

impl Notes<Server> {
    /// Starts the model in `model` (a GGUF file) with llama-server; it stops when this is dropped.
    pub fn start(model: &Path) -> Result<Self, Error> {
        Ok(Self { engine: Server::start(model, server::Options::default())? })
    }
}

impl<E: Engine> Notes<E> {
    pub fn new(engine: E) -> Self {
        Self { engine }
    }

    /// The meeting in `path` written up as Markdown notes: a "## " section a topic, then what's to do: by them, and by others for them.
    /// `last` is the meeting like it before, read only to understand this one by.
    pub fn summarize(&mut self, path: &Path, last: Option<&Path>) -> Result<String, Error> {
        let meeting = Meeting::read(path)?.only_the_call();
        let last = last.and_then(|last| Meeting::read(last).ok());
        let notes = summary::summarize(&mut self.engine, &meeting, last.as_ref())?;
        // the notes are worth having without them
        let promises = yours::promised(&mut self.engine, &meeting);
        Ok(yours::with_promises(&notes, &promises))
    }

    /// The answer to a question about one meeting, a folder of them, or all of them. Dates in the question
    /// ("last week") count from today on this Mac.
    pub fn ask(&mut self, question: &str, scope: Scope) -> Result<Answer, Error> {
        self.ask_on(question, &[], scope)
    }

    /// The same, for a question that goes on from others: those before it with their answers, oldest first.
    pub fn ask_on(&mut self, question: &str, before: &[(String, String)], scope: Scope) -> Result<Answer, Error> {
        let today = day::today().ok_or_else(|| Error::Engine("couldn't tell today's date".into()))?;
        ask::ask_on(&mut self.engine, question, before, &scope, today)
    }
}
