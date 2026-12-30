// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Asking now and then how it went, and the page on GitHub where they can say what didn't. Nothing is sent from here: a
//! link opens in their browser, filled in, and they post it or don't. It never has a word of what they said in it.

/// How many dictations go by before it asks, each time the app is opened.
pub const AFTER: u32 = 5;
/// Days until it asks again: after it was asked, answered or not, and after they said it was good.
pub const AGAIN_DAYS: u64 = 7;
pub const AGAIN_GOOD_DAYS: u64 = 30;

const ISSUES: &str = "https://github.com/shihabshaharia/loudpaper/issues/new";

/// Whether to ask after this dictation, the `typed`th since the app was opened. Days are counted from 1970; `not_before`
/// is none until it has asked once.
pub fn is_due(typed: u32, today: u64, not_before: Option<u64>) -> bool {
    // one far ahead is from a clock set back since
    typed >= AFTER && not_before.is_none_or(|day| today >= day || day - today > AGAIN_GOOD_DAYS)
}

/// What went wrong, as offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    Words,
    Missing,
    Slow,
    Place,
    Names,
    Untrue,
    Other,
}

impl Wrong {
    pub const DICTATION: [Self; 5] = [Self::Words, Self::Missing, Self::Slow, Self::Place, Self::Other];
    pub const SUMMARY: [Self; 4] = [Self::Untrue, Self::Missing, Self::Names, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Words => "Wrong words",
            Self::Missing => "Something’s missing",
            Self::Slow => "Too slow",
            Self::Place => "Went to the wrong place",
            Self::Names => "Wrong names",
            Self::Untrue => "Got something wrong",
            Self::Other => "Something else",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Dictation,
    Summary,
}

/// The page for a new issue, with its title and the questions filled in. It's given no text of theirs to put there:
/// anyone can read an issue.
pub fn link(about: About, wrong: Wrong, version: &str, macos: &str) -> String {
    let what = match about {
        About::Dictation => "Dictation",
        About::Summary => "Meeting summary",
    };
    let title = format!("{what}: {}", wrong.label().replace('’', "'").to_lowercase());
    let body = format!(
        "Anyone can read this, so leave out anything private.\n\nWhat I expected:\n\nWhat I got:\n\n\
         Language I spoke:\n\nLoudpaper {version}, macOS {macos}"
    );
    format!("{ISSUES}?title={}&body={}", encoded(&title), encoded(&body))
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_after_a_few_and_then_not_for_days() {
        assert!(!is_due(AFTER - 1, 20_000, None), "they've hardly used it");
        assert!(is_due(AFTER, 20_000, None));
        assert!(!is_due(50, 20_000, Some(20_007)));
        assert!(is_due(AFTER, 20_007, Some(20_007)));
        assert!(is_due(AFTER, 20_000, Some(29_000)), "the clock was wrong then");
    }

    #[test]
    fn the_link_opens_a_filled_in_issue() {
        let link = link(About::Dictation, Wrong::Missing, "0.1.0", "27.2");
        assert!(link.starts_with(
            "https://github.com/shihabshaharia/loudpaper/issues/new?title=Dictation%3A%20something%27s%20missing&body="
        ));
        assert!(link.ends_with("Loudpaper%200.1.0%2C%20macOS%2027.2"));
        assert!(link.bytes().all(|b| b.is_ascii_graphic()));
        assert_eq!(link.matches(['?', '&']).count(), 2, "nothing in it breaks it up");
    }
}
