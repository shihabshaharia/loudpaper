// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which of its models their own AI answers with. Claude Code knows the newest of each kind by one word; Codex keeps a
//! list of those their plan has on this Mac, and only that list is read.

use crate::ai_apps::Home;
use serde_json::Value;
use voice_core::settings::OwnAi;

/// Quick, and lighter on their limits than the largest.
const CLAUDE: &str = "sonnet";
/// The most of Codex's that are shown, its first ones.
const MOST: usize = 5;

/// One to choose: as the program is told, None for whichever it takes itself, and as it's shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: Option<String>,
    pub name: String,
}

impl Model {
    fn new(id: Option<&str>, name: &str) -> Self {
        Self { id: id.map(Into::into), name: name.into() }
    }
}

/// Those there are to choose, the one it takes unless told otherwise first.
pub fn all(ai: OwnAi) -> Vec<Model> {
    match ai {
        OwnAi::Claude => [(None, "Sonnet"), (Some("haiku"), "Haiku"), (Some("opus"), "Opus"), (Some("fable"), "Fable")]
            .into_iter()
            .map(|(id, name)| Model::new(id, name))
            .collect(),
        OwnAi::Codex => {
            let kept = Home::find().and_then(|home| std::fs::read_to_string(home.codex_models()).ok());
            of_codex(&kept.unwrap_or_default())
        }
    }
}

/// From the list Codex keeps; without one there's only its own choice.
fn of_codex(kept: &str) -> Vec<Model> {
    let kept: Value = serde_json::from_str(kept).unwrap_or_default();
    let mut there: Vec<(i64, Model)> = kept["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["visibility"] == "list")
        .filter_map(|model| {
            let id = model["slug"].as_str().filter(|id| is_one(id))?;
            let name = model["display_name"].as_str().unwrap_or(id);
            Some((model["priority"].as_i64().unwrap_or(i64::MAX), Model::new(Some(id), name)))
        })
        .collect();
    there.sort_by_key(|(priority, _)| *priority);
    [Model::new(None, "Codex’s choice")].into_iter().chain(there.into_iter().map(|(_, one)| one).take(MOST)).collect()
}

/// Whether it can only be a model's name: it's put among what the program is started with.
fn is_one(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.len() <= 80
        && id.chars().all(|c| c.is_ascii_alphanumeric() || "-._:/[]".contains(c))
}

/// What the program is started with for it.
pub(super) fn args(ai: OwnAi, chosen: Option<&str>) -> Vec<String> {
    let model = chosen.filter(|id| is_one(id)).or((ai == OwnAi::Claude).then_some(CLAUDE));
    model.map(|model| vec!["--model".into(), model.into()]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_shows_those_it_lists_in_its_order() {
        let kept = r#"{"models": [
            {"slug": "gpt-b", "display_name": "GPT-B", "visibility": "list", "priority": 4},
            {"slug": "gpt-hidden", "display_name": "Hidden", "visibility": "hide", "priority": 2},
            {"slug": "--sandbox", "display_name": "Not one", "visibility": "list", "priority": 0},
            {"slug": "gpt-a", "display_name": "GPT-A", "visibility": "list", "priority": 1}]}"#;
        let names: Vec<_> = of_codex(kept).into_iter().map(|model| model.name).collect();
        assert_eq!(names, ["Codex’s choice", "GPT-A", "GPT-B"]);
        assert_eq!(of_codex("").len(), 1, "no list: its own choice");
    }

    #[test]
    fn nothing_but_a_models_name_gets_in() {
        assert_eq!(args(OwnAi::Claude, None), ["--model", "sonnet"]);
        assert_eq!(args(OwnAi::Claude, Some("opus")), ["--model", "opus"]);
        assert_eq!(args(OwnAi::Claude, Some("--dangerously-skip-permissions")), ["--model", "sonnet"]);
        assert!(args(OwnAi::Codex, None).is_empty());
        assert!(args(OwnAi::Codex, Some("a b")).is_empty());
    }
}
