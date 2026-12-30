//! Holding one key to talk, when that key is also half of other shortcuts (Fn on a Mac). Space with it keeps listening
//! after the key comes up (hands-free), until it's pressed again.

use crate::{Millis, session::HOLD_MS};

/// Down alone this long before anything starts, so a quick Fn+Delete never opens the microphone.
const ALONE_MS: Millis = 100;
/// Another key this soon means a shortcut, not talking. Later, a brushed key doesn't throw the words away.
const SHORTCUT_MS: Millis = 1_000;

/// Which key is held to talk. Fn by default; the right-hand ⌥ and ⌘ for anyone whose other apps also use Fn, or who
/// uses 🌐 for macOS's own things. The left-hand ones stay as they were, for shortcuts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TalkKey {
    #[default]
    Fn,
    RightOption,
    RightCommand,
}

impl TalkKey {
    pub const ALL: [TalkKey; 3] = [TalkKey::Fn, TalkKey::RightOption, TalkKey::RightCommand];

    /// As it's shown: "Fn", "Right ⌥", "Right ⌘".
    pub fn name(self) -> &'static str {
        match self {
            Self::Fn if cfg!(windows) => "Right Ctrl",
            Self::RightOption if cfg!(windows) => "Right Alt",
            Self::RightCommand if cfg!(windows) => "F9",
            Self::Fn => "Fn",
            Self::RightOption => "Right ⌥",
            Self::RightCommand => "Right ⌘",
        }
    }

    /// With Space, which keeps listening after it comes up.
    pub fn hands_free(self) -> &'static str {
        match self {
            Self::Fn if cfg!(windows) => "Right Ctrl+Space",
            Self::RightOption if cfg!(windows) => "Right Alt+Space",
            Self::RightCommand if cfg!(windows) => "F9+Space",
            Self::Fn => "Fn+Space",
            Self::RightOption => "Right ⌥+Space",
            Self::RightCommand => "Right ⌘+Space",
        }
    }

    /// As it's written in the settings file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Fn => "fn",
            Self::RightOption => "right option",
            Self::RightCommand => "right command",
        }
    }

    pub fn from_word(word: &str) -> Option<TalkKey> {
        Self::ALL.into_iter().find(|key| key.word() == word.trim())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Start,
    Finish,
    /// It was a tap, or part of a shortcut: throw the sound away.
    Cancel,
    /// Hands-free ended by pressing the key again: finish however short it was.
    Stop,
    /// Hands-free ended with Return: finish, type it, and send it.
    Send,
    /// Escape, which twice throws a dictation away.
    Escape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Up,
    /// Down since then.
    Waiting(Millis),
    /// Since [`Hold::Start`], the same moment the session counts from.
    Talking(Millis),
    /// Hands-free since Space: listening without holding. `let_go` once the key has come up.
    Free { let_go: bool },
    /// Not for us; nothing until it comes up.
    Ignored,
}

/// What happened on the keyboard: no more than holding a key to talk needs to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The key itself went down, or came up.
    Talk(bool),
    Space,
    /// Return on its own while listening hands-free, kept from the app in front.
    Return,
    /// Any other ordinary key.
    Other,
    /// Shift, Control, Option or Command went down or came up.
    Modifier,
}

#[derive(Debug, Default)]
pub struct HoldKey {
    state: State,
    other_keys: Option<u32>,
    /// As last told by [`Self::hear`].
    down: bool,
    modifier: bool,
}

impl HoldKey {
    /// One thing that happened, in the order it did, and when. `modifier`: whether one is down now.
    pub fn hear(&mut self, key: Key, modifier: bool, at: Millis) -> Option<Hold> {
        self.modifier = modifier;
        if key == Key::Return {
            // also when hands-free began without the key, by the wake word
            self.state = if self.down { State::Ignored } else { State::Up };
            return Some(Hold::Send);
        }
        if let Key::Talk(down) = key {
            self.down = down;
        }
        let before = *self.other_keys.get_or_insert(0);
        let keys = if matches!(key, Key::Space | Key::Other) { before.wrapping_add(1) } else { before };
        self.update(self.down, modifier, key == Key::Space, keys, at)
    }

    /// Time went by. Call often between [`Self::hear`]s.
    pub fn wait(&mut self, now: Millis) -> Option<Hold> {
        let keys = *self.other_keys.get_or_insert(0);
        self.update(self.down, self.modifier, false, keys, now)
    }

    /// Whether the key is down, as last heard.
    pub fn is_down(&self) -> bool {
        self.down
    }

    /// For a keyboard that can only be looked at, not heard. Call often. `modifier` is whether Shift, Control, Option or Command is down: Fn+Option may be another app's key.
    /// `other_keys` counts every ordinary key press so far; only a change matters. `space` is whether the new press was
    /// Space.
    pub fn update(&mut self, down: bool, modifier: bool, space: bool, other_keys: u32, now: Millis) -> Option<Hold> {
        let pressed = self.other_keys.replace(other_keys).is_some_and(|before| before != other_keys);
        let space = space && pressed && !modifier;
        let other = pressed && !space || modifier;
        let (state, hold) = match self.state {
            // talking hands-free, the person may type and use shortcuts: only the key itself counts
            State::Free { let_go: false } => (State::Free { let_go: !down }, None),
            // arrows and Home/End also look like Fn on a Mac, but come with a key press of their own
            State::Free { let_go: true } if down && pressed && !space => (State::Free { let_go: false }, None),
            State::Free { let_go: true } if down => (State::Ignored, Some(Hold::Stop)),
            State::Free { let_go: true } => (self.state, None),
            State::Up | State::Waiting(_) if down && space => (State::Free { let_go: false }, Some(Hold::Start)),
            State::Talking(_) if down && space => (State::Free { let_go: false }, None),
            State::Up if down && other => (State::Ignored, None),
            State::Up if down => (State::Waiting(now), None),
            State::Waiting(_) if down && other => (State::Ignored, None),
            State::Waiting(at) if down && now.saturating_sub(at) >= ALONE_MS => {
                (State::Talking(now), Some(Hold::Start))
            }
            State::Talking(at) if other && now.saturating_sub(at) < SHORTCUT_MS => {
                (if down { State::Ignored } else { State::Up }, Some(Hold::Cancel))
            }
            State::Talking(at) if !down => {
                (State::Up, Some(if now.saturating_sub(at) < HOLD_MS { Hold::Cancel } else { Hold::Finish }))
            }
            state if down => (state, None),
            _ => (State::Up, None),
        };
        self.state = state;
        hold
    }

    /// Takes in key presses that were the app's own, like its paste.
    pub fn skip_keys(&mut self, other_keys: u32) {
        self.other_keys = Some(other_keys);
    }

    /// The dictation ended some other way (Escape, the time limit): hands-free is over, so the next press starts afresh.
    pub fn ended(&mut self) {
        if matches!(self.state, State::Free { .. }) {
            self.state = State::Ignored;
        }
    }

    /// Listening without the key held.
    pub fn is_hands_free(&self) -> bool {
        matches!(self.state, State::Free { .. })
    }

    pub fn is_up(&self) -> bool {
        self.state == State::Up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds (down, other keys so far, time) and collects what came out.
    fn play(steps: &[(bool, u32, Millis)]) -> Vec<Hold> {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        steps.iter().filter_map(|&(down, keys, now)| key.update(down, false, false, keys, now)).collect()
    }

    /// Feeds (Fn down, Space pressed, other keys so far, time).
    fn play_space(steps: &[(bool, bool, u32, Millis)]) -> Vec<Hold> {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        steps.iter().filter_map(|&(down, space, keys, now)| key.update(down, false, space, keys, now)).collect()
    }

    #[test]
    fn fn_space_keeps_listening_until_fn_again() {
        let steps = [(true, false, 0, 10), (true, true, 1, 40), (false, false, 1, 200), (false, false, 1, 9_000)];
        assert_eq!(play_space(&steps), [Hold::Start], "still listening after letting go");
        let stop = [(true, true, 1, 10), (false, false, 1, 100), (true, false, 1, 9_000), (false, false, 1, 9_100)];
        assert_eq!(play_space(&stop), [Hold::Start, Hold::Stop]);
        let again = [(true, true, 1, 10), (false, false, 1, 100), (true, true, 2, 300), (false, false, 2, 400)];
        assert_eq!(play_space(&again), [Hold::Start, Hold::Stop], "Fn+Space again stops it too, however soon");
    }

    #[test]
    fn hands_free_carries_on_through_typing_and_shortcuts() {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        assert_eq!(key.update(true, false, true, 1, 10), Some(Hold::Start));
        key.update(false, false, false, 1, 50);
        for (n, at) in (2..20).zip((100..).step_by(100)) {
            assert_eq!(key.update(false, n % 3 == 0, n % 2 == 0, n, at), None, "typing, spaces and ⌘Tab");
        }
        assert_eq!(key.update(true, false, false, 19, 5_000), Some(Hold::Stop), "Fn alone is no key press");
    }

    #[test]
    fn arrows_while_hands_free_go_on_listening() {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        assert_eq!(key.update(true, false, true, 1, 10), Some(Hold::Start));
        key.update(false, false, false, 1, 100);
        // an arrow held down: the flag that looks like Fn comes with the press, and stays while it repeats
        assert_eq!(key.update(true, false, false, 2, 1_000), None);
        assert_eq!(key.update(true, false, false, 2, 1_016), None);
        assert_eq!(key.update(true, false, false, 5, 1_600), None);
        assert_eq!(key.update(false, false, false, 5, 1_700), None);
        assert_eq!(key.update(true, false, false, 5, 3_000), Some(Hold::Stop), "Fn itself still stops it");
    }

    #[test]
    fn after_escape_the_next_press_starts_afresh() {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        assert_eq!(key.update(true, false, true, 1, 10), Some(Hold::Start));
        key.update(false, false, false, 1, 100);
        key.ended();
        key.update(false, false, false, 2, 2_000);
        assert_eq!(key.update(true, false, false, 2, 3_000), None);
        assert_eq!(key.update(true, false, false, 2, 3_200), Some(Hold::Start));
    }

    #[test]
    fn space_while_holding_goes_hands_free() {
        let steps = [(true, false, 0, 10), (true, false, 0, 120), (true, true, 1, 3_000), (false, false, 1, 3_200)];
        assert_eq!(play_space(&steps), [Hold::Start], "letting go doesn't finish it");
    }

    #[test]
    fn space_with_a_modifier_is_someone_elses() {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        assert_eq!(key.update(true, true, true, 1, 10), None);
        assert_eq!(key.update(false, false, false, 1, 100), None);
    }

    #[test]
    fn hold_talk_let_go() {
        let steps =
            [(true, 0, 10), (true, 0, 60), (true, 0, 120), (true, 0, 900), (false, 0, 2_000), (false, 0, 2_020)];
        assert_eq!(play(&steps), [Hold::Start, Hold::Finish]);
    }

    #[test]
    fn a_tap_leaves_nothing_on() {
        assert_eq!(play(&[(true, 0, 10), (false, 0, 60)]), []);
        assert_eq!(play(&[(true, 0, 10), (true, 0, 120), (false, 0, 300)]), [Hold::Start, Hold::Cancel]);
    }

    #[test]
    fn shortcuts_are_not_talking() {
        assert_eq!(play(&[(true, 0, 10), (true, 1, 60), (true, 1, 900), (false, 1, 1_500)]), [], "quick Fn+Delete");
        assert_eq!(play(&[(true, 1, 10), (true, 1, 900), (false, 1, 1_500)]), [], "both seen at once");
        let slow = [(true, 0, 10), (true, 0, 120), (true, 1, 500), (true, 1, 2_000), (false, 1, 2_500)];
        assert_eq!(play(&slow), [Hold::Start, Hold::Cancel], "slow Fn+Delete");
        assert_eq!(play(&[(true, 0, 10), (true, 0, 120), (false, 1, 600)]), [Hold::Start, Hold::Cancel]);
    }

    /// Hears what happened and when, with a look every 16 ms in between, or none while the app is `busy`.
    fn hear(keys: &[(Key, Millis)], busy: std::ops::Range<Millis>, until: Millis) -> Vec<Hold> {
        let mut key = HoldKey::default();
        let mut keys = keys.iter().peekable();
        let mut holds = Vec::new();
        for now in (0..=until).step_by(16).filter(|now| !busy.contains(now)) {
            while let Some((what, at)) = keys.next_if(|(_, at)| *at <= now) {
                holds.extend(key.hear(*what, false, *at));
            }
            holds.extend(key.wait(now));
        }
        holds
    }

    #[test]
    fn return_ends_hands_free_and_sends() {
        let mut key = HoldKey::default();
        assert_eq!(key.hear(Key::Talk(true), false, 0), None);
        assert_eq!(key.hear(Key::Space, false, 50), Some(Hold::Start));
        assert_eq!(key.hear(Key::Talk(false), false, 200), None);
        assert_eq!(key.hear(Key::Return, false, 5_000), Some(Hold::Send));
        assert!(!key.is_hands_free() && key.is_up());
        // the next press starts afresh
        assert_eq!(key.hear(Key::Talk(true), false, 6_000), None);
        assert_eq!(key.wait(6_200), Some(Hold::Start));
        // with the key still down, nothing more until it comes up
        let mut key = HoldKey::default();
        key.hear(Key::Talk(true), false, 0);
        key.hear(Key::Space, false, 50);
        assert_eq!(key.hear(Key::Return, false, 900), Some(Hold::Send));
        assert_eq!(key.wait(3_000), None);
        assert_eq!(key.hear(Key::Talk(false), false, 3_100), None);
    }

    #[test]
    fn space_any_time_while_holding_goes_hands_free() {
        for space in [20, 90, 150, 400, 990, 1_500, 20_000] {
            let up = space + 60;
            let keys = [(Key::Talk(true), 10), (Key::Space, space), (Key::Talk(false), up)];
            assert_eq!(hear(&keys, 0..0, up + 5_000), [Hold::Start], "Space after {space} ms");
        }
    }

    #[test]
    fn a_space_pressed_while_the_app_is_busy_still_counts() {
        // opening the microphone holds the app up: Space went down and came up meanwhile
        let keys = [(Key::Talk(true), 10), (Key::Space, 200), (Key::Talk(false), 330)];
        assert_eq!(hear(&keys, 130..600, 5_000), [Hold::Start]);
        let stop = [keys[0], keys[1], keys[2], (Key::Talk(true), 4_000), (Key::Talk(false), 4_080)];
        assert_eq!(hear(&stop, 130..600, 5_000), [Hold::Start, Hold::Stop]);
    }

    #[test]
    fn other_keys_by_themselves_never_start_anything() {
        let typing: Vec<(Key, Millis)> =
            (1..200).map(|n| (if n % 5 == 0 { Key::Space } else { Key::Other }, n * 70)).collect();
        assert_eq!(hear(&typing, 0..0, 15_000), []);
        assert_eq!(hear(&[(Key::Modifier, 10), (Key::Other, 400), (Key::Modifier, 900)], 0..0, 2_000), []);
    }

    #[test]
    fn quick_taps_one_after_another_start_nothing() {
        let taps: Vec<(Key, Millis)> =
            (0..6).flat_map(|n| [(Key::Talk(true), n * 250 + 10), (Key::Talk(false), n * 250 + 90)]).collect();
        assert_eq!(hear(&taps, 0..0, 3_000), []);
    }

    #[test]
    fn fn_with_option_belongs_to_another_app() {
        // (Fn, Option, time)
        let play = |steps: &[(bool, bool, Millis)]| -> Vec<Hold> {
            let mut key = HoldKey::default();
            key.update(false, false, false, 0, 0);
            steps.iter().filter_map(|&(down, option, now)| key.update(down, option, false, 0, now)).collect()
        };
        let option_first =
            [(false, true, 10), (true, true, 60), (true, true, 900), (true, false, 950), (true, false, 3_000)];
        assert_eq!(play(&option_first), [], "nor when Option comes up before Fn");
        assert_eq!(play(&[(true, false, 10), (true, true, 60), (true, true, 900), (false, false, 950)]), []);
        assert_eq!(play(&[(true, false, 10), (true, false, 120), (true, true, 200)]), [Hold::Start, Hold::Cancel]);
    }

    #[test]
    fn a_brushed_key_keeps_a_long_dictation() {
        let steps = [(true, 0, 10), (true, 0, 120), (true, 1, 5_000), (false, 1, 6_000)];
        assert_eq!(play(&steps), [Hold::Start, Hold::Finish]);
    }

    #[test]
    fn works_again_after_a_shortcut_and_after_our_own_paste() {
        let mut key = HoldKey::default();
        key.update(false, false, false, 0, 0);
        key.update(true, false, false, 1, 10);
        key.update(false, false, false, 1, 100);
        assert!(key.is_up());
        key.update(true, false, false, 1, 200);
        key.skip_keys(2); // the paste of the dictation before
        assert_eq!(key.update(true, false, false, 2, 320), Some(Hold::Start));
    }
}
