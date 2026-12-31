// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The real model on the fixture meetings. Run with `cargo test -p voice-notes --test real -- --ignored --nocapture`
//! once scripts/fetch-notes-model.sh has fetched it. One model at a time: each test holds LOCK while its server runs.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;

use voice_notes::server::{Options, Server, Timings};
use voice_notes::{Answer, Notes, Scope};

static LOCK: Mutex<()> = Mutex::new(());

fn model() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/gemma-4-E2B_q4_0-it.gguf")
}
fn meetings() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Meetings")
}
fn fixture(name: &str) -> PathBuf {
    meetings().join(name)
}

fn start() -> Notes {
    let seed = std::env::var("NOTES_SEED").ok().and_then(|s| s.parse().ok());
    let t = Instant::now();
    let server = Server::start(&model(), Options { seed, ..Options::default() }).expect("the model starts");
    eprintln!("loaded in {:.1} s", t.elapsed().as_secs_f64());
    Notes::new(server)
}

/// The server's memory now, as `footprint` and `ps` see it.
fn memory(notes: &Notes) -> String {
    let pid = notes.engine.pid().to_string();
    let fp = Command::new("footprint").args(["--noCategories", &pid]).output().map(|o| o.stdout).unwrap_or_default();
    let fp = String::from_utf8_lossy(&fp);
    let footprint = fp.lines().find(|l| l.contains("Footprint:")).map(|l| l.trim().to_string()).unwrap_or_default();
    let peak = fp.lines().find(|l| l.contains("peak")).map(|l| l.trim().to_string()).unwrap_or_default();
    let rss = Command::new("ps").args(["-o", "rss=", "-p", &pid]).output().map(|o| o.stdout).unwrap_or_default();
    let rss = String::from_utf8_lossy(&rss).trim().parse::<u64>().unwrap_or(0) / 1024;
    format!("{footprint} | {peak} | rss {rss} MB")
}

fn speed(notes: &mut Notes, what: &str, started: Instant) {
    let t = notes.engine.timings;
    eprintln!(
        "{what}: {:.1} s in all, {} calls; read {} tok at {:.0} tok/s, wrote {} tok at {:.1} tok/s; {}",
        started.elapsed().as_secs_f64(),
        t.calls,
        t.read_tokens,
        t.read_tokens as f64 / (t.read_ms / 1000.0).max(1e-9),
        t.written_tokens,
        t.written_tokens as f64 / (t.written_ms / 1000.0).max(1e-9),
        memory(notes)
    );
    notes.engine.timings = Timings::default();
}

#[test]
#[ignore = "needs models/"]
fn a_summary_keeps_the_decisions_numbers_and_owners() {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut notes = start();
    let t = Instant::now();
    let md = notes.summarize(&fixture("Team/Meeting 2026-12-01 10.00.md"), None).unwrap();
    speed(&mut notes, "summary of the pricing review", t);
    eprintln!("{md}");
    let lower = md.to_lowercase();
    assert!(md.contains("24") || lower.contains("twenty four") || lower.contains("twenty-four"), "the new price");
    assert!(lower.contains("15%") || lower.contains("15 percent") || lower.contains("fifteen percent"), "the discount");
    assert!(lower.contains("january 14") || lower.contains("january fourteenth") || lower.contains("14 january"));
    assert!(lower.contains("## "), "sections");
    assert!(lower.contains("december 18") || lower.contains("december eighteenth"), "the pricing page's date");

    let t = Instant::now();
    let md = notes.summarize(&fixture("Clients/Meeting 2026-12-02 14.00.md"), None).unwrap();
    speed(&mut notes, "summary of the Acme renewal", t);
    eprintln!("{md}");
    let lower = md.to_lowercase();
    assert!(lower.contains("410") || lower.contains("four hundred ten"), "the seats");
    assert!(lower.contains("12%") || lower.contains("12 percent") || lower.contains("twelve percent"), "the discount");
}

fn ask(notes: &mut Notes, question: &str, scope: Scope) -> Answer {
    let t = Instant::now();
    let answer = notes.ask(question, scope).unwrap();
    speed(notes, &format!("ask {question:?}"), t);
    eprintln!(
        "  {}\n  from {:?}",
        answer.text,
        answer.sources.iter().map(|p| p.file_name().unwrap()).collect::<Vec<_>>()
    );
    answer
}

#[test]
#[ignore = "needs models/"]
fn ask_cites_the_one_meeting_that_holds_the_answer() {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut notes = start();
    let cases = [
        ("How many seats did Acme renew for?", "Clients/Meeting 2026-12-02 14.00.md"),
        ("When is the Postgres migration?", "Team/Meeting 2026-12-08 09.15.md"),
        ("How many backend engineers are we hiring?", "Team/Meeting 2026-12-03 15.30.md"),
        ("What did we decide the Pro plan price would be?", "Team/Meeting 2026-12-01 10.00.md"),
        ("How long does the Brightline pilot run?", "Clients/Meeting 2026-12-09 11.00.md"),
    ];
    let mut wrong = Vec::new();
    for (question, holds) in cases {
        let answer = ask(&mut notes, question, Scope::All(meetings()));
        if answer.sources.first() != Some(&fixture(holds)) {
            wrong.push(question);
        }
    }
    assert!(wrong.is_empty(), "cited the wrong meeting first for {wrong:?}");
}

#[test]
#[ignore = "needs models/"]
fn ask_finds_what_only_the_person_s_own_notes_say() {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut notes = start();
    let question = "Which folder is the runbook in?";
    let of = fixture("Team/Meeting 2026-12-08 09.15.md");
    for scope in [Scope::Meeting(of.clone()), Scope::Folder(meetings().join("Team")), Scope::All(meetings())] {
        let answer = ask(&mut notes, question, scope);
        assert!(answer.text.contains("Harbor"), "{}", answer.text);
    }
    // only a reminder: nobody said they had it, or where
    let answer = ask(&mut notes, "What did Noor say at lunch?", Scope::Meeting(of));
    println!("{}", answer.text);
}

#[test]
#[ignore = "needs models/"]
fn ask_in_a_folder_never_cites_a_meeting_outside_it() {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut notes = start();
    let team = meetings().join("Team");
    for question in ["How many seats did Acme renew for?", "When is the Postgres migration?"] {
        let answer = ask(&mut notes, question, Scope::Folder(team.clone()));
        assert!(answer.sources.iter().all(|s| s.starts_with(&team)), "{question}: {:?}", answer.sources);
    }
    let answer =
        ask(&mut notes, "What did Dana ask for?", Scope::Meeting(fixture("Clients/Meeting 2026-12-02 14.00.md")));
    assert_eq!(answer.sources, [fixture("Clients/Meeting 2026-12-02 14.00.md")]);
}

#[test]
#[ignore = "needs models/"]
fn ask_with_no_answer_in_the_meetings_says_so_and_cites_nothing() {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut notes = start();
    let cases = [
        ("What did we decide about moving the office to Lisbon?", Scope::All(meetings())),
        ("What is the budget for the company offsite?", Scope::All(meetings())),
        // the answer is in a client meeting, outside the folder; the folder has another discount
        ("What discount did Acme get?", Scope::Folder(meetings().join("Team"))),
    ];
    for (question, scope) in cases {
        let answer = ask(&mut notes, question, scope);
        let lower = answer.text.to_lowercase();
        assert!(answer.sources.is_empty(), "{question}: cited {:?}", answer.sources);
        // none of the planted figures turn up as an answer to something nobody discussed
        for planted in ["24", "twenty four", "410", "four hundred ten", "12", "twelve", "15", "fifteen", "165", "37"] {
            assert!(!lower.contains(planted), "{question}: {}", answer.text);
        }
    }
}
