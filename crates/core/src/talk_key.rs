// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Which key is held to talk: one of those suggested, or their own, one key or several together. What can't be held to
//! talk is refused with the reason, since it types, or other apps use it.

use std::sync::Mutex;

pub const CTRL: u8 = 1;
/// ⌥ on a Mac.
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
/// ⌘ on a Mac, the Windows key on Windows.
pub const SUPER: u8 = 8;

const WINDOWS: bool = cfg!(windows);

/// Fn by default; the right-hand ⌥ and ⌘ for anyone whose other apps also use Fn, or who uses 🌐 for macOS's own things.
/// The left-hand ones stay as they were, for shortcuts. Windows never sees Fn: there the first three are the right Ctrl,
/// the right Alt and F9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkKey {
    Fn,
    RightOption,
    RightCommand,
    /// Of a Mac's larger keyboards.
    RightControl,
    Own(Own),
}

/// Keys of their own choosing: any of Ctrl, Alt, Shift and ⌘ or Windows, on either side, and at most one other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Own {
    pub held: u8,
    /// Its place in [`KEYS`].
    key: Option<u8>,
}

/// A key's name, its number on a Mac and on Windows (none where there's no such key), and whether it types nothing and
/// moves nothing, so that it can be held by itself.
type Named = (&'static str, Option<u16>, Option<u16>, bool);

const fn types(name: &'static str, mac: u16, windows: u16) -> Named {
    (name, Some(mac), Some(windows), false)
}

const fn alone(name: &'static str, mac: u16, windows: u16) -> Named {
    (name, Some(mac), Some(windows), true)
}

#[rustfmt::skip]
const KEYS: &[Named] = &[
    types("A", 0x00, 0x41), types("B", 0x0B, 0x42), types("C", 0x08, 0x43), types("D", 0x02, 0x44),
    types("E", 0x0E, 0x45), types("F", 0x03, 0x46), types("G", 0x05, 0x47), types("H", 0x04, 0x48),
    types("I", 0x22, 0x49), types("J", 0x26, 0x4A), types("K", 0x28, 0x4B), types("L", 0x25, 0x4C),
    types("M", 0x2E, 0x4D), types("N", 0x2D, 0x4E), types("O", 0x1F, 0x4F), types("P", 0x23, 0x50),
    types("Q", 0x0C, 0x51), types("R", 0x0F, 0x52), types("S", 0x01, 0x53), types("T", 0x11, 0x54),
    types("U", 0x20, 0x55), types("V", 0x09, 0x56), types("W", 0x0D, 0x57), types("X", 0x07, 0x58),
    types("Y", 0x10, 0x59), types("Z", 0x06, 0x5A),
    types("0", 0x1D, 0x30), types("1", 0x12, 0x31), types("2", 0x13, 0x32), types("3", 0x14, 0x33),
    types("4", 0x15, 0x34), types("5", 0x17, 0x35), types("6", 0x16, 0x36), types("7", 0x1A, 0x37),
    types("8", 0x1C, 0x38), types("9", 0x19, 0x39),
    types("-", 0x1B, 0xBD), types("=", 0x18, 0xBB), types("[", 0x21, 0xDB), types("]", 0x1E, 0xDD),
    types("\\", 0x2A, 0xDC), types(";", 0x29, 0xBA), types("'", 0x27, 0xDE), types(",", 0x2B, 0xBC),
    types(".", 0x2F, 0xBE), types("/", 0x2C, 0xBF), types("`", 0x32, 0xC0),
    types("Left", 0x7B, 0x25), types("Right", 0x7C, 0x27), types("Up", 0x7E, 0x26), types("Down", 0x7D, 0x28),
    types("Home", 0x73, 0x24), types("End", 0x77, 0x23), types("Page Up", 0x74, 0x21), types("Page Down", 0x79, 0x22),
    types("Delete", 0x75, 0x2E),
    alone("F1", 0x7A, 0x70), alone("F2", 0x78, 0x71), alone("F3", 0x63, 0x72), alone("F4", 0x76, 0x73),
    alone("F5", 0x60, 0x74), alone("F6", 0x61, 0x75), alone("F7", 0x62, 0x76), alone("F8", 0x64, 0x77),
    alone("F9", 0x65, 0x78), alone("F10", 0x6D, 0x79), alone("F11", 0x67, 0x7A), alone("F12", 0x6F, 0x7B),
    alone("F13", 0x69, 0x7C), alone("F14", 0x6B, 0x7D), alone("F15", 0x71, 0x7E), alone("F16", 0x6A, 0x7F),
    alone("F17", 0x40, 0x80), alone("F18", 0x4F, 0x81), alone("F19", 0x50, 0x82), alone("F20", 0x5A, 0x83),
    ("Insert", None, Some(0x2D), true), ("Pause", None, Some(0x13), true), ("Scroll Lock", None, Some(0x91), true),
    ("Menu", None, Some(0x5D), true),
];

/// In the order they're shown and written: their bit, the word for the file and Windows, and a Mac's sign.
const HELD: [(u8, &str, &str); 4] =
    [(CTRL, "Ctrl", "⌃"), (ALT, "Alt", "⌥"), (SHIFT, "Shift", "⇧"), (SUPER, "Win", "⌘")];

impl Own {
    /// The number of its ordinary key on this computer, if it has one.
    pub fn code(self) -> Option<u16> {
        let (_, mac, windows, _) = KEYS.get(usize::from(self.key?))?;
        if WINDOWS { *windows } else { *mac }
    }

    fn parts(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let held = HELD.into_iter().filter(move |(bit, ..)| self.held & bit != 0).map(|(_, word, sign)| (word, sign));
        held.chain(self.key.and_then(|key| KEYS.get(usize::from(key))).map(|(name, ..)| (*name, *name)))
    }

    fn name(self, windows: bool) -> String {
        if windows {
            return self.parts().map(|(word, _)| word).collect::<Vec<_>>().join("+");
        }
        self.parts().map(|(_, sign)| sign).collect()
    }

    fn word(self) -> String {
        self.parts().map(|(word, _)| word.to_lowercase()).collect::<Vec<_>>().join("+")
    }

    fn from_word(word: &str) -> Option<Self> {
        let mut own = Self { held: 0, key: None };
        for part in word.split('+').map(str::trim) {
            if let Some((bit, ..)) = HELD.iter().find(|(_, word, _)| word.eq_ignore_ascii_case(part)) {
                own.held |= bit;
            } else if own.key.is_none() {
                own.key = Some(KEYS.iter().position(|(name, ..)| name.eq_ignore_ascii_case(part))? as u8);
            } else {
                return None;
            }
        }
        Some(own)
    }

    /// Why this can't be held to talk, if it can't.
    fn refused(self, windows: bool) -> Option<String> {
        let few = self.held.count_ones();
        let (key, by_itself) = match self.key.and_then(|key| KEYS.get(usize::from(key))) {
            None if few < 2 => return Some("Add one more key to that".into()),
            // the right Alt is Ctrl+Alt on many keyboards, and the other two change the keyboard's language
            None if windows && [CTRL | ALT, ALT | SHIFT, CTRL | SHIFT].contains(&self.held) => {
                return Some(format!("Windows uses {} itself. Try Ctrl+Win", self.name(windows)));
            }
            None => return None,
            Some((key, .., by_itself)) => (*key, *by_itself),
        };
        if windows && self.held & SUPER != 0 {
            return Some("Windows keeps those for itself. Try Ctrl+Win, just the two".into());
        }
        if windows && (self.held == ALT && key == "F4" || self.held == CTRL | ALT && key == "Delete") {
            return Some(format!("Windows uses {} itself. Try another", self.name(windows)));
        }
        match few {
            _ if by_itself => None,
            0 => Some(format!(
                "{key} is for typing. Hold two of {} with it",
                if windows { "Ctrl, Alt and Shift" } else { "⌃, ⌥, ⇧ and ⌘" }
            )),
            1 => Some(format!("Other apps use {}. Hold one more key with it", self.name(windows))),
            _ => None,
        }
    }
}

/// Names made up of several are made once each, and there are only as many as they choose.
fn kept(name: String) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let Ok(mut names) = NAMES.lock() else { return "" };
    if let Some(known) = names.iter().find(|known| **known == name) {
        return known;
    }
    names.push(Box::leak(name.into_boxed_str()));
    names[names.len() - 1]
}

/// What the Copilot key presses: F23.
const COPILOT: u16 = 0x86;

const CTRL_WIN: TalkKey = TalkKey::Own(Own { held: CTRL | SUPER, key: None });

/// What's used before anyone chooses. Many laptops have no right Ctrl, and Windows can't say so: there it's Ctrl+Win.
impl Default for TalkKey {
    fn default() -> Self {
        if WINDOWS { CTRL_WIN } else { Self::Fn }
    }
}

impl TalkKey {
    /// The ones to choose from without pressing any, on Windows the suggested one first. There the right Ctrl is only
    /// among them once it's been pressed, which is all that says there is one, and the right Alt only where it types
    /// nothing.
    pub fn suggested(right_ctrl_heard: bool, right_alt_types: bool) -> Vec<TalkKey> {
        Self::suggested_on(WINDOWS, right_ctrl_heard, right_alt_types)
    }

    fn suggested_on(windows: bool, right_ctrl_heard: bool, right_alt_types: bool) -> Vec<TalkKey> {
        if !windows {
            return vec![Self::Fn, Self::RightOption, Self::RightCommand];
        }
        let others = [(Self::Fn, right_ctrl_heard), (Self::RightOption, !right_alt_types)];
        [CTRL_WIN].into_iter().chain(others.into_iter().filter(|(_, there)| *there).map(|(key, _)| key)).collect()
    }

    const FIXED: [TalkKey; 4] = [TalkKey::Fn, TalkKey::RightOption, TalkKey::RightCommand, TalkKey::RightControl];

    /// As it's shown: "Fn", "Right ⌥", "⌃⌥D"; "Right Ctrl", "Ctrl+Win".
    pub fn name(self) -> &'static str {
        match self {
            Self::Fn if WINDOWS => "Right Ctrl",
            Self::RightOption if WINDOWS => "Right Alt",
            Self::RightCommand if WINDOWS => "F9",
            Self::Fn => "Fn",
            Self::RightOption => "Right ⌥",
            Self::RightCommand => "Right ⌘",
            Self::RightControl => "Right ⌃",
            Self::Own(own) => kept(own.name(WINDOWS)),
        }
    }

    /// With Space, which keeps listening after it comes up.
    pub fn hands_free(self) -> &'static str {
        kept(format!("{}+Space", self.name()))
    }

    /// As it's written in the settings file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Fn => "fn",
            Self::RightOption => "right option",
            Self::RightCommand => "right command",
            Self::RightControl => "right control",
            Self::Own(own) => kept(own.word()),
        }
    }

    pub fn from_word(word: &str) -> Option<TalkKey> {
        let word = word.trim();
        if let Some(key) = Self::FIXED.into_iter().find(|key| key.word() == word) {
            return Some(key);
        }
        // not one that was typed into the file and can't work
        Own::from_word(word).filter(|own| own.refused(WINDOWS).is_none()).map(Self::Own)
    }

    /// As one number, never 0, and back.
    pub fn to_bits(self) -> u32 {
        match self {
            Self::Own(own) => 0x1_0000 | u32::from(own.held) << 8 | own.key.map_or(0, |key| u32::from(key) + 1),
            fixed => Self::FIXED.iter().position(|key| *key == fixed).unwrap_or(0) as u32 + 1,
        }
    }

    pub fn from_bits(bits: u32) -> TalkKey {
        if bits & 0x1_0000 != 0 {
            return Self::Own(Own { held: (bits >> 8) as u8, key: ((bits & 0xFF) as u8).checked_sub(1) });
        }
        Self::FIXED.get((bits as usize).wrapping_sub(1)).copied().unwrap_or_default()
    }
}

/// Tells when all of their own keys are down, from each key as it's pressed.
#[derive(Debug, Default)]
pub struct Together {
    down: bool,
    /// The ordinary one is still down, and kept from the app in front until it comes up.
    kept: bool,
}

impl Together {
    pub const NEW: Self = Self { down: false, kept: false };

    pub fn is_down(&self) -> bool {
        self.down
    }

    /// `held` are down now, of Ctrl, Alt, Shift and ⌘ or Windows. Says so when that made theirs go down or come up.
    pub fn held(&mut self, own: Own, held: u8) -> Option<bool> {
        let all = held & own.held == own.held;
        let down = if own.key.is_none() { all } else { self.down && all };
        (std::mem::replace(&mut self.down, down) != down).then_some(down)
    }

    /// Their ordinary key went down, which it says again while it's held, or came up. Also whether to keep it from the
    /// app in front.
    pub fn key(&mut self, own: Own, held: u8, down: bool) -> (Option<bool>, bool) {
        match (down, self.kept) {
            (true, true) => (None, true),
            (true, false) if held == own.held => {
                (self.down, self.kept) = (true, true);
                (Some(true), true)
            }
            (false, true) => {
                self.kept = false;
                (std::mem::take(&mut self.down).then_some(false), true)
            }
            _ => (None, false),
        }
    }
}

/// A key pressed while they choose their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// One of [`CTRL`] and the others, on this side.
    Held { which: u8, right: bool, down: bool },
    /// Fn, on a Mac.
    Fn { down: bool },
    /// Any other went down, by its number on this computer.
    Key(u16),
}

/// Makes a talk key of what they press: with an ordinary key at once, else when all of them have come up.
#[derive(Debug, Default)]
pub struct Recorder {
    /// Down now, the right-hand ones four bits up, and every one since the first went down.
    now: u8,
    all: u8,
    /// Answered already: nothing more until all have come up.
    answered: bool,
    /// Fn is down.
    with_fn: bool,
}

impl Recorder {
    /// The key, or why it can't be one, once that's known.
    pub fn press(&mut self, pressed: Pressed) -> Option<Result<TalkKey, String>> {
        self.press_on(pressed, WINDOWS)
    }

    fn press_on(&mut self, pressed: Pressed, windows: bool) -> Option<Result<TalkKey, String>> {
        match pressed {
            Pressed::Held { which, right, down } => {
                let bit = if right { which << 4 } else { which };
                self.now = if down { self.now | bit } else { self.now & !bit };
                self.all |= self.now;
                if self.now != 0 {
                    return None;
                }
                let all = std::mem::take(&mut self.all);
                (!std::mem::take(&mut self.answered) && all != 0).then(|| held_only(all, windows))
            }
            Pressed::Fn { down } => {
                self.with_fn = down;
                // with others it only made them what they are, like F5
                let alone = !down && self.now == 0 && self.all == 0 && !self.answered;
                if !down && self.now == 0 {
                    self.answered = false;
                }
                alone.then_some(Ok(TalkKey::Fn))
            }
            Pressed::Key(code) => {
                self.answered = self.now != 0 || self.with_fn;
                let key = KEYS.iter().position(|(_, mac, win, _)| (if windows { *win } else { *mac }) == Some(code));
                // the Copilot key presses Windows and Shift too
                if windows && code == COPILOT {
                    let why = "That’s the Copilot key. Windows 11 may let you make it a right Ctrl, in its Settings";
                    return Some(Err(why.into()));
                }
                let Some(key) = key else {
                    return Some(Err("That one can’t be held to talk. Try another".into()));
                };
                let own = Own { held: (self.now | self.now >> 4) & 0xF, key: Some(key as u8) };
                Some(match own.refused(windows) {
                    Some(why) => Err(why),
                    None if windows && own.held == 0 && KEYS[key].0 == "F9" => Ok(TalkKey::RightCommand),
                    None => Ok(TalkKey::Own(own)),
                })
            }
        }
    }
}

/// Only Ctrl, Alt, Shift and ⌘ or Windows were pressed: several, or one, which has to be a right-hand one.
fn held_only(all: u8, windows: bool) -> Result<TalkKey, String> {
    const RIGHT_CTRL: u8 = CTRL << 4;
    const RIGHT_ALT: u8 = ALT << 4;
    const RIGHT_SUPER: u8 = SUPER << 4;
    // where the right Alt is AltGr, Windows presses the left Ctrl with it
    const ALT_GR: u8 = RIGHT_ALT | CTRL;
    let held = (all | all >> 4) & 0xF;
    match all {
        RIGHT_CTRL if windows => Ok(TalkKey::Fn),
        RIGHT_CTRL => Ok(TalkKey::RightControl),
        RIGHT_ALT => Ok(TalkKey::RightOption),
        ALT_GR if windows => Ok(TalkKey::RightOption),
        RIGHT_SUPER if !windows => Ok(TalkKey::RightCommand),
        _ if held == SHIFT => Err("Shift is for capitals. Hold another key with it".into()),
        _ if held == SUPER && windows => Err("That one opens Start. Hold Ctrl with it".into()),
        _ if held.count_ones() == 1 => {
            let name = HELD.iter().find(|(bit, ..)| *bit == held).map_or("", |h| if windows { h.1 } else { h.2 });
            Err(format!("The left {name} is in most shortcuts. Try the right one, or hold another key with it"))
        }
        _ => {
            let own = Own { held, key: None };
            own.refused(windows).map_or(Ok(TalkKey::Own(own)), Err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(word: &str) -> Own {
        Own::from_word(word).unwrap()
    }

    fn held(which: u8, right: bool, down: bool) -> Pressed {
        Pressed::Held { which, right, down }
    }

    fn code(name: &str, windows: bool) -> Pressed {
        let key = KEYS.iter().find(|key| key.0 == name).unwrap();
        Pressed::Key(if windows { key.2 } else { key.1 }.unwrap())
    }

    /// What's made of these, the last answer.
    fn made(windows: bool, pressed: &[Pressed]) -> Option<Result<TalkKey, String>> {
        let mut recorder = Recorder::default();
        pressed.iter().filter_map(|pressed| recorder.press_on(*pressed, windows)).last()
    }

    #[test]
    fn every_key_is_there_once_and_comes_back_from_the_file_and_the_number() {
        for of in [|key: &Named| key.1, |key: &Named| key.2] {
            let mut codes: Vec<u16> = KEYS.iter().filter_map(of).collect();
            let many = codes.len();
            codes.sort_unstable();
            codes.dedup();
            assert_eq!(codes.len(), many);
        }
        assert!(KEYS.len() < 255);
        let words = ["fn", "right option", "right command", "right control", "ctrl+alt+d", "shift+win+page up", "f13"];
        for word in words.into_iter().chain((!WINDOWS).then_some("ctrl+alt+=")) {
            if WINDOWS && word.contains("win") {
                continue;
            }
            let key = TalkKey::from_word(word).unwrap_or_else(|| panic!("{word}"));
            assert_eq!(key.word(), word);
            assert_eq!(TalkKey::from_bits(key.to_bits()), key);
        }
        assert_eq!(TalkKey::from_bits(0), TalkKey::default());
        for bad in ["", "d", "ctrl", "ctrl+c", "ctrl+alt+d+e", "ctrl+alt+wat", "space"] {
            assert_eq!(TalkKey::from_word(bad), None, "{bad}");
        }
    }

    #[test]
    fn they_are_shown_as_each_computer_writes_them() {
        assert_eq!(own("ctrl+alt+d").name(false), "⌃⌥D");
        assert_eq!(own("ctrl+alt+d").name(true), "Ctrl+Alt+D");
        assert_eq!(own("win+ctrl").name(true), "Ctrl+Win");
        let key = TalkKey::Own(own("ctrl+shift+f5"));
        assert_eq!(key.name(), key.name());
        assert!(key.hands_free().ends_with("F5+Space"));
    }

    #[test]
    fn windows_suggests_no_key_it_has_not_heard() {
        let on = |ctrl, alt_types| TalkKey::suggested_on(true, ctrl, alt_types);
        assert_eq!(on(false, true), [CTRL_WIN]);
        assert_eq!(on(false, false), [CTRL_WIN, TalkKey::RightOption]);
        assert_eq!(on(true, false), [CTRL_WIN, TalkKey::Fn, TalkKey::RightOption]);
        let mac = [TalkKey::Fn, TalkKey::RightOption, TalkKey::RightCommand];
        assert_eq!(TalkKey::suggested_on(false, true, true), mac, "a Mac's stay as they were");
        let copilot = [held(SUPER, false, true), held(SHIFT, false, true), Pressed::Key(COPILOT)];
        assert!(made(true, &copilot).unwrap().unwrap_err().contains("Copilot"));
    }

    #[test]
    fn a_key_is_made_of_what_they_press() {
        let two =
            |a: u8, b: u8| [held(a, false, true), held(b, false, true), held(b, false, false), held(a, false, false)];
        assert_eq!(made(true, &two(CTRL, SUPER)), Some(Ok(CTRL_WIN)));
        assert_eq!(made(false, &two(CTRL, ALT)), Some(Ok(TalkKey::Own(own("ctrl+alt")))));
        let with_key = [held(CTRL, false, true), held(SHIFT, true, true), code("D", true)];
        assert_eq!(made(true, &with_key), Some(Ok(TalkKey::Own(own("ctrl+shift+d")))), "either side, at once");
        assert_eq!(made(true, &[code("F9", true)]), Some(Ok(TalkKey::RightCommand)), "the one that's suggested");
        assert_eq!(made(false, &[code("F13", false)]), Some(Ok(TalkKey::Own(own("f13")))));
        let alone = |which, right| [held(which, right, true), held(which, right, false)];
        assert_eq!(made(true, &alone(CTRL, true)), Some(Ok(TalkKey::Fn)));
        assert_eq!(made(false, &alone(CTRL, true)), Some(Ok(TalkKey::RightControl)));
        assert_eq!(made(false, &alone(SUPER, true)), Some(Ok(TalkKey::RightCommand)));
        assert_eq!(made(false, &[Pressed::Fn { down: true }, Pressed::Fn { down: false }]), Some(Ok(TalkKey::Fn)));
        let alt_gr = [held(CTRL, false, true), held(ALT, true, true), held(ALT, true, false), held(CTRL, false, false)];
        assert_eq!(made(true, &alt_gr), Some(Ok(TalkKey::RightOption)));
    }

    #[test]
    fn what_types_or_is_anothers_is_refused_with_the_reason() {
        let why = |windows, pressed: &[Pressed]| made(windows, pressed).unwrap().unwrap_err();
        assert!(why(false, &[code("D", false)]).contains("typing"));
        assert!(why(false, &[held(SUPER, false, true), code("C", false)]).contains("Other apps use ⌘C"));
        assert!(why(true, &[held(CTRL, false, true), code("C", true)]).contains("Ctrl+C"));
        assert!(why(true, &[held(SHIFT, false, true), held(SHIFT, false, false)]).contains("capitals"));
        assert!(why(true, &[held(SUPER, false, true), held(SUPER, false, false)]).contains("Start"));
        assert!(why(false, &[held(CTRL, false, true), held(CTRL, false, false)]).contains("left ⌃"));
        assert!(why(true, &[held(SUPER, false, true), held(CTRL, false, true), code("D", true)]).contains("Windows"));
        assert!(why(true, &[held(ALT, false, true), code("F4", true)]).contains("Alt+F4"));
        let language =
            [held(ALT, false, true), held(SHIFT, false, true), held(SHIFT, false, false), held(ALT, false, false)];
        assert!(why(true, &language).contains("Alt+Shift"));
        assert!(why(false, &[Pressed::Key(0x31)]).contains("can’t be held"), "Space");
        let home = [Pressed::Fn { down: true }, code("Home", false), Pressed::Fn { down: false }];
        assert!(made(false, &home).unwrap().is_err(), "Fn+Left isn't Fn");
        // after a refusal the keys still down make nothing as they come up, and the next try counts
        let mut recorder = Recorder::default();
        recorder.press_on(held(SUPER, true, true), false);
        assert!(recorder.press_on(code("C", false), false).unwrap().is_err());
        assert_eq!(recorder.press_on(held(SUPER, true, false), false), None);
        recorder.press_on(held(SUPER, true, true), false);
        assert_eq!(recorder.press_on(held(SUPER, true, false), false), Some(Ok(TalkKey::RightCommand)));
    }

    #[test]
    fn several_are_down_only_together() {
        let (mut keys, two) = (Together::NEW, own("ctrl+win"));
        assert_eq!(keys.held(two, CTRL), None);
        assert_eq!(keys.held(two, CTRL | SUPER), Some(true));
        assert_eq!(keys.held(two, CTRL | SUPER | SHIFT), None);
        assert_eq!(keys.held(two, SUPER), Some(false), "either coming up ends it");
        assert_eq!(keys.held(two, 0), None);

        let (mut keys, three) = (Together::NEW, own("ctrl+alt+d"));
        assert_eq!(keys.held(three, CTRL | ALT), None);
        assert_eq!(keys.key(three, CTRL, true), (None, false), "Ctrl+D is the app's");
        assert_eq!(keys.key(three, CTRL | ALT | SHIFT, true), (None, false), "and so is one with Shift too");
        assert_eq!(keys.key(three, CTRL | ALT, true), (Some(true), true));
        assert_eq!(keys.key(three, CTRL | ALT, true), (None, true), "a repeat");
        assert_eq!(keys.held(three, ALT), Some(false));
        assert_eq!(keys.key(three, ALT, true), (None, true), "still kept from the app, or it would type");
        assert_eq!(keys.key(three, 0, false), (None, true));
        assert_eq!(keys.key(three, 0, false), (None, false));
        assert!(!keys.is_down());
    }
}
