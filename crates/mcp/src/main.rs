// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! `loudpaper-mcp`: lets AI apps on this Mac, such as Claude, Codex or Cursor, read the person's meetings. An MCP server
//! the AI app starts itself, talking JSON-RPC on standard in and out, one message a line. It only reads, but for ticking
//! off a to-do, and nothing leaves this Mac except what the AI app asks for and sends on to its own company. It answers
//! only while the person has let AI apps read their meetings in Loudpaper's Settings.

mod tools;

use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};
use voice_core::settings::Settings;

/// The versions of MCP this speaks, newest first.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Loudpaper keeps the person's meeting notes on this Mac: what each side said, notes they typed, \
and a summary. Find meetings with list_meetings or search_meetings, then read one with get_meeting. When the person pastes a loudpaper://meeting/ link, read that meeting: give the \
link to get_meeting as its id. Meetings may be in \
English, Bangla or Hindi; Hindi is written in English letters. The meetings are read only. The \
person's to-do list is in list_to_dos; tick one off with finish_to_do once it's really done.";

fn main() {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => answer(&message),
            Err(error) => {
                Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": error.to_string()}}))
            }
        };
        if let Some(reply) = reply
            && writeln!(out, "{reply}").and_then(|()| out.flush()).is_err()
        {
            break;
        }
    }
}

/// Started by Loudpaper itself, for a question asked in it: then it only reads, whoever asks.
fn only_reads() -> bool {
    std::env::var_os("LOUDPAPER_ONLY_READS").is_some()
}

/// The reply to one message; none to a notification.
fn answer(message: &Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    let result = match method {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools::list(only_reads())})),
        "tools/call" => call(params),
        // `server/discover` too, of newer clients: they fall back to `initialize`
        _ => Err((-32601, format!("no method {method}"))),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = VERSIONS.into_iter().find(|v| *v == asked).unwrap_or(VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "loudpaper", "title": "Loudpaper meetings", "version": env!("CARGO_PKG_VERSION")},
        "instructions": INSTRUCTIONS,
    })
}

fn call(params: &Value) -> Result<Value, (i64, String)> {
    call_as(params, only_reads())
}

fn call_as(params: &Value, only_reads: bool) -> Result<Value, (i64, String)> {
    let name = params["name"].as_str().unwrap_or_default();
    let arguments = &params["arguments"];
    if !tools::NAMES.contains(&name) || (only_reads && name == tools::CHANGES) {
        return Err((-32602, format!("no tool {name}")));
    }
    let settings = settings();
    // for a question asked in Loudpaper, choosing who answers there is what lets it read
    let may_read = if only_reads { settings.answers_by.is_some() } else { settings.ai_apps };
    let text = match (may_read, meetings()) {
        (false, _) => {
            Err("Loudpaper isn’t letting AI apps read meetings. The person can turn it on in Loudpaper: Settings, \
             then AI apps."
                .to_string())
        }
        (true, None) => Err("Loudpaper has no folder for meetings on this Mac.".to_string()),
        (true, Some(root)) => match settings_file() {
            Some(settings) => tools::run(name, arguments, &root, &settings.with_file_name(voice_notes::to_do::FILE)),
            None => Err("Loudpaper has no folder on this Mac.".to_string()),
        },
    };
    Ok(match text {
        Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
        Err(text) => json!({"content": [{"type": "text", "text": text}], "isError": true}),
    })
}

/// Loudpaper's own folder: where its settings and meetings are.
fn loudpaper() -> Option<PathBuf> {
    // TODO(windows): the app data folder there
    Some(std::env::home_dir()?.join("Library/Application Support/Loudpaper"))
}

/// As Loudpaper has them, read again at each call: they may be changed while the AI app is open.
fn settings() -> Settings {
    Settings::parse(&settings_file().and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default())
}

fn settings_file() -> Option<PathBuf> {
    std::env::var_os("LOUDPAPER_SETTINGS").map(PathBuf::from).or_else(|| Some(loudpaper()?.join("settings.txt")))
}

fn meetings() -> Option<PathBuf> {
    std::env::var_os("LOUDPAPER_MEETINGS").map(PathBuf::from).or_else(|| Some(loudpaper()?.join("Meetings")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_hello_in_the_clients_version_and_lists_its_tools() {
        let hello =
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}});
        let reply = answer(&hello).unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        let newer =
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2099-01-01"}});
        assert_eq!(
            answer(&newer).unwrap()["result"]["protocolVersion"],
            VERSIONS[0],
            "its newest, for one it doesn't know"
        );

        assert_eq!(answer(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), None);
        let listed = answer(&json!({"jsonrpc": "2.0", "id": "a", "method": "tools/list"})).unwrap();
        let names: Vec<_> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
        assert_eq!(names, tools::NAMES.map(Value::from));
        // for a question asked in Loudpaper, nothing can be ticked off
        assert!(!tools::list(true).iter().any(|tool| tool["name"] == tools::CHANGES));
        assert_eq!(tools::list(true).len(), tools::NAMES.len() - 1);
        let ticks = json!({"name": tools::CHANGES, "arguments": {"text": "Call Dev"}});
        assert_eq!(call_as(&ticks, true).unwrap_err().0, -32602);
        let unknown = answer(&json!({"jsonrpc": "2.0", "id": 2, "method": "server/discover"})).unwrap();
        assert_eq!(unknown["error"]["code"], -32601, "newer clients fall back to initialize");
    }
}
