// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Try summaries and Ask by hand, on the fixture meetings or any folder of notes files:
//!
//! ```sh
//! cargo run -p voice-notes --example ask -- summarize "crates/notes/tests/fixtures/Meetings/Team/Meeting 2026-12-01 10.00.md"
//! cargo run -p voice-notes --example ask -- ask "How many seats did Acme renew for?" --all crates/notes/tests/fixtures/Meetings
//! cargo run -p voice-notes --example ask -- ask "When is the migration?" --folder crates/notes/tests/fixtures/Meetings/Team
//! cargo run -p voice-notes --example ask -- ask "What did Dana ask for?" --meeting <file.md>
//! ```
//!
//! `--gemini <file>` asks Gemini instead, with the key in that file (never shown): what's asked goes to Google, so only
//! for made-up meetings like those in tests/compare. `--model <file.gguf>` picks another model; the default is the one scripts/fetch-notes-model.sh fetches.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use voice_notes::gemini::{Gemini, Key};
use voice_notes::{Engine, Error, Notes, Scope};

const USAGE: &str = "usage: ask summarize <meeting.md> [--last <meeting.md>] | ask ask <question> (--meeting <file> | --folder <dir> | --all <dir>) \
                     [--model <file.gguf>]";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/gemma-4-E2B_q4_0-it.gguf");
    if let Some(i) = args.iter().position(|a| a == "--model") {
        if i + 1 >= args.len() {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
        model = PathBuf::from(args.remove(i + 1));
        args.remove(i);
    }
    // `--seed N`: the same answer each time, to compare one way of asking with another
    let mut seed = None;
    if let Some(i) = args.iter().position(|a| a == "--seed") {
        seed = args.get(i + 1).and_then(|n| n.parse().ok());
        args.drain(i..(i + 2).min(args.len()));
    }
    if let Some(i) = args.iter().position(|a| a == "--gemini") {
        let file = args.get(i + 1).cloned().unwrap_or_default();
        args.drain(i..(i + 2).min(args.len()));
        let Some(key) = std::fs::read_to_string(&file).ok().and_then(|text| Key::new(&text)) else {
            eprintln!("no key in {file}");
            return ExitCode::FAILURE;
        };
        let started = Instant::now();
        let gemini = Gemini::new(key, None).patient(true);
        let gemini = match std::env::var("LOUDPAPER_GEMINI") {
            Ok(address) => gemini.at(address),
            Err(_) => gemini,
        };
        let done = run(&args, &mut Notes::new(gemini));
        eprintln!("\n{:.1} s", started.elapsed().as_secs_f64());
        return tell(done);
    }
    let started = Instant::now();
    let options = voice_notes::server::Options { seed, ..Default::default() };
    let mut notes = match voice_notes::Server::start(&model, options).map(Notes::new) {
        Ok(notes) => notes,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("model loaded in {:.1} s", started.elapsed().as_secs_f64());
    let started = Instant::now();
    let done = run(&args, &mut notes);
    let t = notes.engine.timings;
    eprintln!(
        "\n{:.1} s, {} model calls, read {} tokens, wrote {} at {:.1} tokens/s",
        started.elapsed().as_secs_f64(),
        t.calls,
        t.read_tokens,
        t.written_tokens,
        t.written_tokens as f64 / (t.written_ms / 1000.0).max(1e-9)
    );
    tell(done)
}

/// What came of it; None if it wasn't asked right.
fn tell(done: Option<Result<String, Error>>) -> ExitCode {
    match done {
        Some(Ok(text)) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        Some(Err(error)) => eprintln!("{error}"),
        None => eprintln!("{USAGE}"),
    }
    ExitCode::FAILURE
}

fn run<E: Engine>(args: &[String], notes: &mut Notes<E>) -> Option<Result<String, Error>> {
    Some(match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["summarize", path] => notes.summarize(Path::new(path), None),
        ["summarize", path, "--last", last] => notes.summarize(Path::new(path), Some(Path::new(last))),
        ["ask", question, flag, path] => {
            let scope = match flag {
                "--meeting" => Scope::Meeting(path.into()),
                "--folder" => Scope::Folder(path.into()),
                "--all" => Scope::All(path.into()),
                _ => return None,
            };
            notes.ask(question, scope).map(|answer| {
                let sources: Vec<String> =
                    answer.sources.iter().enumerate().map(|(i, s)| format!("[{}] {}", i + 1, s.display())).collect();
                format!("{}\n\n{}", answer.text, sources.join("\n"))
            })
        }
        _ => return None,
    })
}
