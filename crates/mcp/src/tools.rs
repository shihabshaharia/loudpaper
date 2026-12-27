//! What an AI app can ask of the meetings: list them, search them, read one, and list the folders they're in. Only
//! reading: the meetings are the files the Meetings window shows, and none is changed.

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use voice_notes::{
    Meeting,
    day::Day,
    library::retrieve::words_of,
    meeting::{Said, id_from, id_of, meetings_in},
};

pub const NAMES: [&str; 4] = ["list_meetings", "search_meetings", "get_meeting", "list_folders"];
/// The most of a meeting given at once, in characters: about 15,000 tokens. More is had by asking again from there.
const PAGE: usize = 60_000;
/// How many meetings are listed when none is said, and the most.
const LISTED: usize = 30;
const MOST_LISTED: usize = 200;
const FOUND: usize = 10;
/// Lines shown of each meeting found, and how long each may be.
const SNIPPETS: usize = 3;
const SNIPPET_CHARS: usize = 220;

/// The tools, as `tools/list` gives them.
pub fn list() -> Vec<Value> {
    let read_only = json!({"readOnlyHint": true, "destructiveHint": false, "openWorldHint": false});
    let id = json!({"type": "string", "description": "The meeting's id, from list_meetings or search_meetings, or a loudpaper://meeting/ link the person pasted"});
    vec![
        json!({
            "name": "list_meetings",
            "title": "List meetings",
            "description": "The person's meetings, newest first: id, title, date, time, folder, and whether it has a \
                summary. Narrow by folder and dates.",
            "inputSchema": {"type": "object", "properties": {
                "folder": {"type": "string", "description": "Only meetings in this folder, from list_folders"},
                "from": {"type": "string", "description": "Only meetings on or after this day, YYYY-MM-DD"},
                "to": {"type": "string", "description": "Only meetings on or before this day, YYYY-MM-DD"},
                "limit": {"type": "integer", "minimum": 1, "maximum": MOST_LISTED, "default": LISTED},
            }},
            "annotations": read_only,
        }),
        json!({
            "name": "search_meetings",
            "title": "Search meetings",
            "description": "Meetings whose title, summary, typed notes or transcript have these words, best match \
                first, with the lines that matched. Words, not a question: \"pricing Bangladesh\".",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string", "description": "Words to look for"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": FOUND},
            }, "required": ["query"]},
            "annotations": read_only,
        }),
        json!({
            "name": "get_meeting",
            "title": "Read a meeting",
            "description": "One meeting: its summary, the notes the person typed, and the transcript, who said what \
                and when. A long one comes in parts: ask again with the offset it gives.",
            "inputSchema": {"type": "object", "properties": {
                "id": id,
                "include_transcript": {"type": "boolean", "default": true,
                    "description": "False for only the summary and typed notes"},
                "offset": {"type": "integer", "minimum": 0, "default": 0,
                    "description": "Where to go on from, as the last part said"},
            }, "required": ["id"]},
            "annotations": read_only,
        }),
        json!({
            "name": "list_folders",
            "title": "List folders",
            "description": "The folders the person keeps meetings in, with how many are in each.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": read_only,
        }),
    ]
}

/// Runs a tool on the meetings in `root`: its answer, or what went wrong, in words for the AI.
pub fn run(name: &str, arguments: &Value, root: &Path) -> Result<String, String> {
    // one name for each place, so ids are the same however the folder was reached
    let root = &root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let all = || -> Result<Vec<Meeting>, String> {
        match root.is_dir() {
            true => meetings_in(root).map_err(|error| format!("Couldn’t read the meetings: {error}")),
            false => Ok(Vec::new()),
        }
    };
    let number = |key: &str, default: usize, most: usize| {
        arguments[key].as_u64().map_or(default, |n| usize::try_from(n).unwrap_or(most).clamp(1, most))
    };
    match name {
        "list_meetings" => {
            let folder = arguments["folder"].as_str();
            let from = day_argument(arguments, "from")?;
            let to = day_argument(arguments, "to")?;
            let wanted: Vec<_> = all()?
                .into_iter()
                .filter(|m| folder.is_none_or(|folder| folder_of(root, &m.path).eq_ignore_ascii_case(folder)))
                .filter(|m| from.is_none_or(|from| m.day.is_some_and(|day| day >= from)))
                .filter(|m| to.is_none_or(|to| m.day.is_some_and(|day| day <= to)))
                .collect();
            let limit = number("limit", LISTED, MOST_LISTED);
            let listed: Vec<_> = wanted.iter().take(limit).map(|m| about(root, m)).collect();
            Ok(pretty(&json!({"meetings": listed, "more": wanted.len() > limit})))
        }
        "search_meetings" => {
            let query = arguments["query"].as_str().unwrap_or_default();
            let words = words(query);
            if words.is_empty() {
                return Err("Give some words to look for.".into());
            }
            let mut found: Vec<(usize, Meeting, Vec<String>)> = all()?
                .into_iter()
                .filter_map(|m| {
                    let summary = summary_of(&m.path).unwrap_or_default();
                    let (score, lines) = matches(&m, &summary, &words);
                    (score > 0).then_some((score, m, lines))
                })
                .collect();
            // best first; of two as good, the newer, as they were listed
            found.sort_by_key(|found| std::cmp::Reverse(found.0));
            let limit = number("limit", FOUND, 50);
            let listed: Vec<_> = found
                .iter()
                .take(limit)
                .map(|(_, m, lines)| {
                    let mut about = about(root, m);
                    about["matched"] = json!(lines);
                    about
                })
                .collect();
            Ok(pretty(&json!({"meetings": listed, "more": found.len() > limit})))
        }
        "get_meeting" => {
            let id = id_from(arguments["id"].as_str().unwrap_or_default());
            // A meeting moved to another folder since its link was copied is found by its file's name.
            let path = file_of(root, &id).or_else(|missing| {
                let name = id.rsplit('/').next().unwrap_or_default();
                let moved =
                    all()?.into_iter().find(|meeting| id_of(root, &meeting.path).rsplit('/').next() == Some(name));
                moved.map(|meeting| meeting.path).ok_or(missing)
            })?;
            let meeting = Meeting::read(&path).map_err(|error| format!("Couldn’t read it: {error}"))?;
            let transcript = arguments["include_transcript"].as_bool().unwrap_or(true);
            let offset = arguments["offset"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
            Ok(page(&whole(root, &meeting, transcript), offset))
        }
        "list_folders" => {
            let meetings = all()?;
            let mut folders: Vec<(String, usize)> = Vec::new();
            for meeting in &meetings {
                let folder = folder_of(root, &meeting.path);
                match folders.iter_mut().find(|(name, _)| *name == folder) {
                    Some((_, count)) => *count += 1,
                    None => folders.push((folder, 1)),
                }
            }
            // empty ones too: there's a place for meetings there
            for entry in fs::read_dir(root).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if entry.path().is_dir() && !name.starts_with('.') && !folders.iter().any(|(n, _)| *n == name) {
                    folders.push((name, 0));
                }
            }
            folders.sort();
            let listed: Vec<_> = folders
                .iter()
                .map(|(name, count)| match name.is_empty() {
                    true => json!({"folder": "", "about": "in no folder", "meetings": count}),
                    false => json!({"folder": name, "meetings": count}),
                })
                .collect();
            Ok(pretty(&json!({"folders": listed})))
        }
        _ => Err(format!("No tool {name}")),
    }
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

/// A day given as YYYY-MM-DD, if it was given.
fn day_argument(arguments: &Value, key: &str) -> Result<Option<Day>, String> {
    let Some(text) = arguments[key].as_str() else { return Ok(None) };
    let mut parts = text.trim().split('-').map(|part| part.parse::<i64>().ok());
    let day = match (parts.next().flatten(), parts.next().flatten(), parts.next().flatten(), parts.next()) {
        (Some(y), Some(m), Some(d), None) => {
            Day::from_civil(y, u32::try_from(m).unwrap_or(0), u32::try_from(d).unwrap_or(0))
        }
        _ => None,
    };
    day.map(Some).ok_or_else(|| format!("“{text}” isn’t a day: write it YYYY-MM-DD"))
}

/// What a meeting is, without what was said in it.
fn about(root: &Path, meeting: &Meeting) -> Value {
    let mut about = json!({"id": id_of(root, &meeting.path), "title": meeting.title});
    if let Some(day) = meeting.day {
        let (y, m, d) = day.to_civil();
        about["date"] = json!(format!("{y}-{m:02}-{d:02}"));
        about["day"] = json!(day.to_string());
    }
    if let Some(minute) = meeting.minute {
        about["time"] = json!(format!("{:02}:{:02}", minute / 60, minute % 60));
    }
    let folder = folder_of(root, &meeting.path);
    if !folder.is_empty() {
        about["folder"] = json!(folder);
    }
    about["has_summary"] = json!(summary_file(&meeting.path).is_file());
    about
}

/// The folder it's in under `root`, "" if none.
fn folder_of(root: &Path, path: &Path) -> String {
    let id = id_of(root, path);
    id.rsplit_once('/').map(|(folder, _)| folder.to_string()).unwrap_or_default()
}

/// The notes file of a meeting by its id: only one inside `root`, however the id is written.
fn file_of(root: &Path, id: &str) -> Result<PathBuf, String> {
    let missing = || format!("No meeting “{id}”: take its id from list_meetings or search_meetings.");
    if id.trim().is_empty() || id.split(['/', '\\']).any(|part| part == "..") {
        return Err(missing());
    }
    let path = root.join(format!("{}.md", id.trim_end_matches(".md")));
    let (root, path) = (root.canonicalize().map_err(|_| missing())?, path.canonicalize().map_err(|_| missing())?);
    let summary = path.to_string_lossy().ends_with(".summary.md");
    if !path.starts_with(&root) || !path.is_file() || summary {
        return Err(missing());
    }
    Ok(path)
}

fn summary_file(notes: &Path) -> PathBuf {
    notes.with_extension("summary.md")
}

fn summary_of(notes: &Path) -> Option<String> {
    fs::read_to_string(summary_file(notes)).ok().filter(|text| !text.trim().is_empty())
}

/// All of a meeting, as text for the AI to read.
fn whole(root: &Path, meeting: &Meeting, transcript: bool) -> String {
    let about = about(root, meeting);
    let mut text = format!("# {}\n", meeting.title);
    let when = [&about["day"], &about["time"]].iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
    let mut facts = vec![format!("id: {}", about["id"].as_str().unwrap_or_default())];
    facts.extend((!when.is_empty()).then_some(when));
    facts.extend(about["folder"].as_str().map(|folder| format!("folder: {folder}")));
    text += &format!("{}\n\n## Summary\n\n", facts.join(" · "));
    text += summary_of(&meeting.path).as_deref().map_or("No summary yet.", str::trim);
    text += "\n\n## Notes they typed\n\n";
    match meeting.typed.is_empty() {
        true => text += "None.",
        false => text += &meeting.typed.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n"),
    }
    if transcript {
        text += "\n\n## Transcript\n\n";
        match meeting.lines.is_empty() {
            true => text += "Nothing was heard.",
            false => text += &meeting.lines.iter().map(said).collect::<Vec<_>>().join("\n"),
        }
    }
    text + "\n"
}

/// "[12:04] Elif: Morning." "You" is the person whose meetings these are.
fn said(said: &Said) -> String {
    let seconds = said.at_ms / 1_000;
    let clock = match seconds / 3_600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    };
    format!("[{clock}] {}: {}", said.who, said.text)
}

/// Part of `text` from `offset` characters on, and where the next part starts if there's more.
fn page(text: &str, offset: usize) -> String {
    let count = text.chars().count();
    if offset >= count && offset > 0 {
        return format!("Nothing from {offset} on: the meeting is {count} characters long.");
    }
    let part: String = text.chars().skip(offset).take(PAGE).collect();
    let next = offset + PAGE;
    match next < count {
        true => format!("{part}\n\n[{} more characters: call get_meeting again with offset {next}.]", count - next),
        false => part,
    }
}

/// The words looked for, as they're matched: English ones without their endings and without "the" and the like, the
/// others as they are.
fn words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in query.to_lowercase().split(|c: char| c.is_whitespace() || c.is_ascii_punctuation()) {
        let matched = match word.is_ascii() {
            true => words_of(word),
            false => vec![word.to_string()].into_iter().filter(|w| w.chars().count() > 1).collect(),
        };
        for word in matched {
            if !words.contains(&word) {
                words.push(word);
            }
        }
    }
    words
}

/// How well a meeting matches the words, and lines of it that do.
fn matches(meeting: &Meeting, summary: &str, words: &[String]) -> (usize, Vec<String>) {
    let hits = |text: &str| {
        let text = text.to_lowercase();
        words.iter().filter(|word| text.contains(word.as_str())).count()
    };
    let mut score = hits(&meeting.title) * 3;
    let mut lines = Vec::new();
    let mut look = |line: String, weight: usize| {
        let found = hits(&line);
        score += found * weight;
        if found > 0 && lines.len() < SNIPPETS {
            lines.push(cut(&line));
        }
    };
    for line in summary.lines().filter(|line| !line.trim().is_empty()) {
        look(format!("Summary: {}", line.trim().trim_start_matches('#').trim().trim_start_matches("- ")), 2);
    }
    for line in &meeting.typed {
        look(format!("Typed: {line}"), 2);
    }
    for line in &meeting.lines {
        look(said(line), 1);
    }
    (score, lines)
}

fn cut(line: &str) -> String {
    match line.chars().count() > SNIPPET_CHARS {
        true => line.chars().take(SNIPPET_CHARS).collect::<String>() + "…",
        false => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up meetings, written as the app writes them.
    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("loudpaper-mcp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Clients")).unwrap();
        fs::create_dir_all(root.join("Hiring")).unwrap();
        fs::write(
            root.join("Meeting 2026-12-16 09.30.md"),
            "# Morning stand-up\n\n**You** · 0:00\nGood morning.\n\n**Elif** · 0:10\nThe booking page is slow again.\n",
        )
        .unwrap();
        fs::write(root.join("Meeting 2026-12-16 09.30.summary.md"), "## Today\n- Elif looks at the booking page\n")
            .unwrap();
        fs::write(
            root.join("Clients/Meeting 2026-11-21 14.00.md"),
            "# Lakeside Rooms\n\n**Ravi** · 1:02:03\nPrices for guests in Bangladesh go up in January.\n",
        )
        .unwrap();
        root
    }

    fn run_json(name: &str, arguments: Value, root: &Path) -> Value {
        serde_json::from_str(&run(name, &arguments, root).unwrap()).unwrap()
    }

    #[test]
    fn meetings_are_listed_newest_first_and_by_folder_and_day() {
        let root = folder("list");
        let all = run_json("list_meetings", json!({}), &root);
        let ids: Vec<_> = all["meetings"].as_array().unwrap().iter().map(|m| m["id"].clone()).collect();
        assert_eq!(ids, [json!("Meeting 2026-12-16 09.30"), json!("Clients/Meeting 2026-11-21 14.00")]);
        assert_eq!(all["meetings"][0]["date"], "2026-12-16");
        assert_eq!(all["meetings"][0]["time"], "09:30");
        assert_eq!(all["meetings"][0]["has_summary"], true);
        assert_eq!(all["meetings"][1]["folder"], "Clients");

        let clients = run_json("list_meetings", json!({"folder": "clients"}), &root);
        assert_eq!(clients["meetings"].as_array().unwrap().len(), 1);
        let december = run_json("list_meetings", json!({"from": "2026-12-01", "to": "2026-12-31"}), &root);
        assert_eq!(december["meetings"][0]["title"], "Morning stand-up");
        assert_eq!(december["meetings"].as_array().unwrap().len(), 1);
        assert!(run("list_meetings", &json!({"from": "last week"}), &root).is_err());

        let folders = run_json("list_folders", json!({}), &root);
        assert_eq!(
            folders["folders"],
            json!([
                {"folder": "", "about": "in no folder", "meetings": 1},
                {"folder": "Clients", "meetings": 1},
                {"folder": "Hiring", "meetings": 0},
            ])
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_search_finds_words_anywhere_in_a_meeting_and_shows_where() {
        let root = folder("search");
        let found = run_json("search_meetings", json!({"query": "the booking pages"}), &root);
        assert_eq!(found["meetings"][0]["title"], "Morning stand-up");
        assert_eq!(found["meetings"][0]["matched"][0], "Summary: Elif looks at the booking page");
        assert_eq!(found["meetings"][0]["matched"][1], "[0:10] Elif: The booking page is slow again.");
        let prices = run_json("search_meetings", json!({"query": "Bangladesh"}), &root);
        assert_eq!(
            prices["meetings"][0]["matched"][0],
            "[1:02:03] Ravi: Prices for guests in Bangladesh go up in January."
        );
        assert!(
            run_json("search_meetings", json!({"query": "holidays"}), &root)["meetings"].as_array().unwrap().is_empty()
        );
        assert!(run("search_meetings", &json!({"query": "the"}), &root).is_err());
        assert_eq!(words("দাম বাড়বে prices"), ["দাম", "বাড়বে", "pric"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_meeting_is_read_whole_or_in_parts_and_only_from_the_meetings_folder() {
        let root = folder("read");
        let text = run("get_meeting", &json!({"id": "Meeting 2026-12-16 09.30"}), &root).unwrap();
        assert!(
            text.starts_with("# Morning stand-up\nid: Meeting 2026-12-16 09.30 · Wednesday, December 16, 2026, 09:30")
        );
        assert!(
            text.contains("## Summary\n\n## Today\n- Elif looks at the booking page\n\n## Notes they typed\n\nNone.")
        );
        assert!(
            text.contains("## Transcript\n\n[0:00] You: Good morning.\n[0:10] Elif: The booking page is slow again.")
        );
        let short = run("get_meeting", &json!({"id": "Meeting 2026-12-16 09.30", "include_transcript": false}), &root);
        assert!(!short.unwrap().contains("## Transcript"));
        assert!(run("get_meeting", &json!({"id": "Clients/Meeting 2026-11-21 14.00.md"}), &root).is_ok());
        let pasted = voice_notes::meeting::link(&root, &root.join("Clients/Meeting 2026-11-21 14.00.md"));
        assert!(run("get_meeting", &json!({"id": format!(" {pasted}\n")}), &root).unwrap().starts_with("# "));
        let moved = pasted.replace("/Clients/", "/Product/");
        assert!(run("get_meeting", &json!({"id": moved}), &root).is_ok(), "found by its name after a move");

        for outside in ["../../etc/passwd", "Meeting 2026-12-16 09.30.summary", "", "Nope"] {
            assert!(run("get_meeting", &json!({"id": outside}), &root).is_err(), "{outside}");
        }

        let long = "x".repeat(PAGE + 10);
        assert!(page(&long, 0).ends_with("[10 more characters: call get_meeting again with offset 60000.]"));
        assert_eq!(page(&long, PAGE), "x".repeat(10));
        assert!(page(&long, PAGE * 2).starts_with("Nothing from"));
        fs::remove_dir_all(&root).unwrap();
    }
}
