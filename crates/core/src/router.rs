// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Decides what a finished piece of speech means: text to type, a command to run, or nothing.

use crate::lang::{Language, match_key};
use std::{collections::HashMap, sync::OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    NewLine,
    SelectAll,
    DeleteLastWord,
    StartOver,
    Undo,
    Redo,
    Copy,
    Paste,
    PressTab,
    PressEscape,
}

/// Something done to the Mac or the app in front rather than to the words: after the wake word, or as a whole dictation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    CloseTab,
    NextTab,
    PreviousTab,
    Reload,
    ScrollDown,
    ScrollUp,
    ScrollToTop,
    ScrollToBottom,
    VolumeUp,
    VolumeDown,
    /// Sound off, or back on.
    Mute(bool),
    /// The play key: plays, or pauses.
    PlayPause,
    NextTrack,
    PreviousTrack,
    Screenshot,
    LockScreen,
    /// The volume set to this percent.
    Volume(u8),
    /// Keys said by name: "press command shift t".
    Press(Chord),
}

/// Keys pressed together: the modifiers held, and one key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
    pub key: Key,
}

impl Chord {
    /// `key` on its own.
    pub const fn key(key: Key) -> Self {
        Self { command: false, shift: false, option: false, control: false, key }
    }
}

/// A key by what it is, not by what a layout writes with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A letter, digit or mark, as on a US keyboard: `'t'`, `'3'`, `'/'`.
    Char(char),
    Return,
    Tab,
    Space,
    /// The one that deletes backwards: Delete on a Mac, Backspace elsewhere.
    Delete,
    ForwardDelete,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F12.
    F(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Type(String),
    /// Press Enter in the app in front.
    SendIt,
    /// Open this app, named as the catalog names it.
    OpenApp(String),
    Edit(Edit),
    Do(Action),
    /// Start taking meeting notes, or stop.
    Notes {
        start: bool,
    },
    /// Asked to open something that isn't installed.
    AppNotFound(String),
    /// Spoken to the app, but not a command it knows.
    Unrecognised,
    /// Not for the app: ordinary talk in the room.
    Ignored,
}

/// Who the speech was meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The shortcut was held: every word is text.
    PushToTalk,
    /// Hands-free, no wake word: only `type …`, `send it` and `open [app]`.
    Waiting,
    /// Just after the wake word: every command.
    Awake,
}

struct Phrases {
    /// Said before the text to type.
    type_prefix: &'static [&'static str],
    send: &'static [&'static str],
    /// "open Slack": the verb comes first in English...
    open_prefix: &'static [&'static str],
    /// ...and last in Bangla and Hindi ("স্ল্যাক খোলো", "स्लैक खोलो").
    open_suffix: &'static [&'static str],
    edits: &'static [(Edit, &'static [&'static str])],
    actions: &'static [(Action, &'static [&'static str])],
    start_notes: &'static [&'static str],
    stop_notes: &'static [&'static str],
    /// Said before a volume: "set the volume to" 50.
    set_volume: &'static [&'static str],
    /// Said before keys by name: "press" command c.
    press: &'static [&'static str],
}

const ENGLISH: Phrases = Phrases {
    type_prefix: &["type"],
    send: &["send it"],
    open_prefix: &["open"],
    open_suffix: &[],
    edits: &[
        (Edit::NewLine, &["new line", "next line"]),
        (Edit::SelectAll, &["select all", "select everything"]),
        (Edit::DeleteLastWord, &["delete the last word", "delete last word"]),
        (Edit::StartOver, &["start over", "delete everything"]),
        (Edit::Undo, &["undo", "undo that"]),
        (Edit::Redo, &["redo", "redo that"]),
        (Edit::Copy, &["copy", "copy that"]),
        (Edit::Paste, &["paste", "paste that"]),
        (Edit::PressTab, &["press tab"]),
        (Edit::PressEscape, &["press escape"]),
    ],
    // whole sentences only, as for editing: "the next song on the album was great" is talk
    actions: &[
        (Action::NewTab, &["new tab", "open a new tab", "open new tab", "open a tab"]),
        (Action::CloseTab, &["close tab", "close the tab", "close this tab", "close the current tab"]),
        (Action::NextTab, &["next tab", "go to the next tab", "go to next tab", "switch to the next tab"]),
        (
            Action::PreviousTab,
            &[
                "previous tab",
                "go to the previous tab",
                "go to previous tab",
                "switch to the previous tab",
                "go back a tab",
            ],
        ),
        (
            Action::Reload,
            &[
                "reload",
                "reload the page",
                "reload this page",
                "reload page",
                "refresh",
                "refresh the page",
                "refresh this page",
                "refresh page",
            ],
        ),
        (Action::ScrollDown, &["scroll down"]),
        (Action::ScrollUp, &["scroll up"]),
        (
            Action::ScrollToTop,
            &[
                "scroll to the top",
                "scroll to top",
                "scroll to the top of the page",
                "scroll all the way up",
                "go to the top",
                "go to the top of the page",
                "back to the top",
            ],
        ),
        (
            Action::ScrollToBottom,
            &[
                "scroll to the bottom",
                "scroll to bottom",
                "scroll to the bottom of the page",
                "scroll all the way down",
                "go to the bottom",
                "go to the bottom of the page",
            ],
        ),
        (
            Action::VolumeUp,
            &[
                "volume up",
                "turn the volume up",
                "turn volume up",
                "turn up the volume",
                "turn it up",
                "louder",
                "increase the volume",
                "raise the volume",
            ],
        ),
        (
            Action::VolumeDown,
            &[
                "volume down",
                "turn the volume down",
                "turn volume down",
                "turn down the volume",
                "turn it down",
                "quieter",
                "decrease the volume",
                "lower the volume",
            ],
        ),
        (Action::Mute(true), &["mute", "mute the sound", "mute sound", "mute the volume"]),
        (Action::Mute(false), &["unmute", "unmute the sound", "unmute the volume", "sound on"]),
        (
            Action::PlayPause,
            &[
                "play",
                "pause",
                "resume",
                "play music",
                "pause music",
                "play the music",
                "pause the music",
                "resume the music",
                "play the song",
                "pause the song",
                "pause this song",
            ],
        ),
        (
            Action::NextTrack,
            &[
                "next song",
                "next track",
                "skip this song",
                "skip the song",
                "skip song",
                "skip this track",
                "skip track",
                "play the next song",
                "go to the next song",
            ],
        ),
        (
            Action::PreviousTrack,
            &[
                "previous song",
                "previous track",
                "last song",
                "play the previous song",
                "play the last song",
                "go to the previous song",
                "go back a song",
            ],
        ),
        (
            Action::Screenshot,
            &[
                "take a screenshot",
                "take screenshot",
                "screenshot",
                "take a screen shot",
                "screen shot",
                "capture the screen",
            ],
        ),
        (
            Action::LockScreen,
            &[
                "lock screen",
                "lock the screen",
                "lock my screen",
                "lock the computer",
                "lock my computer",
                "lock computer",
                "lock the mac",
                "lock my mac",
            ],
        ),
    ],
    start_notes: &[
        "start notes",
        "start taking notes",
        "take notes",
        "take meeting notes",
        "start meeting notes",
        "start the meeting notes",
        "start note taking",
    ],
    stop_notes: &[
        "stop notes",
        "stop taking notes",
        "stop meeting notes",
        "stop the meeting notes",
        "stop note taking",
        "end notes",
        "end meeting notes",
        "end the meeting notes",
    ],
    set_volume: &[
        "volume",
        "volume to",
        "volume at",
        "set volume",
        "set volume to",
        "set the volume",
        "set the volume to",
        "set the volume at",
        "turn the volume to",
        "turn volume to",
        "change the volume to",
        "put the volume at",
        "put the volume on",
    ],
    press: &["press", "hit"],
};

/// First draft, to be checked by native speakers. Borrowed English words are here in Bangla script, and count in
/// English too ([`BORROWED`]).
const BANGLA: Phrases = Phrases {
    type_prefix: &["লেখো", "লিখো", "টাইপ করো", "টাইপ"],
    send: &["পাঠাও", "পাঠিয়ে দাও", "সেন্ড করো", "সেন্ড ইট"],
    open_prefix: &["ওপেন"],
    open_suffix: &["খোলো", "খুলো", "ওপেন করো"],
    edits: &[
        (Edit::NewLine, &["নতুন লাইন", "নিউ লাইন"]),
        (Edit::SelectAll, &["সব সিলেক্ট করো", "সব বাছাই করো", "সিলেক্ট অল"]),
        (Edit::DeleteLastWord, &["শেষ শব্দ মুছো", "শেষ শব্দ মুছে দাও", "শেষ শব্দটা মুছে দাও"]),
        (Edit::StartOver, &["সব মুছো", "সব মুছে দাও"]),
        (Edit::Undo, &["আনডু", "আনডু করো"]),
        (Edit::Redo, &["রিডু", "রিডু করো"]),
        (Edit::Copy, &["কপি", "কপি করো"]),
        (Edit::Paste, &["পেস্ট", "পেস্ট করো"]),
        (Edit::PressTab, &["ট্যাব চাপো"]),
        (Edit::PressEscape, &["এস্কেপ চাপো"]),
    ],
    actions: &[
        (Action::NewTab, &["নতুন ট্যাব", "নিউ ট্যাব", "নতুন ট্যাব খোলো"]),
        (Action::CloseTab, &["ট্যাব বন্ধ করো", "ট্যাবটা বন্ধ করো"]),
        (Action::NextTab, &["পরের ট্যাব"]),
        (Action::PreviousTab, &["আগের ট্যাব"]),
        (Action::Reload, &["রিলোড", "রিলোড করো", "রিফ্রেশ", "রিফ্রেশ করো"]),
        (Action::ScrollDown, &["নিচে স্ক্রল করো", "স্ক্রল ডাউন"]),
        (Action::ScrollUp, &["উপরে স্ক্রল করো", "স্ক্রল আপ"]),
        (Action::VolumeUp, &["ভলিউম বাড়াও", "সাউন্ড বাড়াও"]),
        (Action::VolumeDown, &["ভলিউম কমাও", "সাউন্ড কমাও"]),
        (Action::Mute(true), &["মিউট", "মিউট করো"]),
        (Action::PlayPause, &["গান চালাও", "গান থামাও"]),
        (Action::NextTrack, &["পরের গান"]),
        (Action::PreviousTrack, &["আগের গান"]),
        (Action::Screenshot, &["স্ক্রিনশট", "স্ক্রিনশট নাও"]),
        (Action::LockScreen, &["স্ক্রিন লক করো", "লক স্ক্রিন"]),
    ],
    start_notes: &["নোট নেওয়া শুরু করো", "নোট শুরু করো"],
    stop_notes: &["নোট নেওয়া বন্ধ করো", "নোট বন্ধ করো"],
    set_volume: &[],
    press: &[],
};

/// First draft, to be checked by native speakers. Borrowed English words are here in
/// Devanagari, and count in English too ([`BORROWED`]).
const HINDI: Phrases = Phrases {
    type_prefix: &["लिखो", "टाइप करो", "टाइप"],
    send: &["भेज दो", "भेज दीजिए", "सेंड करो", "सेंड इट", "सेन्ड इट"],
    open_prefix: &["ओपन"],
    open_suffix: &["खोलो", "खोलिए", "ओपन करो"],
    edits: &[
        (Edit::NewLine, &["नई लाइन", "अगली लाइन", "न्यू लाइन"]),
        (Edit::SelectAll, &["सब सेलेक्ट करो", "सब कुछ सेलेक्ट करो", "सेलेक्ट ऑल"]),
        (Edit::DeleteLastWord, &["आखिरी शब्द मिटाओ", "आखिरी शब्द मिटा दो", "पिछला शब्द मिटा दो"]),
        (Edit::StartOver, &["सब मिटा दो", "सब कुछ मिटा दो"]),
        (Edit::Undo, &["अनडू", "अनडू करो"]),
        (Edit::Redo, &["रीडू", "रीडू करो"]),
        (Edit::Copy, &["कॉपी", "कॉपी करो"]),
        (Edit::Paste, &["पेस्ट", "पेस्ट करो"]),
        (Edit::PressTab, &["टैब दबाओ"]),
        (Edit::PressEscape, &["एस्केप दबाओ"]),
    ],
    actions: &[
        (Action::NewTab, &["नया टैब", "न्यू टैब", "नया टैब खोलो"]),
        (Action::CloseTab, &["टैब बंद करो"]),
        (Action::NextTab, &["अगला टैब"]),
        (Action::PreviousTab, &["पिछला टैब"]),
        (Action::Reload, &["रीलोड", "रीलोड करो", "रिफ्रेश", "रिफ्रेश करो"]),
        (Action::ScrollDown, &["नीचे स्क्रॉल करो", "स्क्रॉल डाउन"]),
        (Action::ScrollUp, &["ऊपर स्क्रॉल करो", "स्क्रॉल अप"]),
        (Action::VolumeUp, &["आवाज़ बढ़ाओ", "वॉल्यूम बढ़ाओ", "आवाज़ तेज़ करो"]),
        (Action::VolumeDown, &["आवाज़ कम करो", "वॉल्यूम कम करो", "आवाज़ धीमी करो"]),
        (Action::Mute(true), &["म्यूट", "म्यूट करो"]),
        (Action::PlayPause, &["गाना चलाओ", "गाना रोको"]),
        (Action::NextTrack, &["अगला गाना"]),
        (Action::PreviousTrack, &["पिछला गाना"]),
        // the model writes it as two words
        (Action::Screenshot, &["स्क्रीनशॉट", "स्क्रीनशॉट लो", "स्क्रीन शॉट", "स्क्रीन शॉट लो"]),
        (Action::LockScreen, &["स्क्रीन लॉक करो", "लॉक स्क्रीन"]),
    ],
    start_notes: &["नोट्स लेना शुरू करो", "नोट्स शुरू करो"],
    stop_notes: &["नोट्स लेना बंद करो", "नोट्स बंद करो"],
    set_volume: &[],
    press: &[],
};

fn phrases(language: Language) -> &'static Phrases {
    match language {
        Language::English => &ENGLISH,
        Language::Bangla => &BANGLA,
        Language::Hindi => &HINDI,
    }
}

/// Common app names as the Bangla and Hindi speech models are likely to write them.
const INDIC_APP_NAMES: &[(&str, &str)] = &[
    ("স্ল্যাক", "Slack"),
    ("ক্রোম", "Google Chrome"),
    ("সাফারি", "Safari"),
    ("কার্সর", "Cursor"),
    ("ক্লড", "Claude"),
    ("হোয়াটসঅ্যাপ", "WhatsApp"),
    ("নোটস", "Notes"),
    ("ফিগমা", "Figma"),
    ("स्लैक", "Slack"),
    ("क्रोम", "Google Chrome"),
    ("सफारी", "Safari"),
    ("कर्सर", "Cursor"),
    ("क्लॉड", "Claude"),
    ("व्हाट्सऐप", "WhatsApp"),
    ("व्हाट्सएप", "WhatsApp"),
    ("नोट्स", "Notes"),
    ("फिग्मा", "Figma"),
];

/// The apps that can be opened by name.
#[derive(Clone, Debug, Default)]
pub struct AppCatalog {
    /// What may be said, and the app's real name.
    names: Vec<(String, String)>,
}

impl AppCatalog {
    pub fn new(installed: impl IntoIterator<Item = String>) -> Self {
        let mut names: Vec<(String, String)> = installed.into_iter().map(|n| (command_key(&n), n)).collect();
        // "open Chrome" for Google Chrome, "open Word" for Microsoft Word
        for maker in ["google ", "microsoft "] {
            let short: Vec<_> = names
                .iter()
                .filter_map(|(key, name)| Some((key.strip_prefix(maker)?.to_string(), name.clone())))
                .filter(|(key, _)| !names.iter().any(|(taken, _)| taken == key))
                .collect();
            names.extend(short);
        }
        for (said, name) in INDIC_APP_NAMES {
            if names.iter().any(|(_, n)| n == name) {
                names.push((command_key(said), name.to_string()));
            }
        }
        Self { names }
    }

    pub fn find(&self, said: &str) -> Option<&str> {
        let key = command_key(said);
        self.names.iter().find(|(k, _)| *k == key).map(|(_, name)| name.as_str())
    }
}

/// English words said in commands, as Bangla and Hindi write them. The speech models write either ("स्क्रीन लॉक करो",
/// "Screen lock करो"), and the app puts some back in English itself ("undo करो").
const BORROWED: &[(&str, &[&str])] = &[
    ("all", &["অল", "ऑल"]),
    ("copy", &["কপি", "कॉपी"]),
    ("down", &["ডাউন", "डाउन"]),
    ("escape", &["এস্কেপ", "एस्केप"]),
    ("it", &["ইট", "इट"]),
    ("line", &["লাইন", "लाइन"]),
    ("lock", &["লক", "लॉक"]),
    ("mute", &["মিউট", "म्यूट"]),
    ("new", &["নিউ", "न्यू"]),
    ("note", &["নোট"]),
    ("notes", &["नोट्स"]),
    ("open", &["ওপেন", "ओपन"]),
    ("paste", &["পেস্ট", "पेस्ट"]),
    ("redo", &["রিডু", "रीडू"]),
    ("refresh", &["রিফ্রেশ", "रिफ्रेश"]),
    ("reload", &["রিলোড", "रीलोड"]),
    ("screen", &["স্ক্রিন", "स्क्रीन"]),
    ("screenshot", &["স্ক্রিনশট", "स्क्रीनशॉट"]),
    ("scroll", &["স্ক্রল", "स्क्रॉल"]),
    ("select", &["সিলেক্ট", "सेलेक्ट"]),
    ("send", &["সেন্ড", "सेंड", "सेन्ड"]),
    ("shot", &["शॉट"]),
    ("sound", &["সাউন্ড"]),
    ("tab", &["ট্যাব", "टैब"]),
    ("tab টা", &["ট্যাবটা", "tabটা"]),
    ("type", &["টাইপ", "टाइप"]),
    ("undo", &["আনডু", "अनडू"]),
    ("up", &["আপ", "अप"]),
    ("volume", &["ভলিউম", "वॉल्यूम"]),
];

/// `text`'s [`match_key`], with English words said in commands in English whichever letters they came in.
fn command_key(text: &str) -> String {
    static ENGLISH_OF: OnceLock<HashMap<String, &str>> = OnceLock::new();
    let key = match_key(text);
    if key.is_ascii() {
        return key;
    }
    let english_of = ENGLISH_OF.get_or_init(|| {
        BORROWED.iter().flat_map(|(english, said)| said.iter().map(|s| (match_key(s), *english))).collect()
    });
    key.split(' ').map(|word| english_of.get(word).copied().unwrap_or(word)).collect::<Vec<_>>().join(" ")
}

/// `text` after its first words, if those are `phrase`.
fn after_phrase<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let text = text.trim();
    let mut rest = text;
    for _ in 0..phrase.split_whitespace().count() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = rest[end..].trim_start();
    }
    let head = &text[..text.len() - rest.len()];
    (!rest.is_empty() && command_key(head) == command_key(phrase)).then_some(rest)
}

/// `text` before its last words, if those are `phrase`.
fn before_phrase<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let text = text.trim();
    let mut rest = text;
    for _ in 0..phrase.split_whitespace().count() {
        let start = rest.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, _)| i);
        rest = rest[..start].trim_end();
    }
    let end = &text[rest.len()..];
    (!rest.is_empty() && command_key(end) == command_key(phrase)).then_some(rest)
}

/// A volume from 0 to 100, if that is all `said` is: "50", "50%", "50 percent", "fifty", "a hundred", "max".
fn percent(said: &str) -> Option<u8> {
    let key = command_key(said);
    let mut words: Vec<&str> = key.split_whitespace().collect();
    if words.last() == Some(&"percent") {
        words.pop();
    } else if words.ends_with(&["per", "cent"]) {
        words.truncate(words.len() - 2);
    }
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let ones = |w: &str| ONES.iter().position(|o| *o == w);
    let tens = |w: &str| TENS.iter().position(|t| *t == w).map(|n| 20 + 10 * n);
    let level = match words.as_slice() {
        [digits] if digits.chars().all(|c| c.is_ascii_digit()) => digits.parse().ok()?,
        ["max" | "maximum" | "full"] | ["hundred"] | ["a" | "one", "hundred"] => 100,
        [word] => ones(word).or_else(|| tens(word))?,
        // "fifty five"
        [ten, one] => tens(ten)? + ones(one).filter(|n| (1..10).contains(n))?,
        _ => return None,
    };
    u8::try_from(level).ok().filter(|level| *level <= 100)
}

/// Keys by their names in English, two words before one.
const KEY_NAMES: &[(&str, Key)] = &[
    ("forward delete", Key::ForwardDelete),
    ("space bar", Key::Space),
    ("back space", Key::Delete),
    ("page up", Key::PageUp),
    ("page down", Key::PageDown),
    ("up arrow", Key::Up),
    ("down arrow", Key::Down),
    ("left arrow", Key::Left),
    ("right arrow", Key::Right),
    ("arrow up", Key::Up),
    ("arrow down", Key::Down),
    ("arrow left", Key::Left),
    ("arrow right", Key::Right),
    ("full stop", Key::Char('.')),
    ("forward slash", Key::Char('/')),
    ("back slash", Key::Char('\\')),
    ("equal sign", Key::Char('=')),
    ("equals sign", Key::Char('=')),
    ("left bracket", Key::Char('[')),
    ("open bracket", Key::Char('[')),
    ("right bracket", Key::Char(']')),
    ("close bracket", Key::Char(']')),
    ("back tick", Key::Char('`')),
    ("double you", Key::Char('w')),
    ("enter", Key::Return),
    ("return", Key::Return),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("spacebar", Key::Space),
    ("delete", Key::Delete),
    ("backspace", Key::Delete),
    ("escape", Key::Escape),
    ("esc", Key::Escape),
    ("up", Key::Up),
    ("down", Key::Down),
    ("left", Key::Left),
    ("right", Key::Right),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("comma", Key::Char(',')),
    ("period", Key::Char('.')),
    ("dot", Key::Char('.')),
    ("slash", Key::Char('/')),
    ("backslash", Key::Char('\\')),
    ("minus", Key::Char('-')),
    ("dash", Key::Char('-')),
    ("hyphen", Key::Char('-')),
    ("equals", Key::Char('=')),
    ("equal", Key::Char('=')),
    ("semicolon", Key::Char(';')),
    ("quote", Key::Char('\'')),
    ("apostrophe", Key::Char('\'')),
    ("backtick", Key::Char('`')),
    ("grave", Key::Char('`')),
    ("zero", Key::Char('0')),
    ("one", Key::Char('1')),
    ("two", Key::Char('2')),
    ("three", Key::Char('3')),
    ("four", Key::Char('4')),
    ("five", Key::Char('5')),
    ("six", Key::Char('6')),
    ("seven", Key::Char('7')),
    ("eight", Key::Char('8')),
    ("nine", Key::Char('9')),
    // letters as the speech model may spell them: "command see"
    ("bee", Key::Char('b')),
    ("see", Key::Char('c')),
    ("sea", Key::Char('c')),
    ("dee", Key::Char('d')),
    ("gee", Key::Char('g')),
    ("jay", Key::Char('j')),
    ("kay", Key::Char('k')),
    ("pee", Key::Char('p')),
    ("queue", Key::Char('q')),
    ("cue", Key::Char('q')),
    ("tee", Key::Char('t')),
    ("tea", Key::Char('t')),
    ("vee", Key::Char('v')),
    ("ex", Key::Char('x')),
    ("why", Key::Char('y')),
    ("zee", Key::Char('z')),
    ("zed", Key::Char('z')),
];

/// Keys said by name, if that is all `said` is: modifiers in any order, then one key. "command shift t", "Cmd+C",
/// "control tab", "enter". A letter, digit or mark needs a modifier with it: "press 1" is more likely talk.
fn chord(said: &str) -> Option<Chord> {
    let key = command_key(said);
    let words: Vec<&str> = key.split_whitespace().collect();
    let mut chord = Chord::key(Key::Escape);
    let mut found = None;
    let mut at = 0;
    while at < words.len() {
        let modifier = match words[at] {
            "command" | "cmd" => Some(&mut chord.command),
            "shift" => Some(&mut chord.shift),
            "option" | "alt" | "opt" => Some(&mut chord.option),
            "control" | "ctrl" | "ctl" => Some(&mut chord.control),
            _ => None,
        };
        if let Some(held) = modifier {
            // each once, and all before the key
            if *held || found.is_some() {
                return None;
            }
            *held = true;
            at += 1;
            continue;
        }
        if found.is_some() {
            return None;
        }
        // "command plus c": plus joins keys, unless it is the key ("command plus" zooms in)
        if words[at] == "plus" && at + 1 < words.len() {
            at += 1;
            continue;
        }
        let two = words.get(at..at + 2).map(|pair| pair.join(" "));
        let (name, size) = match KEY_NAMES.iter().find(|(name, _)| two.as_deref() == Some(*name)) {
            Some((_, name)) => (*name, 2),
            None => {
                let word = words[at];
                let mut letters = word.chars();
                let named = KEY_NAMES.iter().find(|(name, _)| *name == word).map(|(_, key)| *key);
                let single = match (letters.next(), letters.next()) {
                    (Some(c), None) if c.is_ascii_alphanumeric() => Some(Key::Char(c)),
                    _ => None,
                };
                let function = word.strip_prefix('f').and_then(|n| n.parse().ok()).filter(|n| (1..=12).contains(n));
                let key = match word {
                    "plus" => Some(Key::Char('=')),
                    _ => named.or(single).or(function.map(Key::F)),
                };
                (key?, 1)
            }
        };
        found = Some(name);
        at += size;
    }
    chord.key = found?;
    let held = chord.command || chord.shift || chord.option || chord.control;
    (held || !matches!(chord.key, Key::Char(_))).then_some(chord)
}

/// The commands after the wake word other than editing, if `text` is one: tabs, scrolling, sound, screen, keys by name
/// and meeting notes. `key` is `text`'s [`command_key`].
fn awake_command(text: &str, key: &str, phrases: &Phrases) -> Option<Route> {
    let is = |list: &[&str]| list.iter().any(|p| command_key(p) == key);
    if let Some((action, _)) = phrases.actions.iter().find(|(_, said)| is(said)) {
        return Some(Route::Do(*action));
    }
    if is(phrases.start_notes) || is(phrases.stop_notes) {
        return Some(Route::Notes { start: is(phrases.start_notes) });
    }
    // all or nothing: "volume 2 is out" and "press the button" are talk
    if let Some(level) = phrases.set_volume.iter().find_map(|p| after_phrase(text, p).and_then(percent)) {
        return Some(Route::Do(Action::Volume(level)));
    }
    phrases.press.iter().find_map(|p| after_phrase(text, p).and_then(chord)).map(|c| Route::Do(Action::Press(c)))
}

/// What `text` means. Commands in every language of `languages` work, whichever one the speech model listens for.
pub fn route(text: &str, heard: Heard, languages: &[Language], apps: &AppCatalog) -> Route {
    let text = text.trim();
    let key = command_key(text);
    if key.is_empty() {
        return Route::Ignored;
    }
    if heard == Heard::PushToTalk {
        return Route::Type(text.to_string());
    }
    let is = |list: &[&str]| list.iter().any(|p| command_key(p) == key);
    let mut not_found = None;

    // "type" with nothing after it yet, in any language: "type करो" isn't "करो" to type
    let only_type = languages.iter().any(|l| is(phrases(*l).type_prefix));
    // the longest that fits, as English's and Bangla's "type" start Hindi's "type करो" too
    let to_type = (languages.iter().flat_map(|l| phrases(*l).type_prefix))
        .filter_map(|p| Some((p.split(' ').count(), after_phrase(text, p)?)))
        .max_by_key(|(words, _)| *words);

    for phrases in languages.iter().map(|l| phrases(*l)) {
        // whole sentences only: "I'll send it tomorrow" must never press Enter
        if is(phrases.send) {
            return Route::SendIt;
        }
        if heard == Heard::Awake
            && let Some((edit, _)) = phrases.edits.iter().find(|(_, said)| is(said))
        {
            return Route::Edit(*edit);
        }
        // before "open …": "open a new tab" is no app
        if heard == Heard::Awake
            && let Some(command) = awake_command(text, &key, phrases)
        {
            return command;
        }
        if only_type {
            continue;
        }
        if let Some((_, rest)) = to_type {
            return Route::Type(rest.to_string());
        }
        let name = (phrases.open_prefix.iter().find_map(|p| after_phrase(text, p)))
            .or_else(|| phrases.open_suffix.iter().find_map(|p| before_phrase(text, p)));
        if let Some(name) = name {
            match apps.find(name) {
                Some(app) => return Route::OpenApp(app.to_string()),
                None => not_found = Some(name.trim_end_matches(['.', '?', '!', '।']).to_string()),
            }
        }
    }
    match (heard, not_found) {
        // "open the window" said across the room is not a request
        (Heard::Awake, Some(name)) => Route::AppNotFound(name),
        (Heard::Awake, None) => Route::Unrecognised,
        _ => Route::Ignored,
    }
}

/// Something to do after a dictation, or in place of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Press Enter.
    Send,
    Open(String),
    Edit(Edit),
    Do(Action),
    /// Start taking meeting notes if not already, or stop if taking them. The app does this itself; no keys.
    Notes {
        start: bool,
    },
}

/// A dictation made with the shortcut: the text to type, then what to do. A dictation that is only a command ("send
/// it", "undo", "open Slack", "next tab") types nothing. One that ends with "send it" as a sentence of its own is sent after typing.
/// "I'll send it tomorrow" stays text.
pub fn dictation(text: &str, languages: &[Language], apps: &AppCatalog) -> (String, Option<Command>) {
    request(text, languages, apps, false)
}

/// What was asked after the wake word: as a dictation, and the computer's own commands too (tabs, sound, the screen,
/// keys, meeting notes). Those count only there: said with the shortcut, "Take notes.", "Press enter." or "Volume 2"
/// are as likely to be text, and they'd record, send or change the sound.
pub fn request(text: &str, languages: &[Language], apps: &AppCatalog, hands_free: bool) -> (String, Option<Command>) {
    asked(text, languages, apps, hands_free, false)
}

/// A request just made of the computer by name, which may be asked nicely: "close this tab, please", "can you scroll
/// down a bit". Only then: with the shortcut "Please send it." is a message, and in what's said after a command
/// "Could you start over?" may be said to someone else.
pub fn request_by_name(text: &str, languages: &[Language], apps: &AppCatalog) -> (String, Option<Command>) {
    asked(text, languages, apps, true, true)
}

fn asked(
    text: &str,
    languages: &[Language],
    apps: &AppCatalog,
    hands_free: bool,
    by_name: bool,
) -> (String, Option<Command>) {
    let text = text.trim();
    let plain = if hands_free && by_name { without_courtesy(text) } else { None };
    if let Some(plain) = plain
        && !matches!(route(text, Heard::Awake, languages, apps), Route::Type(_))
    {
        match route(&plain, Heard::Awake, languages, apps) {
            Route::SendIt => return (String::new(), Some(Command::Send)),
            Route::OpenApp(app) => return (String::new(), Some(Command::Open(app))),
            Route::Edit(edit) => return (String::new(), Some(Command::Edit(edit))),
            Route::Do(action) => return (String::new(), Some(Command::Do(action))),
            Route::Notes { start } => return (String::new(), Some(Command::Notes { start })),
            _ => {}
        }
    }
    match route(text, Heard::Awake, languages, apps) {
        Route::Do(_) | Route::Notes { .. } if !hands_free => return (text.to_string(), None),
        Route::SendIt => return (String::new(), Some(Command::Send)),
        Route::OpenApp(app) => return (String::new(), Some(Command::Open(app))),
        Route::Edit(edit) => return (String::new(), Some(Command::Edit(edit))),
        Route::Do(action) => return (String::new(), Some(Command::Do(action))),
        Route::Notes { start } => return (String::new(), Some(Command::Notes { start })),
        Route::Type(rest) => return (rest, None),
        Route::AppNotFound(_) | Route::Unrecognised | Route::Ignored => {}
    }
    // the last sentence or clause, after the one before it ends: the speech model often writes "sorry, send it"
    let body = text.trim_end_matches(['.', '!', '?', '।']);
    if let Some((cut, mark)) = body.char_indices().rev().find(|(_, c)| matches!(c, '.' | '!' | '?' | '।' | ',')) {
        let end = cut + mark.len_utf8();
        let (head, last) = (&text[..end], &text[end..]);
        // after a comma, only at the end of a real message: "Please, send it" is still text
        let short = mark == ',' && head.split_whitespace().count() < 3;
        if !short && route(last, Heard::Waiting, languages, apps) == Route::SendIt {
            // the comma before a command is no part of the message
            let head = head.trim().strip_suffix(',').map_or(head.trim().to_string(), |h| format!("{h}."));
            return (head, Some(Command::Send));
        }
    }
    // Bangla and Hindi often come with no punctuation: there only the borrowed "send it" ends a message, as "পাঠাও" and
    // "भेज दो" are just as likely part of it ("ওকে টাকাটা পাঠাও", "उसे पैसे भेज दो": send him the money). In English
    // it's as likely too ("can you send it"), so there must be Bangla or Hindi in it.
    if languages.iter().any(|l| *l != Language::English)
        && body.chars().any(|c| ('\u{0900}'..='\u{09FF}').contains(&c))
        && let Some(head) = before_phrase(body, "send it")
        && head.split_whitespace().count() >= 2
    {
        return (head.to_string(), Some(Command::Send));
    }
    (text.to_string(), None)
}

/// Words that ask nicely, said before a request: "please", "can you"…
const ASKING: &[&str] = &[
    "please",
    "can you",
    "could you",
    "would you",
    "will you",
    "kindly",
    "just",
    "now",
    "ok",
    "okay",
    "hey",
    "go ahead and",
    "প্লিজ",
    "একটু",
    "प्लीज़",
    "प्लीज",
    "ज़रा",
    "जरा",
];
/// and after it: "for me", "a bit"…
const THANKING: &[&str] = &[
    "please",
    "for me",
    "now",
    "right now",
    "thanks",
    "thank you",
    "a bit",
    "a little",
    "a little bit",
    "quickly",
    "প্লিজ",
    "একটু",
    "তো",
    "प्लीज़",
    "प्लीज",
    "ज़रा",
    "जरा",
    "ना",
];

/// A request without the words that only ask nicely around it, in words alone; None if there were none, or nothing else.
fn without_courtesy(text: &str) -> Option<String> {
    let mut words: Vec<String> = command_key(text).split(' ').map(str::to_string).collect();
    let starts = |words: &[String], phrase: &str| {
        let said: Vec<String> = command_key(phrase).split(' ').map(str::to_string).collect();
        words.starts_with(&said).then_some(said.len())
    };
    let ends = |words: &[String], phrase: &str| {
        let said: Vec<String> = command_key(phrase).split(' ').map(str::to_string).collect();
        words.ends_with(&said).then_some(said.len())
    };
    let before = words.len();
    loop {
        let longest = |list: &[&str], at: &dyn Fn(&[String], &str) -> Option<usize>| {
            list.iter().filter_map(|p| at(&words, p)).max()
        };
        if let Some(n) = longest(ASKING, &starts).filter(|n| *n < words.len()) {
            words.drain(..n);
        } else if let Some(n) = longest(THANKING, &ends).filter(|n| *n < words.len()) {
            words.truncate(words.len() - n);
        } else {
            break;
        }
    }
    (words.len() < before).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_asked_nicely_after_the_wake_word_is_still_done() {
        let apps = AppCatalog::new(["Slack", "Google Chrome"].map(String::from));
        let asked = |s: &str| request_by_name(s, &Language::ALL, &apps);
        assert_eq!(asked("Close this tab, please."), (String::new(), Some(Command::Do(Action::CloseTab))));
        assert_eq!(asked("Can you scroll down a bit?"), (String::new(), Some(Command::Do(Action::ScrollDown))));
        assert_eq!(asked("Please open Slack for me."), (String::new(), Some(Command::Open("Slack".into()))));
        assert_eq!(asked("Undo that, thanks."), (String::new(), Some(Command::Edit(Edit::Undo))));
        assert_eq!(asked("প্লিজ ট্যাব বন্ধ করো"), (String::new(), Some(Command::Do(Action::CloseTab))));
        // still words to type
        for talk in ["Please tell him I'm late.", "Thank you.", "Please.", "Can you send me the deck?"] {
            assert_eq!(asked(talk), (talk.to_string(), None), "{talk}");
        }
        assert_eq!(asked("Type please close the door."), ("please close the door.".to_string(), None));
        // with the shortcut it's a message, nicely asked or not
        let dictated = |s: &str| request(s, &Language::ALL, &apps, false);
        assert_eq!(dictated("Please send it."), ("Please send it.".to_string(), None));
        assert_eq!(dictated("Close this tab, please."), ("Close this tab, please.".to_string(), None));
        // nor in what's said after a command, without the name: maybe to someone else
        let after = |s: &str| request(s, &Language::ALL, &apps, true);
        assert_eq!(after("Could you start over?"), ("Could you start over?".to_string(), None));
        assert_eq!(after("Can you send it?"), ("Can you send it?".to_string(), None));
    }

    fn run(text: &str, heard: Heard) -> Route {
        let apps = ["Slack", "Google Chrome", "Notes", "Microsoft Word"].map(String::from);
        route(text, heard, &Language::ALL, &AppCatalog::new(apps))
    }
    fn typed(s: &str) -> Route {
        Route::Type(s.into())
    }
    fn open(s: &str) -> Route {
        Route::OpenApp(s.into())
    }

    #[test]
    fn push_to_talk_types_everything() {
        for s in ["Send it.", "open Slack", "পাঠাও"] {
            assert_eq!(run(s, Heard::PushToTalk), typed(s));
        }
        assert_eq!(run("  ", Heard::PushToTalk), Route::Ignored);
    }

    fn dictated(text: &str) -> (String, Option<Command>) {
        let apps = ["Slack", "Google Chrome"].map(String::from);
        dictation(text, &Language::ALL, &AppCatalog::new(apps))
    }

    /// As said after the wake word.
    fn asked(text: &str) -> (String, Option<Command>) {
        let apps = ["Slack", "Google Chrome"].map(String::from);
        request(text, &Language::ALL, &AppCatalog::new(apps), true)
    }

    #[test]
    fn a_dictation_can_end_by_sending() {
        let sent = |s: &str| (s.to_string(), Some(Command::Send));
        assert_eq!(dictated("Thanks bhai, see you tonight. Send it."), sent("Thanks bhai, see you tonight."));
        assert_eq!(dictated("Is that okay? Send it"), sent("Is that okay?"));
        assert_eq!(dictated("Send it."), sent(""));
        assert_eq!(dictated("দেখা হবে। পাঠাও।"), sent("দেখা হবে।"));
        // with no punctuation, as the Bangla model writes it: only the borrowed "send it" sends
        assert_eq!(dictated("আমি একটু পরে আসছি সেন্ড ইট"), sent("আমি একটু পরে আসছি"));
        assert_eq!(dictated("ওকে টাকাটা পাঠাও"), ("ওকে টাকাটা পাঠাও".to_string(), None));
        assert_eq!(dictated("ওটা সেন্ড ইট"), ("ওটা সেন্ড ইট".to_string(), None), "too short to be a message");
        assert_eq!(dictated("মেইলটা আবার রিসেন্ড ইট"), ("মেইলটা আবার রিসেন্ড ইট".to_string(), None), "part of a word");
        assert_eq!(dictated("I'm running a bit late, sorry, send it."), sent("I'm running a bit late, sorry."));
    }

    #[test]
    fn sending_said_in_a_sentence_is_text() {
        for s in [
            "I'll send it tomorrow.",
            "Can you send it to me? Then call.",
            "Please, send it.",
            "Check it. Send it now.",
        ] {
            assert_eq!(dictated(s), (s.to_string(), None));
        }
    }

    #[test]
    fn a_dictation_that_is_only_a_command_types_nothing() {
        assert_eq!(dictated("Undo."), (String::new(), Some(Command::Edit(Edit::Undo))));
        assert_eq!(dictated("New line"), (String::new(), Some(Command::Edit(Edit::NewLine))));
        assert_eq!(dictated("Open Slack."), (String::new(), Some(Command::Open("Slack".into()))));
        assert_eq!(dictated("Type, send it."), ("send it.".into(), None), "type says it's text");
        assert_eq!(dictated("Open the door."), ("Open the door.".into(), None), "no such app: it's text");
        assert_eq!(dictated("Copy that, over."), ("Copy that, over.".into(), None));
    }

    #[test]
    fn three_commands_need_no_wake_word() {
        assert_eq!(run("Type, Hello there. How are you?", Heard::Waiting), typed("Hello there. How are you?"));
        assert_eq!(run("Send it.", Heard::Waiting), Route::SendIt);
        assert_eq!(run("Open Slack.", Heard::Waiting), open("Slack"));
        assert_eq!(run("open chrome", Heard::Waiting), open("Google Chrome"));
        assert_eq!(run("open word", Heard::Waiting), open("Microsoft Word"));
    }

    #[test]
    fn the_same_three_in_bangla() {
        assert_eq!(run("লেখো আমি আসছি।", Heard::Waiting), typed("আমি আসছি।"));
        assert_eq!(run("টাইপ করো আমি আসছি।", Heard::Waiting), typed("আমি আসছি।"));
        assert_eq!(run("পাঠিয়ে দাও।", Heard::Waiting), Route::SendIt);
        assert_eq!(run("সেন্ড ইট", Heard::Waiting), Route::SendIt);
        assert_eq!(run("স্ল্যাক খোলো।", Heard::Waiting), open("Slack"));
        assert_eq!(run("ক্রোম ওপেন করো", Heard::Waiting), open("Google Chrome"));
        assert_eq!(run("Slack খোলো", Heard::Waiting), open("Slack"));
    }

    #[test]
    fn ordinary_talk_does_nothing() {
        for s in [
            "I'll send it tomorrow.",
            "Open the window, please.",
            "He types fast.",
            "type",
            "send",
            "টাইপ করো",
            "new line",
            "undo",
            "জানালাটা খোলো।",
            "আমি কাল পাঠাব।",
        ] {
            assert_eq!(run(s, Heard::Waiting), Route::Ignored, "{s}");
        }
    }

    #[test]
    fn the_wake_word_unlocks_editing() {
        assert_eq!(run("New line.", Heard::Awake), Route::Edit(Edit::NewLine));
        assert_eq!(run("delete the last word", Heard::Awake), Route::Edit(Edit::DeleteLastWord));
        assert_eq!(run("নতুন লাইন", Heard::Awake), Route::Edit(Edit::NewLine));
        assert_eq!(run("সব মুছে দাও।", Heard::Awake), Route::Edit(Edit::StartOver));
        assert_eq!(run("Send it.", Heard::Awake), Route::SendIt);
    }

    #[test]
    fn awake_it_says_what_it_could_not_do() {
        assert_eq!(run("Open Photoshop.", Heard::Awake), Route::AppNotFound("Photoshop".into()));
        assert_eq!(run("make me a sandwich", Heard::Awake), Route::Unrecognised);
    }

    fn did(action: Action) -> Route {
        Route::Do(action)
    }

    #[test]
    fn the_wake_word_unlocks_tabs_scrolling_and_the_screen() {
        for (said, action) in [
            ("New tab.", Action::NewTab),
            ("Open a new tab.", Action::NewTab),
            ("close this tab", Action::CloseTab),
            ("Go to the next tab.", Action::NextTab),
            ("Switch to the previous tab.", Action::PreviousTab),
            ("Reload the page.", Action::Reload),
            ("Refresh.", Action::Reload),
            ("Scroll down.", Action::ScrollDown),
            ("scroll up", Action::ScrollUp),
            ("Scroll to the top.", Action::ScrollToTop),
            ("Go to the bottom of the page.", Action::ScrollToBottom),
            ("Take a screenshot.", Action::Screenshot),
            ("Screenshot.", Action::Screenshot),
            ("Lock the screen.", Action::LockScreen),
            ("Lock my Mac.", Action::LockScreen),
        ] {
            assert_eq!(run(said, Heard::Awake), did(action), "{said}");
        }
    }

    #[test]
    fn the_wake_word_unlocks_sound() {
        for (said, action) in [
            ("Volume up.", Action::VolumeUp),
            ("Turn the volume up.", Action::VolumeUp),
            ("Turn up the volume.", Action::VolumeUp),
            ("Louder.", Action::VolumeUp),
            ("Turn the volume down.", Action::VolumeDown),
            ("Mute.", Action::Mute(true)),
            ("Unmute.", Action::Mute(false)),
            ("Pause.", Action::PlayPause),
            ("Play the music.", Action::PlayPause),
            ("Next song.", Action::NextTrack),
            ("Skip this song.", Action::NextTrack),
            ("Previous track.", Action::PreviousTrack),
            ("Go back a song.", Action::PreviousTrack),
        ] {
            assert_eq!(run(said, Heard::Awake), did(action), "{said}");
        }
    }

    #[test]
    fn the_volume_can_be_set() {
        for (said, level) in [
            ("Volume 50.", 50),
            ("Set the volume to 50.", 50),
            ("set volume to 30%", 30),
            ("Volume to 75 percent.", 75),
            ("Set the volume to fifty.", 50),
            ("Volume twenty five.", 25),
            ("Set the volume to a hundred.", 100),
            ("Volume max.", 100),
            ("Volume zero.", 0),
            ("Turn the volume to 10.", 10),
        ] {
            assert_eq!(run(said, Heard::Awake), did(Action::Volume(level)), "{said}");
        }
        for said in ["Volume 500.", "Volume 2 is out.", "Set the volume to loud.", "Volume fifty ten.", "volume"] {
            assert!(!matches!(run(said, Heard::Awake), Route::Do(_)), "{said}");
        }
    }

    #[test]
    fn keys_can_be_pressed_by_name() {
        let chord = |command, shift, option, control, key| Chord { command, shift, option, control, key };
        for (said, wanted) in [
            ("Press command C.", chord(true, false, false, false, Key::Char('c'))),
            ("Press Command-Shift-T.", chord(true, true, false, false, Key::Char('t'))),
            ("press shift command t", chord(true, true, false, false, Key::Char('t'))),
            ("Press Cmd+C.", chord(true, false, false, false, Key::Char('c'))),
            ("Press command plus c", chord(true, false, false, false, Key::Char('c'))),
            ("Press command plus.", chord(true, false, false, false, Key::Char('='))),
            ("Press command see.", chord(true, false, false, false, Key::Char('c'))),
            ("Press enter.", Chord::key(Key::Return)),
            ("Hit return.", Chord::key(Key::Return)),
            ("Hit tab.", Chord::key(Key::Tab)),
            ("Press page down.", Chord::key(Key::PageDown)),
            ("Press space bar.", Chord::key(Key::Space)),
            ("Press control option delete.", chord(false, false, true, true, Key::Delete)),
            ("Press option left arrow.", chord(false, false, true, false, Key::Left)),
            ("Press command 1.", chord(true, false, false, false, Key::Char('1'))),
            ("Press command one.", chord(true, false, false, false, Key::Char('1'))),
            ("Press command comma.", chord(true, false, false, false, Key::Char(','))),
            ("Press F5.", Chord::key(Key::F(5))),
            ("Press control tab.", chord(false, false, false, true, Key::Tab)),
        ] {
            assert_eq!(run(said, Heard::Awake), did(Action::Press(wanted)), "{said}");
        }
        // as before
        assert_eq!(run("Press tab.", Heard::Awake), Route::Edit(Edit::PressTab));
        assert_eq!(run("Press escape.", Heard::Awake), Route::Edit(Edit::PressEscape));
    }

    #[test]
    fn keys_are_all_or_nothing() {
        for said in [
            "Press the button.",
            "Press the red button to start.",
            "Press 1 for sales.",
            "Press c.",
            "Press 1.",
            "Press command.",
            "Press command shift.",
            "Press command c v.",
            "Press command command c.",
            "Press c command.",
            "Press F13.",
            "Press.",
        ] {
            assert!(!matches!(run(said, Heard::Awake), Route::Do(_)), "{said}");
        }
    }

    #[test]
    fn meeting_notes_start_and_stop() {
        assert_eq!(run("Start notes.", Heard::Awake), Route::Notes { start: true });
        assert_eq!(run("Take meeting notes.", Heard::Awake), Route::Notes { start: true });
        assert_eq!(run("Stop notes.", Heard::Awake), Route::Notes { start: false });
        assert_eq!(run("Stop taking notes.", Heard::Awake), Route::Notes { start: false });
        assert_eq!(asked("Start notes."), (String::new(), Some(Command::Notes { start: true })));
        assert_eq!(asked("নোট নেওয়া বন্ধ করো।"), (String::new(), Some(Command::Notes { start: false })));
        // with the shortcut it's text: "Take notes." may well be part of a message
        assert_eq!(dictated("Take notes."), ("Take notes.".into(), None));
    }

    #[test]
    fn the_new_commands_in_bangla() {
        assert_eq!(run("নতুন ট্যাব", Heard::Awake), did(Action::NewTab));
        assert_eq!(run("নতুন ট্যাব খোলো।", Heard::Awake), did(Action::NewTab), "no app called নতুন ট্যাব");
        assert_eq!(run("ট্যাব বন্ধ করো।", Heard::Awake), did(Action::CloseTab));
        assert_eq!(run("পরের ট্যাব", Heard::Awake), did(Action::NextTab));
        assert_eq!(run("রিলোড করো", Heard::Awake), did(Action::Reload));
        assert_eq!(run("ভলিউম বাড়াও", Heard::Awake), did(Action::VolumeUp));
        assert_eq!(run("পরের গান", Heard::Awake), did(Action::NextTrack));
        assert_eq!(run("স্ক্রিনশট নাও।", Heard::Awake), did(Action::Screenshot));
        assert_eq!(run("পরের গানটা দারুণ ছিল।", Heard::Awake), Route::Unrecognised);
    }

    #[test]
    fn the_computers_commands_are_done_only_after_the_wake_word() {
        let done = |action| (String::new(), Some(Command::Do(action)));
        assert_eq!(asked("Open a new tab."), done(Action::NewTab));
        assert_eq!(asked("Take a screenshot."), done(Action::Screenshot));
        assert_eq!(asked("Set the volume to 50."), done(Action::Volume(50)));
        assert_eq!(asked("Skip this song."), done(Action::NextTrack));
        assert_eq!(asked("Mute."), done(Action::Mute(true)));
        assert_eq!(asked("Unmute."), done(Action::Mute(false)));
        // with the shortcut these are text: they'd record, send, or change the sound
        for said in ["Press enter.", "Volume 2", "Pause.", "Mute.", "Refresh.", "Take a screenshot.", "Lock screen"] {
            assert_eq!(dictated(said), (said.to_string(), None), "{said}");
        }
        // what the shortcut always did still works
        assert_eq!(dictated("Undo."), (String::new(), Some(Command::Edit(Edit::Undo))));
        assert_eq!(
            asked("Press command shift t."),
            done(Action::Press(Chord { shift: true, command: true, ..Chord::key(Key::Char('t')) }))
        );
    }

    #[test]
    fn the_new_commands_said_in_a_sentence_are_text() {
        for s in [
            "I'll take a screenshot later and send it to you.",
            "The next song on the album was great.",
            "Can you take a screenshot?",
            "Open a new tab in Chrome and search.",
            "Press the button.",
            "Volume 2 is out.",
            "Turn it up, it's my favourite song.",
            "Let's start notes at ten.",
            "Don't lock the screen.",
            "Type next tab.",
        ] {
            let typed = if s == "Type next tab." { "next tab.".to_string() } else { s.to_string() };
            assert_eq!(dictated(s), (typed, None), "{s}");
        }
    }

    #[test]
    fn the_new_commands_need_the_wake_word() {
        for s in [
            "Next tab.",
            "Take a screenshot.",
            "Lock screen.",
            "Volume 50.",
            "Press command c.",
            "Start notes.",
            "Mute.",
        ] {
            assert_eq!(run(s, Heard::Waiting), Route::Ignored, "{s}");
        }
    }

    #[test]
    fn a_hindi_dictation_can_end_by_sending() {
        let sent = |s: &str| (s.to_string(), Some(Command::Send));
        let kept = |s: &str| (s.to_string(), None);
        assert_eq!(dictated("भेज दो"), sent(""));
        assert_eq!(dictated("ठीक है मिलते हैं। भेज दो।"), sent("ठीक है मिलते हैं।"));
        // with no punctuation, as the Hindi model writes it: only the borrowed "send it" sends
        assert_eq!(dictated("मैं थोड़ी देर में आ रहा हूँ सेंड इट"), sent("मैं थोड़ी देर में आ रहा हूँ"));
        assert_eq!(dictated("मैं थोड़ी देर में आ रहा हूँ सेन्ड इट"), sent("मैं थोड़ी देर में आ रहा हूँ"));
        assert_eq!(dictated("उसे पैसे भेज दो"), kept("उसे पैसे भेज दो"), "send him the money");
        assert_eq!(dictated("वो सेंड इट"), kept("वो सेंड इट"), "too short to be a message");
        assert_eq!(dictated("मेल फिर से रिसेंड इट"), kept("मेल फिर से रिसेंड इट"), "part of a word");
        assert_eq!(dictated("कल भेज दूँगा"), kept("कल भेज दूँगा"));
    }

    #[test]
    fn the_same_three_in_hindi() {
        assert_eq!(run("लिखो मैं आ रहा हूँ", Heard::Waiting), typed("मैं आ रहा हूँ"));
        assert_eq!(run("टाइप करो मैं आ रहा हूँ।", Heard::Waiting), typed("मैं आ रहा हूँ।"));
        assert_eq!(run("भेज दीजिए", Heard::Waiting), Route::SendIt);
        assert_eq!(run("सेंड इट", Heard::Waiting), Route::SendIt);
        assert_eq!(run("स्लैक खोलो", Heard::Waiting), open("Slack"));
        assert_eq!(run("क्रोम ओपन करो", Heard::Waiting), open("Google Chrome"));
        assert_eq!(run("Slack खोलो", Heard::Waiting), open("Slack"));
        for s in ["खिड़की खोलो", "मैं कल भेजूँगा", "नई लाइन", "अनडू", "टाइप करो"]
        {
            assert_eq!(run(s, Heard::Waiting), Route::Ignored, "{s}");
        }
    }

    #[test]
    fn the_wake_word_unlocks_hindi_commands() {
        assert_eq!(run("नई लाइन", Heard::Awake), Route::Edit(Edit::NewLine));
        assert_eq!(run("अनडू करो", Heard::Awake), Route::Edit(Edit::Undo));
        assert_eq!(run("सब मिटा दो।", Heard::Awake), Route::Edit(Edit::StartOver));
        assert_eq!(run("आखिरी शब्द मिटा दो", Heard::Awake), Route::Edit(Edit::DeleteLastWord));
        assert_eq!(run("कॉपी करो", Heard::Awake), Route::Edit(Edit::Copy));
        assert_eq!(run("नया टैब", Heard::Awake), did(Action::NewTab));
        assert_eq!(run("नया टैब खोलो", Heard::Awake), did(Action::NewTab), "no app called नया टैब");
        assert_eq!(run("टैब बंद करो", Heard::Awake), did(Action::CloseTab));
        assert_eq!(run("नीचे स्क्रॉल करो", Heard::Awake), did(Action::ScrollDown));
        // with the nukta, and without, as people and the model write it
        assert_eq!(run("आवाज़ बढ़ाओ", Heard::Awake), did(Action::VolumeUp));
        assert_eq!(run("आवाज बढाओ", Heard::Awake), did(Action::VolumeUp));
        assert_eq!(run("अगला गाना", Heard::Awake), did(Action::NextTrack));
        assert_eq!(run("स्क्रीन शॉट लो", Heard::Awake), did(Action::Screenshot));
        assert_eq!(run("स्क्रीन लॉक करो", Heard::Awake), did(Action::LockScreen));
        assert_eq!(run("नोट्स लेना शुरू करो", Heard::Awake), Route::Notes { start: true });
        assert_eq!(run("अगला गाना बहुत अच्छा था", Heard::Awake), Route::Unrecognised);
    }

    #[test]
    fn commands_with_english_words_count_in_either_letters() {
        for (said, action) in [
            ("Screen lock करो.", Action::LockScreen),
            ("screen लॉक करो", Action::LockScreen),
            ("Screenshot लो.", Action::Screenshot),
            ("नया tab खोलो.", Action::NewTab),
            ("tab টা বন্ধ করো।", Action::CloseTab),
            ("নতুন tab খোলো।", Action::NewTab),
            ("Volume कम करो.", Action::VolumeDown),
        ] {
            assert_eq!(asked(said), (String::new(), Some(Command::Do(action))), "{said}");
        }
        let edit = |edit| (String::new(), Some(Command::Edit(edit)));
        assert_eq!(dictated("Undo करो."), edit(Edit::Undo));
        assert_eq!(dictated("undo করো"), edit(Edit::Undo));
        assert_eq!(dictated("नई line."), edit(Edit::NewLine));
        assert_eq!(dictated("Slack open करो."), (String::new(), Some(Command::Open("Slack".into()))));
        let sent = |s: &str| (s.to_string(), Some(Command::Send));
        assert_eq!(dictated("मैं थोड़ी देर में आ रहा हूँ send it."), sent("मैं थोड़ी देर में आ रहा हूँ"));
        assert_eq!(dictated("আমি একটু পরে আসছি send ইট"), sent("আমি একটু পরে আসছি"));
        assert_eq!(dictated("can you please send it"), ("can you please send it".into(), None), "English is text");
        // every phrase still works once its English words are back in English
        for (language, phrases) in [(Language::Bangla, &BANGLA), (Language::Hindi, &HINDI)] {
            let all = (phrases.edits.iter().flat_map(|(_, said)| said.iter()))
                .chain(phrases.actions.iter().flat_map(|(_, said)| said.iter()))
                .chain(phrases.send.iter().chain(phrases.start_notes).chain(phrases.stop_notes));
            for phrase in all {
                let written = crate::spelled_english::in_english(phrase);
                let does = |text: &str| request(text, &[language], &AppCatalog::default(), true);
                assert_eq!(does(&written), does(phrase), "{phrase}, written {written}");
                assert!(does(phrase).1.is_some(), "{phrase}");
            }
        }
    }

    #[test]
    fn a_dictation_that_is_only_a_hindi_command_types_nothing() {
        assert_eq!(dictated("नई लाइन"), (String::new(), Some(Command::Edit(Edit::NewLine))));
        assert_eq!(dictated("स्लैक खोलो"), (String::new(), Some(Command::Open("Slack".into()))));
        assert_eq!(asked("गाना रोको"), (String::new(), Some(Command::Do(Action::PlayPause))));
        assert_eq!(dictated("गाना रोको"), ("गाना रोको".into(), None));
        assert_eq!(dictated("लिखो नई लाइन"), ("नई लाइन".into(), None), "लिखो says it's text");
        assert_eq!(dictated("दरवाज़ा खोलो"), ("दरवाज़ा खोलो".into(), None), "no such app: it's text");
    }

    #[test]
    fn no_phrase_means_two_things() {
        for phrases in [&ENGLISH, &BANGLA, &HINDI] {
            let mut all: Vec<String> = (phrases.send.iter().chain(phrases.type_prefix))
                .chain(phrases.edits.iter().flat_map(|(_, said)| said.iter()))
                .chain(phrases.actions.iter().flat_map(|(_, said)| said.iter()))
                .chain(phrases.start_notes.iter().chain(phrases.stop_notes))
                .map(|p| match_key(p))
                .collect();
            let count = all.len();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), count);
        }
    }
}
