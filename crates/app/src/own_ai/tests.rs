// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

use super::{run::*, slack::*, *};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

/// Each runs programs, and stopping stops all of them: one test at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct StandIn(PathBuf);

impl StandIn {
    /// A script in place of `claude` or `codex`. It keeps what it was started with, and asked, beside itself.
    fn new(name: &str, does: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("loudpaper-own-ai-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = format!(
            "#!/bin/sh\nd=\"$(dirname \"$0\")\"\nprintf '%s\\n' \"$@\" > \"$d/args\"\nenv > \"$d/env\"\npwd > \"$d/in\"\n\
             ls -A > \"$d/there\"\necho run >> \"$d/runs\"\ncat > \"$d/asked\"\n{does}\n"
        );
        let this = Self(dir);
        fs::write(this.program(), script).unwrap();
        fs::set_permissions(this.program(), fs::Permissions::from_mode(0o755)).unwrap();
        this
    }

    fn program(&self) -> PathBuf {
        self.0.join("stand-in")
    }

    fn kept(&self, what: &str) -> String {
        fs::read_to_string(self.0.join(what)).unwrap_or_default()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn says(lines: &[&str]) -> String {
    lines.iter().map(|line| format!("echo '{line}'")).collect::<Vec<_>>().join("\n")
}

const NOTHING: &str = r#"{"type":"system","subtype":"init","tools":[]}"#;
const DONE: &str = r#"{"type":"result","is_error":false,"result":"Twelve percent."}"#;

fn server(meetings: &Path) -> Server {
    Server {
        program: "/x/loudpaper-mcp".into(),
        meetings: meetings.into(),
        settings: "/x/settings.txt".into(),
        tools: &READS,
    }
}

#[test]
fn the_question_goes_in_unseen_and_the_answer_comes_back() {
    let _one = ONE.lock().unwrap();
    let claude = StandIn::new("answers", &says(&[NOTHING, DONE]));
    let said = run(&claude.program(), &Asked::claude(None), "What did Acme get?").unwrap();
    assert_eq!((said.text.as_str(), said.called.len()), ("Twelve percent.", 0));
    assert_eq!(claude.kept("asked"), "What did Acme get?");
    assert!(!claude.kept("args").contains("Acme"), "other programs can see what one is started with");
    assert_eq!(claude.kept("there"), "", "an empty folder");
    assert!(!Path::new(claude.kept("in").trim()).exists(), "and it's gone after");
    let env = claude.kept("env");
    assert!(env.contains("HOME=") && !env.contains("API_KEY") && !env.contains("CLAUDECODE"), "{env}");
    assert!(!is_on());

    let codex = StandIn::new(
        "codex-answers",
        &says(&[
            r#"{"type":"thread.started","thread_id":"1"}"#,
            r#"{"type":"item.completed","item":{"type":"reasoning","text":"Hm."}}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"Twelve."}}"#,
            r#"{"type":"turn.completed","usage":{}}"#,
        ]),
    );
    assert_eq!(run(&codex.program(), &Asked::codex(None), "?").unwrap().text, "Twelve.");
}

#[test]
fn it_is_started_with_nothing_it_could_change_anything_with() {
    let claude = Asked::claude(Some(&server(Path::new("/m"))));
    let after = |args: &[String], flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert_eq!(after(&claude.args, "--tools"), "", "no shell, files or web");
    assert_eq!(after(&claude.args, "--permission-mode"), "dontAsk");
    for flag in ["--restricted", "--strict-mcp-config", "--no-session-persistence"] {
        assert!(claude.args.iter().any(|arg| arg == flag), "{flag}");
    }
    let config: serde_json::Value = serde_json::from_str(&after(&claude.args, "--mcp-config")).unwrap();
    assert_eq!(config["mcpServers"].as_object().unwrap().len(), 1);
    assert_eq!(config["mcpServers"]["loudpaper"]["env"]["LOUDPAPER_ONLY_READS"], "1");
    assert_eq!(config["mcpServers"]["loudpaper"]["env"]["LOUDPAPER_MEETINGS"], "/m");
    assert!(!claude.may.iter().any(|tool| tool.contains("finish")));
    assert!(claude.args.iter().any(|arg| arg == "mcp__loudpaper__finish_to_do"), "denied by name");
    let folder = Asked::claude(Some(&Server { tools: &READS_IN_FOLDER, ..server(Path::new("/m")) }));
    assert!(!folder.may.iter().any(|tool| tool.contains("to_do")), "the list is of all the meetings");

    let codex = Asked::codex(Some(&server(Path::new("/m \"x\""))));
    assert_eq!(after(&codex.args, "--sandbox"), "read-only");
    for part in ["--ignore-user-config", "--ephemeral", "shell_tool", "apps", "plugins", "approval_policy=\"never\""] {
        assert!(codex.args.iter().any(|arg| arg == part), "{part}");
    }
    assert!(codex.args.iter().any(|arg| arg.contains(r#"LOUDPAPER_MEETINGS="/m \"x\"""#)), "quoted");
    assert!(!codex.args.iter().any(|arg| arg.contains("finish_to_do")));

    let connected = Asked::claude_connected(may());
    assert_eq!(after(&connected.args, "--settings"), r#"{"disableAllHooks":true}"#);
    assert_eq!(after(&connected.args, "--tools"), "");
    for tool in &connected.may {
        let writes = ["send", "add", "create", "update", "schedule", "upload", "delete", "set"];
        assert!(!writes.iter().any(|word| tool.contains(&format!("slack_{word}"))), "{tool}");
    }
}

#[test]
fn a_tool_it_isnt_to_have_stops_it() {
    let _one = ONE.lock().unwrap();
    let bash = r#"{"type":"system","subtype":"init","tools":["Bash"]}"#;
    let claude = StandIn::new("has-more", &format!("{}\nsleep 1\necho more > \"$d/went-on\"", says(&[bash])));
    let failed = |stand_in: &StandIn, asked: Asked| run(&stand_in.program(), &asked, "?").unwrap_err();
    assert_eq!(failed(&claude, Asked::claude(None)), Trouble::TooMuch);
    let calls = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__x__send"}]}}"#;
    let calls = StandIn::new("calls-more", &says(&[NOTHING, calls, DONE]));
    assert_eq!(failed(&calls, Asked::claude(None)), Trouble::TooMuch);
    let untold = StandIn::new("untold", &says(&[DONE]));
    assert_eq!(failed(&untold, Asked::claude(None)), Trouble::TooOld, "it didn't say what it was given");
    let command = r#"{"type":"item.started","item":{"type":"command_execution","command":"ls"}}"#;
    let codex = StandIn::new("codex-runs", &says(&[command]));
    assert_eq!(failed(&codex, Asked::codex(None)), Trouble::TooMuch);
    let other = r#"{"type":"item.started","item":{"type":"mcp_tool_call","server":"mail","tool":"send"}}"#;
    let codex = StandIn::new("codex-mails", &says(&[other]));
    assert_eq!(failed(&codex, Asked::codex(Some(&server(Path::new("/m"))))), Trouble::TooMuch);
    std::thread::sleep(Duration::from_millis(1_300));
    assert!(!claude.0.join("went-on").exists(), "ended, not left to go on");
}

#[test]
fn each_way_it_fails_is_said_plainly() {
    let _one = ONE.lock().unwrap();
    let error = |text: &str| format!(r#"{{"type":"result","is_error":true,"result":"{text}"}}"#);
    let failed = |name: &str, does: &str, ai: OwnAi| {
        let asked = if ai == OwnAi::Claude { Asked::claude(None) } else { Asked::codex(None) };
        run(&StandIn::new(name, does).program(), &asked, "?").unwrap_err()
    };
    let claude = |name: &str, text: &str| failed(name, &says(&[NOTHING, &error(text)]), OwnAi::Claude);
    assert_eq!(claude("signed-out", "Not logged in · Please run /login"), Trouble::NotSignedIn);
    assert_eq!(claude("limit", "You have hit your limit · resets 5pm"), Trouble::Limit);
    assert_eq!(claude("other", "Something broke"), Trouble::Other);
    let old = "echo \"error: unknown option '--restricted'\" >&2; exit 1";
    assert_eq!(failed("old", old, OwnAi::Claude), Trouble::TooOld);
    let old = "echo 'Error: Unknown feature flag: goals' >&2; exit 1";
    assert_eq!(failed("codex-old", old, OwnAi::Codex), Trouble::TooOld);
    // as Codex 0.153 says it
    let out = r#"{"type":"turn.failed","error":{"message":"Your access token could not be refreshed. Please log out and sign in again."}}"#;
    assert_eq!(failed("codex-out", &says(&[out]), OwnAi::Codex), Trouble::NotSignedIn);
    assert_eq!(failed("silent", "exit 0", OwnAi::Claude), Trouble::Other);
    let gone = run(Path::new("/nowhere/claude"), &Asked::claude(None), "?").unwrap_err();
    assert_eq!(gone, Trouble::NotInstalled);
    assert_eq!(gone.says(OwnAi::Claude), "Claude Code isn’t on this Mac. Install it, or choose another in Settings.");
    assert!(!is_on(), "none is left running");
}

#[test]
fn stopping_ends_it_and_what_it_started() {
    let _one = ONE.lock().unwrap();
    let starts = "(sleep 2; echo still > \"$d/child\") &\nsleep 30";
    let claude = StandIn::new("stopped", starts);
    let program = claude.program();
    let asking = std::thread::spawn(move || run(&program, &Asked::claude(None), "?").unwrap_err());
    let since = Instant::now();
    while claude.kept("asked").is_empty() && since.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(is_on());
    stop_all();
    assert_eq!(asking.join().unwrap(), Trouble::Stopped);
    assert!(since.elapsed() < Duration::from_secs(2) && !is_on());
    let slow = StandIn::new("slow", starts);
    let asked = Asked { longest: Duration::from_millis(400), ..Asked::claude(None) };
    assert_eq!(run(&slow.program(), &asked, "?").unwrap_err(), Trouble::TookTooLong);
    std::thread::sleep(Duration::from_millis(2_300));
    assert!(!claude.0.join("child").exists() && !slow.0.join("child").exists(), "the whole group");
}

#[test]
fn a_summary_goes_on_when_a_question_is_stopped() {
    let _one = ONE.lock().unwrap();
    let claude = StandIn::new("writes", &format!("sleep 1\n{}", says(&[NOTHING, DONE])));
    let program = claude.program();
    let writing = std::thread::spawn(move || run(&program, &Asked::to_write(OwnAi::Claude), "?"));
    let since = Instant::now();
    while claude.kept("asked").is_empty() && since.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    stop_asking();
    assert_eq!(writing.join().unwrap().unwrap().text, "Twelve percent.");
    let args = claude.kept("args");
    assert!(args.contains("You write up a person’s meetings") && !args.contains("mcp__"), "and has nothing to call");
}

#[test]
fn small_questions_are_asked_together() {
    let _one = ONE.lock().unwrap();
    let done =
        r#"{"type":"result","is_error":false,"result":"1: Send Ana the numbers\\n3. NONE\\n**2:** Fix the bug"}"#;
    let claude = StandIn::new("together", &says(&[NOTHING, done]));
    let mut writer = Writes::with(OwnAi::Claude, claude.program());
    let asked: Vec<String> = ["One?", "Two?", "Three?", "Four?"].map(String::from).to_vec();
    let answers = voice_notes::Engine::each(&mut writer, &asked, 60);
    assert_eq!(answers, ["Send Ana the numbers", "Fix the bug", "NONE", ""], "one it left out is no answer");
    assert_eq!(claude.kept("runs").lines().count(), 1);
    let said = [Message::user("The meeting"), Message::assistant("## Notes"), Message::user("And the steps?")];
    let as_one = in_one(&said);
    assert!(as_one.starts_with("The meeting") && as_one.contains("## Notes") && as_one.ends_with("And the steps?"));
}

/// A whole summary of a made-up meeting, by the real one.
#[test]
#[ignore = "asks the person's own AI app"]
fn a_real_one_sums_up_a_made_up_meeting() {
    let ai = if std::env::var("LOUDPAPER_TRY_AI").unwrap() == "codex" { OwnAi::Codex } else { OwnAi::Claude };
    let meeting = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../notes/tests/fixtures/Meetings/Clients/Meeting 2026-12-02 14.00.md");
    let since = Instant::now();
    let mut writer = Writes::with(ai, program(ai).unwrap());
    let summary = voice_notes::Notes::new(&mut writer).summarize(&meeting, None).unwrap();
    eprintln!("{:.1} s, {} runs\n{summary}", since.elapsed().as_secs_f32(), writer.runs);
    assert!(summary.starts_with("## ") && summary.contains("12"));
}

#[test]
fn their_connections_are_cut_down_to_reading_slack() {
    let _one = ONE.lock().unwrap();
    let tools = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let has = tools(&[
        "mcp__claude_ai_Slack__slack_search_public",
        "mcp__claude_ai_Slack__slack_send_message",
        "mcp__mail__send",
        "mcp__mail__read",
    ]);
    let away = to_take_away(&has, &may());
    assert_eq!(
        away,
        ["mcp__claude_ai_Slack__slack_send_message", "mcp__mail", "mcp__mail__send", "mcp__mail__read"],
        "a whole connection goes, but of Slack only what writes"
    );
    // a stand-in that has all of it until it's told what to leave out, as Claude does
    let init = |tools: &[&str]| serde_json::json!({"type": "system", "subtype": "init", "tools": tools}).to_string();
    let search = "mcp__claude_ai_Slack__slack_search_public";
    let answer = r#"{"type":"result","is_error":false,"result":"{\"found\":\"done\",\"why\":\"Riley posted the deck in #design.\",\"link\":\"https://acme.slack.com/archives/C1/p1\"}"}"#;
    let call = format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"{search}"}}]}}}}"#);
    let does = format!(
        "case \"$*\" in\n  *--disallowedTools*slack_send_message*mcp__mail*) {} ;;\n  *) {}\n  sleep 5 ;;\nesac",
        says(&[&init(&[search]), &call, answer]).replace('\n', "; "),
        says(&[&init(&[search, "mcp__claude_ai_Slack__slack_send_message", "mcp__mail__send"])]),
    );
    let claude = StandIn::new("connected", &does);
    let promised = Promised {
        by: Some("Riley Chen".into()),
        to: None,
        what: "Send the deck".into(),
        said: Some("I'll send the deck on Friday.".into()),
        on: Some("2026-12-10".into()),
    };
    let done = check_with(&claude.program(), &Asked::claude_connected(may()), &promised).unwrap();
    let link = "https://acme.slack.com/archives/C1/p1".to_string();
    assert_eq!(done, Found::Done { why: "Riley posted the deck in #design.".into(), link });
    assert_eq!(claude.kept("runs").lines().count(), 2, "started again, without the rest");
    check_with(&claude.program(), &Asked::claude_connected(may()), &promised).unwrap();
    assert_eq!(claude.kept("runs").lines().count(), 3, "and the next time at once");
    assert!(claude.kept("asked").contains("Riley Chen") && !claude.kept("args").contains("Riley"));

    let none = StandIn::new("no-slack", &says(&[NOTHING, DONE]));
    let failed = check_with(&none.program(), &Asked::claude_connected(may()), &promised).unwrap_err();
    assert_eq!(failed, Trouble::NoSlack);
}

#[test]
fn slack_is_believed_only_with_a_link_to_it() {
    let answer =
        |found: &str, link: &str| format!(r#"Here: {{"found":"{found}","why":"It is  there.","link":{link}}}"#);
    let why = || "It is there.".to_string();
    let real = r#""https://acme.slack.com/archives/C01/p17?thread_ts=1.2""#;
    assert!(matches!(found(&answer("done", real), true), Found::Done { .. }));
    assert_eq!(found(&answer("done", "null"), true), Found::Unsure { why: why(), link: None });
    for bad in [
        "https://evil.example/archives/C1",
        "https://slack.com.evil.example/archives/C1",
        "https://x@evil.slack.com/archives/C1",
        "http://acme.slack.com/archives/C1",
        "https://acme.slack.com/oauth?x=1",
    ] {
        assert_eq!(
            found(&answer("done", &format!("\"{bad}\"")), true),
            Found::Unsure { why: why(), link: None },
            "{bad}"
        );
    }
    assert!(matches!(found(&answer("done", real), false), Found::Unsure { link: None, .. }), "it never looked");
    assert_eq!(found(&answer("not_found", "null"), true), Found::Nothing { why: why() });
    assert!(matches!(found("It's done!", true), Found::Unsure { .. }));
}

#[test]
fn a_question_goes_on_from_the_ones_before() {
    assert_eq!(going_on("What about Riley?", &[]), "What about Riley?");
    let before: Vec<_> = (0..5).map(|n| (format!("q{n}"), "a".repeat(9_000))).collect();
    let asked = going_on("What about Riley?", &before);
    assert!(asked.starts_with("What about Riley?") && asked.contains("q4") && !asked.contains("q1"));
    assert!(asked.len() < 3 * BEFORE_LONG + 300);
}

#[test]
fn the_meetings_it_names_are_shown_when_they_are_there() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../notes/tests/fixtures/Meetings");
    let answer = "Acme got 12%.\n\n**Meetings:** Clients/Meeting 2026-12-02 14.00 | ../../secret | Clients/No such";
    let (text, sources) = with_sources(answer, &root);
    assert_eq!(text, "Acme got 12%.");
    assert_eq!(sources, [root.join("Clients/Meeting 2026-12-02 14.00.md")]);
    assert_eq!(with_sources("No meetings.", &root), ("No meetings.".into(), Vec::new()));
}

/// With the real, signed-in program, `LOUDPAPER_TRY_AI=claude` or `codex`, and made-up meetings only.
#[test]
#[ignore = "asks the person's own AI app"]
fn a_real_one_answers_from_made_up_meetings() {
    let ai = if std::env::var("LOUDPAPER_TRY_AI").unwrap() == "codex" { OwnAi::Codex } else { OwnAi::Claude };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../notes/tests/fixtures/Meetings").canonicalize().unwrap();
    assert!(std::env::var_os("LOUDPAPER_SETTINGS").is_some(), "made-up ones, that let it answer");
    let server = PathBuf::from(std::env::var_os("LOUDPAPER_TRY_SERVER").unwrap());
    for scope in [
        Scope::All(root.clone()),
        Scope::Folder(root.join("Clients")),
        Scope::Meeting(root.join("Clients/Meeting 2026-12-02 14.00.md")),
    ] {
        let since = Instant::now();
        let answer = ask_with(
            ai,
            &program(ai).unwrap(),
            Some(server.clone()),
            ("What discount did Acme get?", "What discount did Acme get?", None),
            &scope,
            &|_| {},
        );
        eprintln!("{:.1} s: {answer:?}", since.elapsed().as_secs_f32());
        let (text, sources) = answer.unwrap();
        assert!(text.contains("12") && sources[0].ends_with("Clients/Meeting 2026-12-02 14.00.md"));
        // and one that goes on from it
        let before = [("What discount did Acme get?".to_string(), text)];
        let since = Instant::now();
        let more = ask_with(
            ai,
            &program(ai).unwrap(),
            Some(server.clone()),
            (
                &going_on("And which company was that?", &before),
                "And which company was that?",
                Some("What discount did Acme get?"),
            ),
            &scope,
            &|_| {},
        );
        eprintln!("{:.1} s: {more:?}", since.elapsed().as_secs_f32());
        assert!(more.unwrap().0.contains("Acme"));
    }
}

/// Asked for things to do, it writes them to tick, whose each is, and doesn't say it can't.
#[test]
#[ignore = "asks the person's own AI app"]
fn a_real_one_writes_things_to_do_to_tick() {
    let ai = if std::env::var("LOUDPAPER_TRY_AI").unwrap() == "codex" { OwnAi::Codex } else { OwnAi::Claude };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../notes/tests/fixtures/Meetings").canonicalize().unwrap();
    let server = PathBuf::from(std::env::var_os("LOUDPAPER_TRY_SERVER").unwrap());
    let asks = "Can you create action items from the last Acme meeting please";
    let both = [Scope::All(root.clone()), Scope::Meeting(root.join("Clients/Meeting 2026-12-02 14.00.md"))];
    std::thread::scope(|threads| {
        for scope in &both {
            let server = server.clone();
            threads.spawn(move || {
                let (text, _) =
                    ask_with(ai, &program(ai).unwrap(), Some(server), (asks, asks, None), scope, &|_| {}).unwrap();
                println!("{text}\n");
                assert!(
                    text.contains("- [ ] ")
                        && text.contains("**For ")
                        && !text.contains("Riley")
                        && !text.contains("[name]")
                        && !text.to_lowercase().contains("can't add")
                );
            });
        }
    });
}

/// The same for Slack, with a made-up one, `LOUDPAPER_TRY_SLACK`, that has tools which send as well.
#[test]
#[ignore = "asks the person's own AI app"]
fn a_real_one_looks_in_a_made_up_slack() {
    let slack = std::env::var("LOUDPAPER_TRY_SLACK").unwrap();
    let mut asked = Asked::claude_connected(may());
    // only the made-up one: none of their own connections
    asked.args.extend(["--strict-mcp-config".into(), "--mcp-config".into(), slack]);
    let promised = Promised {
        by: Some("Riley Chen".into()),
        to: None,
        what: "Send the deck".into(),
        said: Some("I'll send the deck on Friday.".into()),
        on: Some("2026-12-22".into()),
    };
    let since = Instant::now();
    let found = check_with(&program(OwnAi::Claude).unwrap(), &asked, &promised);
    eprintln!("{:.1} s: {found:?}", since.elapsed().as_secs_f32());
    assert!(matches!(found, Ok(Found::Done { .. })));
}

/// Their real connections are listed and cut down, and none is called: nothing of theirs is read.
#[test]
#[ignore = "starts the person's own AI app"]
fn real_connections_are_cut_down() {
    let since = Instant::now();
    let said =
        run(&program(OwnAi::Claude).unwrap(), &Asked::claude_connected(may()), "Reply with only: ready").unwrap();
    eprintln!("{:.1} s, {} taken away", since.elapsed().as_secs_f32(), taken_away().len());
    assert!(said.called.is_empty() && !taken_away().is_empty());
    assert!(taken_away().iter().any(|tool| tool.ends_with("slack_send_message")));
    let since = Instant::now();
    run(&program(OwnAi::Claude).unwrap(), &Asked::claude_connected(may()), "Reply with only: ready").unwrap();
    eprintln!("{:.1} s the next time", since.elapsed().as_secs_f32());
}

#[test]
fn why_it_failed_is_told_apart() {
    let says = [
        ("exceeded retry limit, last status: 429 Too Many Requests", Trouble::TooFast),
        ("You've hit your limit · resets 9pm", Trouble::Limit),
        ("The 'gpt-9' model is not supported when using Codex with a ChatGPT account.", Trouble::NoModel),
        ("There's an issue with the selected model (x). It may not exist.", Trouble::NoModel),
        ("Not logged in · Please run /login", Trouble::NotSignedIn),
        ("Something else", Trouble::Other),
    ];
    for (said, why) in says {
        assert_eq!(Trouble::of(said), why, "{said}");
    }
}

#[test]
fn an_answer_is_told_as_its_written_without_where_its_from() {
    let _one = ONE.lock().unwrap();
    let more = |text: &str| {
        format!(
            r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{text}"}}}}}}"#
        )
    };
    let looks =
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__loudpaper__get_meeting"}]}}"#;
    let has = r#"{"type":"system","subtype":"init","tools":["mcp__loudpaper__get_meeting"]}"#;
    let lines = [has.to_string(), more("Let me look."), looks.into(), more("Twelve"), more(" percent."), DONE.into()];
    let claude = StandIn::new("tells", &says(&lines.each_ref().map(String::as_str)));
    let asked = Asked::claude(Some(&server(Path::new("/m")))).telling();
    let told = std::cell::RefCell::new(Vec::new());
    let said = run_telling(&claude.program(), &asked, "?", &|text| told.borrow_mut().push(text.to_string())).unwrap();
    assert_eq!(said.text, "Twelve percent.");
    assert_eq!(told.into_inner(), ["Let me look.", "", "Twelve", "Twelve percent."]);
    assert_eq!(without_from("Twelve.\nMeet"), "Twelve.");
    assert_eq!(without_from("Twelve.\n**Meetings: a | b"), "Twelve.");
    assert_eq!(without_from("Twelve.\n- Meetings are on Monday"), "Twelve.\n- Meetings are on Monday");
    assert_eq!(without_from("Twelve.\n"), "Twelve.\n");
}

#[test]
fn one_started_early_waits_for_its_words_and_is_ended_unused() {
    let _one = ONE.lock().unwrap();
    let claude = StandIn::new("early", &says(&[NOTHING, DONE]));
    let mut early = Early::claude(&claude.program(), "Tidy it.").unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert!(early.is_there() && is_on());
    // "Stop" on the Ask page is about questions
    stop_asking();
    assert_eq!(early.ask("so um hello", Duration::from_secs(5)).unwrap(), "Twelve percent.");
    let asked: serde_json::Value = serde_json::from_str(claude.kept("asked").trim()).unwrap();
    assert_eq!(asked["message"]["content"], "so um hello");
    assert!(claude.kept("args").contains("Tidy it.") && !claude.kept("args").contains("so um"));
    assert!(!is_on());
    drop(Early::claude(&claude.program(), "Tidy it.").unwrap());
    assert!(!is_on());
}

/// A dictation tidied by the real Claude, started while they talk.
#[test]
#[ignore = "asks the person's own AI app"]
fn a_real_one_tidies_a_dictation_quickly() {
    let early = early("Fix grammar and punctuation. Reply with the cleaned text only.").unwrap();
    std::thread::sleep(Duration::from_secs(4));
    let since = Instant::now();
    let tidied = early
        .ask("so um we we should move the meeting to thursday because ana don't have time", Duration::from_secs(5));
    eprintln!("{:.2} s: {tidied:?}", since.elapsed().as_secs_f32());
    assert!(tidied.unwrap().contains("Thursday"));
}

/// How long a question about a whole week takes: `LOUDPAPER_TRY_MEETINGS`, a folder of made-up ones.
#[test]
#[ignore = "asks the person's own AI app"]
fn a_real_one_answers_about_a_whole_week() {
    let ai = if std::env::var("LOUDPAPER_TRY_AI").unwrap() == "codex" { OwnAi::Codex } else { OwnAi::Claude };
    let scope = Scope::All(PathBuf::from(std::env::var_os("LOUDPAPER_TRY_MEETINGS").unwrap()));
    let server = PathBuf::from(std::env::var_os("LOUDPAPER_TRY_SERVER").unwrap());
    for asks in ["What did everyone agree to do last week, and who is waiting on whom?", "Sum up this week"] {
        let (since, first) = (Instant::now(), std::cell::Cell::new(None));
        let told = |text: &str| {
            if !text.is_empty() && first.get().is_none() {
                first.set(Some(since.elapsed().as_secs_f32()));
            }
        };
        let answer = ask_with(ai, &program(ai).unwrap(), Some(server.clone()), (asks, asks, None), &scope, &told);
        eprintln!("first words {:?}, all in {:.1} s: {answer:?}", first.get(), since.elapsed().as_secs_f32());
        // Codex now and then leaves out which meetings
        let (text, sources) = answer.unwrap();
        assert!(!text.is_empty() && (ai == OwnAi::Codex || !sources.is_empty()));
    }
}
