// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Finding a setting by name or by an everyday word for it, in Settings and with ⌘K. One that's found is shown, never
//! changed.

use super::{Page, Preferences};
use crate::look::Icon;
use gpui::{Pixels, ScrollHandle, px};
use std::cell::{Cell, RefCell};
use voice_core::settings::{Look, OtherSound, Tidy};

/// Something in Settings to look for.
pub struct Setting {
    pub title: &'static str,
    /// The row it's in, by its words there; none for the top of the page.
    row: Option<&'static str>,
    /// None for the AI page, which the window draws itself.
    pub page: Option<Page>,
    /// Other words for it that aren't shown.
    also: &'static str,
}

const fn at(page: Page, title: &'static str, also: &'static str) -> Setting {
    Setting { title, row: Some(title), page: Some(page), also }
}

const fn within(page: Page, title: &'static str, row: &'static str, also: &'static str) -> Setting {
    Setting { title, row: Some(row), page: Some(page), also }
}

const fn ai(title: &'static str, also: &'static str) -> Setting {
    Setting { title, row: None, page: None, also }
}

/// All there is, in the order of the pages.
pub const SETTINGS: [Setting; 41] = [
    at(Page::General, "Look", "theme dark light mode appearance colour color night"),
    at(Page::General, OPENS, "login startup launch boot autostart begin"),
    within(Page::General, "Microphone permission", "Microphone", "allow access privacy mic not working"),
    within(
        Page::General,
        "Accessibility permission",
        "Accessibility",
        "allow access privacy paste typing not working system app protection override",
    ),
    within(
        Page::General,
        "System audio permission",
        "System audio",
        "allow access privacy screen recording other side",
    ),
    at(Page::General, "New versions", "update upgrade check version"),
    at(Page::General, "Look for new versions", "update automatic check"),
    at(Page::General, "Update by itself", "automatic updates auto upgrade install"),
    within(Page::General, "Report a problem", "Something wrong?", "bug help support feedback issue github contact"),
    at(Page::General, "Ask how it went", "feedback rating thumbs survey"),
    within(Page::General, "About Loudpaper", ABOUT, "version licence license whats new credits copyright"),
    at(Page::Dictation, "Hold to talk", "key shortcut hotkey fn keyboard push start dictate"),
    at(Page::Dictation, "Hands-free", "key shortcut hotkey space lock without holding"),
    at(Page::Dictation, "Wake word", "hey voice activate name listen always"),
    within(Page::Dictation, "Languages", "You speak", "bangla bengali hindi english hinglish speech"),
    within(Page::Dictation, "English speech model", "You speak", "cohere parakeet nano accuracy memory"),
    within(Page::Dictation, "Bangla and Hindi letters", "You speak", "script roman unicode bijoy kruti dev type"),
    at(Page::Dictation, "Tidy grammar and punctuation", "ai correct fix spelling clean claude gemini rewrite"),
    at(Page::Sound, "Microphone", "mic input airpods headset device"),
    at(Page::Sound, "Other sound", "volume music mute quiet focus duck lower calls background noise"),
    within(Page::Sound, "How quiet", "Other sound", "volume percent lower"),
    within(Page::Sound, "Leave it alone in headphones", "Other sound", "airpods earphones bluetooth volume"),
    within(Page::Sound, "Loudpaper’s sounds", "Sounds", "chime beep tick noise effects mute"),
    Setting {
        title: "Your words",
        row: None,
        page: Some(Page::Words),
        also: "dictionary vocabulary names spelling custom learn wrong",
    },
    at(Page::Meetings, "Write a summary after each meeting", "notes automatic ai"),
    within(Page::Meetings, "Who writes summaries", "Written by", "claude codex gemini model ai local key api"),
    within(Page::Meetings, "Gemini key", "Written by", "google api ai studio token"),
    at(Page::Meetings, "Offer to take notes when a call begins", "detect record google meet slack whatsapp zoom ask"),
    at(Page::Meetings, "Stop when the call ends", "recording automatic finish"),
    at(Page::Meetings, "Show the small bar", "floating overlay recording window hide"),
    within(Page::Meetings, "Calendar", "Show your next meetings on Home", "google events connect upcoming today"),
    at(Page::Meetings, "Remind me before a meeting", "notification alert minutes calendar"),
    at(Page::Meetings, "Count down in the menu bar", "timer calendar status next"),
    at(Page::Meetings, "Keep the sound", "audio recording save delete days storage"),
    at(Page::Meetings, "Where notes are kept", "folder files location finder export storage"),
    ai("Who answers your questions", "ask claude codex gemini model ai local"),
    ai("Connect Claude", "ai app mcp desktop code"),
    ai("Connect Codex", "ai app mcp openai chatgpt gpt"),
    ai("Connect Cursor", "ai app mcp editor"),
    ai("Connect Gemini", "ai app mcp google cli"),
    ai("Connect another AI app", "mcp server vs code opencode"),
];

/// The row about opening it with the computer.
const OPENS: &str = if cfg!(windows) { "Open when Windows starts" } else { "Open when the Mac starts" };

/// The row that names the version.
pub const ABOUT: &str = concat!("Loudpaper ", env!("CARGO_PKG_VERSION"));

/// Those that have every word typed at the start of one of theirs, the ones with it in their title first.
pub fn matching(typed: &str) -> Vec<usize> {
    let sought = words(typed);
    if sought.is_empty() {
        return Vec::new();
    }
    let has = |theirs: &[String]| sought.iter().all(|word| theirs.iter().any(|w| w.starts_with(word.as_str())));
    let mut found: Vec<(bool, usize)> = Vec::new();
    for (n, setting) in SETTINGS.iter().enumerate().filter(|(_, setting)| setting.is_here()) {
        let title = words(setting.title);
        let page = setting.page.map_or("AI", Page::name);
        let all = [title.clone(), words(setting.also), words(page)].concat();
        if has(&all) {
            found.push((!has(&title), n));
        }
    }
    found.sort();
    found.into_iter().map(|(_, n)| n).collect()
}

fn words(text: &str) -> Vec<String> {
    let apart = |c: char| !c.is_alphanumeric();
    text.to_lowercase().split(apart).filter(|word| !word.is_empty()).map(String::from).collect()
}

impl Setting {
    /// Whether this computer has it: on Windows there are no meetings yet, no volume to lower and fewer permissions, and
    /// the Store brings new versions.
    fn is_here(&self) -> bool {
        const MAC_ONLY: [&str; 3] = ["Accessibility", "System audio", "Other sound"];
        const NOT_FROM_STORE: [&str; 3] = ["New versions", "Look for new versions", "Update by itself"];
        let row = self.row.unwrap_or_default();
        (crate::MEETINGS || !matches!(self.page, None | Some(Page::Meetings)))
            && !(cfg!(windows) && MAC_ONLY.contains(&row))
            && !(NOT_FROM_STORE.contains(&row) && crate::store::is_from_store())
    }

    pub fn icon(&self) -> Icon {
        self.page.map_or(Icon::Sparkles, Page::icon)
    }

    /// "Settings, Sound"
    pub fn place(&self) -> String {
        format!("Settings, {}", self.page.map_or("AI", Page::name))
    }
}

impl Page {
    pub fn name(self) -> &'static str {
        match self {
            Self::General | Self::Licences | Self::Licence(_) => "General",
            Self::Dictation | Self::Apps => "Dictation",
            Self::Sound => "Sound",
            Self::Words => "Words",
            Self::Meetings => "Meetings",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::General | Self::Licences | Self::Licence(_) => Icon::Gear,
            Self::Dictation | Self::Apps => Icon::Mic,
            Self::Sound => Icon::Speaker,
            Self::Words => Icon::Book,
            Self::Meetings => Icon::Video,
        }
    }
}

impl Preferences {
    /// What a setting is now, where a word says it.
    pub fn now(&self, n: usize) -> Option<&'static str> {
        let on = |on: bool| Some(if on { "On" } else { "Off" });
        let saved = &self.saved;
        match SETTINGS[n].title {
            "Look" => Some(match saved.look {
                Look::System if cfg!(windows) => "Same as Windows",
                Look::System => "Same as the Mac",
                Look::Light => "Light",
                Look::Dark => "Dark",
            }),
            "Look for new versions" => on(saved.look_for_updates),
            "Update by itself" => on(saved.auto_update),
            "Ask how it went" => on(saved.ask_feedback),
            "Hold to talk" => Some(saved.talk_key.name()),
            "Wake word" => on(saved.wake_word_on),
            "Tidy grammar and punctuation" => Some(match saved.tidy {
                Tidy::Off => "Off",
                Tidy::Gemini => "Gemini",
                Tidy::Claude => "Claude",
                Tidy::Mac => {
                    if cfg!(windows) {
                        "This PC"
                    } else {
                        "This Mac"
                    }
                }
            }),
            "Other sound" => Some(match saved.other_sound {
                OtherSound::Leave => "Left alone",
                OtherSound::Quieter => "Quieter",
                OtherSound::Silent => "Silent",
            }),
            "Loudpaper’s sounds" => on(saved.sounds),
            "Write a summary after each meeting" => on(saved.summaries != Some(false)),
            "Offer to take notes when a call begins" => on(saved.offer_notes),
            "Stop when the call ends" => on(saved.stop_with_call),
            "Show the small bar" => on(saved.show_bar),
            "Count down in the menu bar" => on(saved.count_down),
            _ => None,
        }
    }
}

/// The row to show and light up, while its page is drawn.
struct Lit {
    row: &'static str,
    scroll: ScrollHandle,
    /// Its place is known, so the page was scrolled to it.
    shown: Cell<bool>,
}

thread_local! {
    static LIT: RefCell<Option<Lit>> = const { RefCell::new(None) };
}

/// Lights the row of a setting that was found, the next times its page is drawn.
pub(super) fn light(n: usize, scroll: &ScrollHandle) {
    let lit = SETTINGS[n].row.map(|row| Lit { row, scroll: scroll.clone(), shown: Cell::new(false) });
    LIT.with_borrow_mut(|now| *now = lit);
}

pub(super) fn put_out() {
    LIT.with_borrow_mut(|now| *now = None);
}

pub(super) fn is_lit(row: &str) -> bool {
    LIT.with_borrow(|lit| lit.as_ref().is_some_and(|lit| lit.row == row))
}

/// Told where the lit row is, scrolls its page once, to have it a third of the way down. True if it moved.
pub(super) fn is_at(top: Pixels) -> bool {
    LIT.with_borrow(|lit| {
        let Some(lit) = lit.as_ref().filter(|lit| !lit.shown.replace(true)) else { return false };
        let page = lit.scroll.bounds();
        let (mut offset, down) = (lit.scroll.offset(), top - page.top() - page.size.height / 3.);
        let lowest = -lit.scroll.max_offset().y;
        let to = (offset.y - down).max(lowest).min(px(0.));
        let moves = (to - offset.y).abs() > px(1.);
        offset.y = to;
        lit.scroll.set_offset(offset);
        moves
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(typed: &str) -> Vec<&'static str> {
        matching(typed).into_iter().map(|n| SETTINGS[n].title).collect()
    }

    // on Windows there are fewer to find
    #[cfg(target_os = "macos")]
    #[test]
    fn everyday_words_find_a_setting() {
        assert_eq!(found("dark")[0], "Look");
        assert_eq!(found("music")[0], "Other sound");
        assert_eq!(found("login")[0], OPENS);
        assert_eq!(found("bengali")[0], "Languages");
        assert_eq!(found("dictionary")[0], "Your words");
        assert_eq!(found("Grammar"), ["Tidy grammar and punctuation"]);
        assert_eq!(found("hot key"), ["Hold to talk", "Hands-free"], "both words, each at the start of one");
        assert_eq!(found("hotk")[0], "Hold to talk");
        assert!(found("claude").len() >= 3);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn its_title_counts_before_other_words_for_it() {
        assert_eq!(found("mic")[0], "Microphone permission");
        assert_eq!(found("mic sound"), ["Microphone"], "and its page");
        assert_eq!(found("calendar")[0], "Calendar");
        assert_eq!(found("  "), [""; 0]);
        assert_eq!(found("zebra"), [""; 0]);
    }

    /// One whose row was renamed would open its page and light nothing.
    #[test]
    fn each_ones_row_is_on_the_pages() {
        let pages = include_str!("pages.rs");
        for setting in SETTINGS.iter().filter(|setting| setting.row != Some(ABOUT)) {
            if let Some(row) = setting.row {
                assert!(pages.contains(&format!("\"{row}\"")), "{row}");
            }
        }
    }
}
