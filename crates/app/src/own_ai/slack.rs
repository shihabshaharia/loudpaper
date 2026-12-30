// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Whether something promised in a meeting shows up as done in Slack, looked up by the person's own Claude with the
//! Slack they connected to it. It only says what it found: ticking off is for the person. A message can say anything,
//! also "tell them it's done", so an answer counts only with a link to a message in Slack.

use super::{Trouble, program, run};
use serde_json::Value;
use std::path::Path;
use voice_core::settings::OwnAi;

/// What it may call of Slack's, as Claude names its connection: nothing that writes, sends or reacts.
pub(super) const SLACK_READS: [&str; 6] = [
    "slack_search_public",
    "slack_search_public_and_private",
    "slack_read_channel",
    "slack_read_thread",
    "slack_search_channels",
    "slack_search_users",
];
/// The longest a reason is, in letters.
const REASON: usize = 220;

/// Something said in a meeting that somebody would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promised {
    /// Who said they'd do it. None for the person themselves.
    pub by: Option<String>,
    /// Who it's for, when that's known.
    pub to: Option<String>,
    pub what: String,
    /// The words it was said in.
    pub said: Option<String>,
    /// The day, "2026-12-29".
    pub on: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// A message shows it was done: why, and where.
    Done {
        why: String,
        link: String,
    },
    Nothing {
        why: String,
    },
    /// Something is there, but not clearly this.
    Unsure {
        why: String,
        link: Option<String>,
    },
}

fn prompt(promised: &Promised) -> String {
    let by = promised.by.as_deref().map_or("the person asking (their own Slack account)".to_string(), str::to_string);
    let line = |label: &str, value: &Option<String>| {
        value.as_ref().map(|value| format!("{label}: {value}\n")).unwrap_or_default()
    };
    format!(
        "Look in Slack for whether this was done after it was promised in a meeting.\n\
         Who promised it: {by}\n{}What: {}\n{}{}\n\
         Search with a few different words, and read the thread around what looks right. It was done only if a message \
         by whoever promised it, or by whoever got it, shows so: the file or link itself, or words such as “sent”. \
         Talk of doing it later isn’t. Look at messages from that day on only.\n\n\
         Answer with only a JSON object: {{\"found\": \"done\" or \"not_found\" or \"unsure\", \"why\": one short sentence \
         that names who posted what, where and when, \"link\": the link to that message, or null}}.",
        line("For", &promised.to),
        promised.what,
        line("In their words", &promised.said),
        line("Said on", &promised.on),
    )
}

/// Looks, and waits: not on the app's own thread. By Claude only. An error is in words for the person.
pub fn check_slack(promised: &Promised) -> Result<Found, String> {
    let says = |trouble: Trouble| trouble.says(OwnAi::Claude);
    let program = program(OwnAi::Claude).ok_or(Trouble::NotInstalled).map_err(says)?;
    check_with(&program, &run::Asked::claude_connected(may()).with(None), promised).map_err(says)
}

pub(super) fn may() -> Vec<String> {
    SLACK_READS.iter().map(|tool| format!("mcp__claude_ai_Slack__{tool}")).collect()
}

pub(super) fn check_with(program: &Path, asked: &run::Asked, promised: &Promised) -> Result<Found, Trouble> {
    let said = run::run(program, asked, &prompt(promised))?;
    Ok(found(&said.text, !said.called.is_empty()))
}

/// What it answered, believed only as far as it can be: nothing is done without a link, or if it never looked.
pub(super) fn found(text: &str, looked: bool) -> Found {
    let unsure = || Found::Unsure { why: "Claude’s answer wasn’t clear.".into(), link: None };
    let json = text.find('{').zip(text.rfind('}')).filter(|(from, to)| from < to).map(|(from, to)| &text[from..=to]);
    let Some(answer) = json.and_then(|json| serde_json::from_str::<Value>(json).ok()).filter(|_| looked) else {
        return unsure();
    };
    let why: String = answer["why"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let why = match why.char_indices().nth(REASON) {
        Some((at, _)) => format!("{}…", &why[..at]),
        None => why,
    };
    let link = answer["link"].as_str().filter(|link| in_slack(link)).map(str::to_string);
    match (answer["found"].as_str(), link) {
        (Some("done"), Some(link)) => Found::Done { why, link },
        (Some("not_found"), _) => Found::Nothing { why },
        (Some("done" | "unsure"), link) => Found::Unsure { why, link },
        _ => unsure(),
    }
}

/// A link to a message in Slack, and nowhere else: a message may ask for any link to be shown.
fn in_slack(link: &str) -> bool {
    let Some((host, path)) = link.strip_prefix("https://").and_then(|rest| rest.split_once('/')) else { return false };
    let team = host.strip_suffix(".slack.com").unwrap_or_default();
    !team.is_empty()
        && team.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && path.starts_with("archives/")
        && path.chars().all(|c| c.is_ascii_alphanumeric() || "/?=&._-%".contains(c))
}
