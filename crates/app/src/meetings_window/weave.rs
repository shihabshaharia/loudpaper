// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A meeting's summary with what the person wrote themselves put where it belongs: after the line it's most about, or
//! on top when it's about none of them. Their words are never changed.

use super::notes::fold;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Heading,
    /// A list item, and how far in it is.
    Item(usize),
    Text,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    /// As shown: without Markdown's signs.
    pub text: String,
    /// The bold parts of it.
    pub bold: Vec<Range<usize>>,
    /// The person wrote it.
    pub mine: bool,
}

/// Words that say nothing about what a line is about.
const PLAIN: [&str; 24] = [
    "about", "after", "also", "been", "before", "from", "have", "into", "just", "need", "next", "only", "said", "says",
    "that", "their", "them", "then", "they", "this", "what", "when", "will", "with",
];

/// What a line of Markdown shows, or None for an empty one.
pub fn line(text: &str) -> Option<Line> {
    let inner = text.trim();
    if inner.is_empty() {
        return None;
    }
    let (kind, rest) = if inner.starts_with('#') {
        (Kind::Heading, inner.trim_start_matches('#').trim())
    } else if let Some(item) = inner.strip_prefix("- ").or_else(|| inner.strip_prefix("* ")) {
        let spaces = text.len() - text.trim_start().len();
        (Kind::Item((spaces / 2).min(3)), item.trim())
    } else {
        (Kind::Text, inner)
    };
    // a line all in one star each side is a small heading, as `**` round it would be
    let slanted = rest.strip_prefix('*').and_then(|rest| rest.strip_suffix('*'));
    let slanted = slanted.filter(|inner| !inner.is_empty() && !inner.contains('*')).map(|inner| format!("**{inner}**"));
    let rest = slanted.as_deref().unwrap_or(rest);
    // `**` opens and closes; one left open is only text
    let (mut shown, mut bold, mut from) = (String::new(), Vec::new(), None);
    let pieces: Vec<&str> = rest.split("**").collect();
    let pairs = (pieces.len() - 1) / 2 * 2;
    for (n, piece) in pieces.iter().enumerate() {
        if n > 0 {
            if n > pairs {
                shown.push_str("**");
            } else if let Some(start) = from.take() {
                bold.push(start..shown.len());
            } else {
                from = Some(shown.len());
            }
        }
        shown.push_str(piece);
    }
    bold.retain(|range| !range.is_empty());
    Some(Line { kind, text: shown, bold, mine: false })
}

/// The words that say what a line is about, each as its first letters: "photos" and "photo" are the same.
fn about(text: &str) -> Vec<String> {
    let folded = fold(text);
    let mut words: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric() && !('\u{900}'..='\u{9ff}').contains(&c))
        .filter(|word| {
            (word.chars().count() >= 4 && !PLAIN.contains(word)) || word.starts_with(|c: char| c.is_numeric())
        })
        .map(|word| word.chars().take(5).collect::<String>().trim_end_matches('s').to_string())
        .collect();
    words.sort();
    words.dedup();
    words
}

/// The summary's lines with `mine` among them.
pub fn weave(summary: &str, mine: &[String]) -> Vec<Line> {
    let mut lines: Vec<Line> = summary.lines().filter_map(line).collect();
    let words: Vec<Vec<String>> = lines.iter().map(|line| about(&line.text)).collect();
    let mut after: Vec<(usize, &String)> = Vec::new();
    let mut loose = Vec::new();
    for text in mine {
        let own = about(text);
        let shared = |n: &usize| own.iter().filter(|word| words[*n].contains(word)).count();
        // the first of the closest
        let closest = (0..lines.len()).filter(|n| lines[*n].kind != Kind::Heading).rev().max_by_key(shared);
        match closest {
            Some(n) if shared(&n) >= 2 || (shared(&n) == 1 && own.len() <= 2) => after.push((n, text)),
            _ => loose.push(text),
        }
    }
    let written = |text: &String, kind| Line { kind, text: text.clone(), bold: Vec::new(), mine: true };
    // from the end, so places before stay right; a line's own in the order they were written
    after.sort_by_key(|(n, _)| *n);
    for (n, text) in after.into_iter().rev() {
        let kind = if lines[n].kind == Kind::Text { Kind::Item(0) } else { lines[n].kind };
        lines.insert(n + 1, written(text, kind));
    }
    if !loose.is_empty() {
        let heading = |text: &str| Line { kind: Kind::Heading, text: text.into(), bold: Vec::new(), mine: false };
        // or the summary would read as one of them
        if lines.first().is_some_and(|line| line.kind != Kind::Heading) {
            lines.insert(0, heading("Summary"));
        }
        let own = loose.into_iter().map(|text| written(text, Kind::Item(0)));
        lines.splice(0..0, std::iter::once(heading("Your notes")).chain(own));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_signs_are_taken_off() {
        let shown = |text| line(text).map(|line| (line.kind, line.text, line.bold));
        assert_eq!(shown("## Booking page"), Some((Kind::Heading, "Booking page".into(), vec![])));
        assert_eq!(
            shown("- **Ravi:** stop it"),
            Some((Kind::Item(0), "Ravi: stop it".into(), std::iter::once(0..5).collect()))
        );
        assert_eq!(shown("  - inner"), Some((Kind::Item(1), "inner".into(), vec![])));
        assert_eq!(shown("*Campaigns*"), Some((Kind::Text, "Campaigns".into(), std::iter::once(0..9).collect())));
        assert_eq!(shown("2 * 3 is 6"), Some((Kind::Text, "2 * 3 is 6".into(), vec![])));
        assert_eq!(shown("2 ** 3 is 8"), Some((Kind::Text, "2 ** 3 is 8".into(), vec![])));
        assert_eq!(shown("  "), None);
    }

    #[test]
    fn own_notes_go_after_the_line_they_are_about() {
        let summary = "## Booking page\n- New photos are in, live today\n- The Book button sits higher\n## Reminder emails\n- \
                       Reminders go out twice for some guests";
        let mine =
            ["keep the old photos", "reminders: not for guests who cancel", "lunch with Noor?"].map(String::from);
        let lines = weave(summary, &mine);
        let shown: Vec<(&str, bool)> = lines.iter().map(|line| (line.text.as_str(), line.mine)).collect();
        assert_eq!(
            shown,
            [
                ("Your notes", false),
                ("lunch with Noor?", true),
                ("Booking page", false),
                ("New photos are in, live today", false),
                ("keep the old photos", true),
                ("The Book button sits higher", false),
                ("Reminder emails", false),
                ("Reminders go out twice for some guests", false),
                ("reminders: not for guests who cancel", true),
            ]
        );
    }

    #[test]
    fn own_notes_stay_in_order_and_need_no_summary() {
        let mine = ["photos first", "photos second"].map(String::from);
        let order: Vec<String> = weave("- New photos", &mine).into_iter().map(|line| line.text).collect();
        assert_eq!(order, ["New photos", "photos first", "photos second"]);
        let alone: Vec<String> = weave("", &mine).into_iter().map(|line| line.text).collect();
        assert_eq!(alone, ["Your notes", "photos first", "photos second"]);
        let apart: Vec<String> = weave("- A button", &mine[..1]).into_iter().map(|line| line.text).collect();
        assert_eq!(apart, ["Your notes", "photos first", "Summary", "A button"]);
    }
}
