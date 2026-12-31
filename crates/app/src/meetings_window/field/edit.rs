// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A field's text, caret and selection, and what each key does to them: no screen, so it can be tested.
//!
//! Offsets are UTF-8 bytes into the text, always on a character boundary. The caret only stops between whole
//! letters as a reader sees them, so a Bangla vowel sign or hasanta conjunct is never split from its consonant.

use std::ops::Range;

/// What a key asks of the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Moves the caret, or with `select` moves one end of the selection.
    Move {
        step: Step,
        forward: bool,
        select: bool,
    },
    /// Backspace or Delete: the selection if there is one, otherwise back or forward by `step`.
    Delete {
        step: Step,
        forward: bool,
    },
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

/// How far a move or delete goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Letter,
    Word,
    /// Forward to where the next word starts, as Windows and Linux have it; back as `Word`.
    NextWord,
    /// To the start or end of the line.
    Line,
    /// To the start or end of everything.
    All,
}

/// The command for a key, as GPUI names it, or None for keys the field leaves alone (letters among them: they
/// arrive as text, through the input method).
pub fn command(key: &str, shift: bool, alt: bool, platform: bool, control: bool) -> Option<Command> {
    let step = if platform {
        Step::Line
    } else if alt {
        Step::Word
    } else {
        Step::Letter
    };
    let go = |step, forward| Command::Move { step, forward, select: shift };
    Some(match key {
        "left" => go(step, false),
        "right" => go(step, true),
        "home" => go(Step::Line, false),
        "end" => go(Step::Line, true),
        // the Mac's own line keys, in every text field
        "a" if control && !platform => go(Step::Line, false),
        "e" if control && !platform => go(Step::Line, true),
        "b" if control && !platform => go(Step::Letter, false),
        "f" if control && !platform => go(Step::Letter, true),
        "h" if control && !platform => Command::Delete { step: Step::Letter, forward: false },
        "d" if control && !platform => Command::Delete { step: Step::Letter, forward: true },
        "k" if control && !platform => Command::Delete { step: Step::Line, forward: true },
        "up" if platform => go(Step::All, false),
        "down" if platform => go(Step::All, true),
        "z" if platform && !alt && !control => {
            if shift {
                Command::Redo
            } else {
                Command::Undo
            }
        }
        "backspace" if !control => Command::Delete { step, forward: false },
        "delete" if !control => Command::Delete { step, forward: true },
        "a" if platform => Command::SelectAll,
        "c" if platform => Command::Copy,
        "x" if platform => Command::Cut,
        "v" if platform => Command::Paste,
        _ => return None,
    })
}

/// The same with the keys Windows and Linux have. Ctrl and Alt together are AltGr, which types.
pub fn command_elsewhere(key: &str, shift: bool, alt: bool, control: bool) -> Option<Command> {
    if alt {
        return None;
    }
    let step = if control { Step::NextWord } else { Step::Letter };
    let end = if control { Step::All } else { Step::Line };
    let go = |step, forward| Command::Move { step, forward, select: shift };
    Some(match key {
        "left" => go(step, false),
        "right" => go(step, true),
        "home" => go(end, false),
        "end" => go(end, true),
        "backspace" => Command::Delete { step, forward: false },
        // from before there was Ctrl+X, and still in many hands
        "delete" if shift && !control => Command::Cut,
        "insert" if shift && !control => Command::Paste,
        "insert" if control && !shift => Command::Copy,
        "delete" => Command::Delete { step, forward: true },
        "z" if control && shift => Command::Redo,
        "z" if control => Command::Undo,
        "y" if control => Command::Redo,
        "a" if control => Command::SelectAll,
        "c" if control => Command::Copy,
        "x" if control => Command::Cut,
        "v" if control => Command::Paste,
        _ => return None,
    })
}

/// The text of a field and where its caret is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
    pub text: String,
    /// The selection, or the caret when it's empty.
    pub selected: Range<usize>,
    /// The caret is at the selection's start, as after selecting leftwards.
    pub reversed: bool,
    /// Text an input method is still composing, such as a dead key's accent.
    pub marked: Option<Range<usize>>,
    /// The most characters it holds: `typed`, or, filled with more, that and `typed` again.
    pub limit: usize,
    /// The most characters typing may make it.
    pub typed: usize,
    /// Return starts a new line in it. Otherwise it's all one line.
    pub lines: bool,
}

impl Edit {
    pub fn new(limit: usize) -> Self {
        Self { limit, typed: limit, ..Self::default() }
    }

    /// Puts `text` in it in place of all it held. Longer than it holds, made elsewhere, it isn't cut: it's saved again
    /// as it is, so it mustn't lose its end.
    pub fn load(&mut self, text: &str) {
        self.clear();
        // with room to go on typing as much again
        let count = text.chars().count();
        self.limit = if count > self.typed { count + self.typed } else { self.typed };
        // a tab in what's loaded is a space: dropped, as a typed one is, it would join the words either side of it
        self.insert(&text.replace('\t', " "));
    }

    /// Where the caret is: the end of the selection that moves.
    pub fn caret(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    /// The end of the selection that stays put.
    fn anchor(&self) -> usize {
        if self.reversed { self.selected.end } else { self.selected.start }
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selected.clone()]
    }

    pub fn move_to(&mut self, at: usize) {
        let at = at.min(self.text.len());
        self.selected = at..at;
        self.reversed = false;
    }

    /// Moves the caret, keeping the other end of the selection where it is.
    pub fn select_to(&mut self, at: usize) {
        let (anchor, at) = (self.anchor(), at.min(self.text.len()));
        self.reversed = at < anchor;
        self.selected = anchor.min(at)..anchor.max(at);
    }

    /// What a click here chooses: the place itself, or the word or the line it's in.
    pub fn around(&self, at: usize, by: Step) -> Range<usize> {
        match by {
            Step::Letter => at..at,
            Step::Word | Step::NextWord => {
                let end = next_word(&self.text, at);
                prev_word(&self.text, end).min(at)..end
            }
            Step::Line | Step::All => self.step(at, by, false)..self.step(at, by, true),
        }
    }

    pub fn select_all(&mut self) {
        self.selected = 0..self.text.len();
        self.reversed = false;
    }

    /// Where a step from `at` lands, back or forward.
    fn step(&self, at: usize, step: Step, forward: bool) -> usize {
        match (step, forward) {
            (Step::Letter, false) => prev_boundary(&self.text, at),
            (Step::Letter, true) => next_boundary(&self.text, at),
            (Step::Word | Step::NextWord, false) => prev_word(&self.text, at),
            (Step::NextWord, true) => next_word_start(&self.text, at),
            (Step::Word, true) => next_word(&self.text, at),
            (Step::All, false) => 0,
            (Step::All, true) => self.text.len(),
            (Step::Line, false) => self.text[..at].rfind('\n').map_or(0, |line| line + 1),
            (Step::Line, true) => self.text[at..].find('\n').map_or(self.text.len(), |end| at + end),
        }
    }

    /// A move left or right. Without `select`, a selection first collapses to the side moved towards, as on the Mac.
    pub fn go(&mut self, step: Step, forward: bool, select: bool) {
        if select {
            self.select_to(self.step(self.caret(), step, forward));
        } else if !self.selected.is_empty() && step == Step::Letter {
            self.move_to(if forward { self.selected.end } else { self.selected.start });
        } else {
            let from = if self.selected.is_empty() {
                self.caret()
            } else if forward {
                self.selected.end
            } else {
                self.selected.start
            };
            self.move_to(self.step(from, step, forward));
        }
    }

    /// Backspace or Delete: the selection if there is one, otherwise back or forward by `step`. False when there was
    /// nothing to delete.
    pub fn delete(&mut self, step: Step, forward: bool) -> bool {
        if self.selected.is_empty() {
            let caret = self.caret();
            let to = self.step(caret, step, forward);
            if to == caret {
                return false;
            }
            self.selected = caret.min(to)..caret.max(to);
        }
        self.replace(None, "");
        true
    }

    /// Types or pastes `text` in place of the selection, or what's being composed. Control characters are dropped,
    /// and what doesn't fit under the limit is left off, a whole letter at a time.
    pub fn insert(&mut self, text: &str) {
        self.replace(None, text);
    }

    /// Puts `new` in place of `range`, or of what's being composed, or of the selection, and leaves the caret after
    /// it. Ends any composing.
    pub fn replace(&mut self, range: Option<Range<usize>>, new: &str) {
        let range = self.target(range);
        let new = self.fitting(&range, new);
        self.text.replace_range(range.clone(), &new);
        self.move_to(range.start + new.len());
        self.marked = None;
    }

    /// As an input method composes: puts `new` in place, marked as still composing, with `selected` (in UTF-16,
    /// counted within `new`) selected, or the caret after it.
    pub fn replace_and_mark(&mut self, range: Option<Range<usize>>, new: &str, selected: Option<Range<usize>>) {
        let range = self.target(range);
        let new = self.fitting(&range, new);
        self.text.replace_range(range.clone(), &new);
        self.marked = (!new.is_empty()).then(|| range.start..range.start + new.len());
        let within = |utf16: usize| range.start + from_utf16(&new, utf16);
        self.selected = match selected {
            Some(selected) => {
                let (a, b) = (within(selected.start), within(selected.end));
                a.min(b)..a.max(b)
            }
            None => range.start + new.len()..range.start + new.len(),
        };
        self.reversed = false;
    }

    pub fn unmark(&mut self) {
        self.marked = None;
    }

    pub fn clear(&mut self) {
        *self = Self { lines: self.lines, ..Self::new(self.typed) };
    }

    /// What a replacement replaces when the input method doesn't say: the composing text, or else the selection.
    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        let range = range.or_else(|| self.marked.clone()).unwrap_or_else(|| self.selected.clone());
        let end = range.end.min(self.text.len());
        range.start.min(end)..end
    }

    /// `new` without control characters, cut short at a whole letter to keep the text under the limit.
    fn fitting(&self, replacing: &Range<usize>, new: &str) -> String {
        let new: String = new.chars().filter(|c| !c.is_control() || (self.lines && *c == '\n')).collect();
        let kept = self.text.chars().count() - self.text[replacing.clone()].chars().count();
        let room = self.limit.saturating_sub(kept);
        if new.chars().count() <= room {
            return new;
        }
        let mut end = 0;
        for at in boundaries(&new) {
            if new[..at].chars().count() > room {
                break;
            }
            end = at;
        }
        new[..end].to_string()
    }

    /// A byte offset as the input method counts, in UTF-16 units.
    pub fn utf16_at(&self, at: usize) -> usize {
        to_utf16(&self.text, at)
    }

    pub fn byte_at(&self, at: usize) -> usize {
        from_utf16(&self.text, at)
    }

    pub fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16_at(range.start)..self.utf16_at(range.end)
    }

    pub fn byte_range(&self, range: &Range<usize>) -> Range<usize> {
        let (a, b) = (self.byte_at(range.start), self.byte_at(range.end));
        a.min(b)..a.max(b)
    }
}

pub fn to_utf16(text: &str, at: usize) -> usize {
    text.char_indices().take_while(|(i, _)| *i < at).map(|(_, c)| c.len_utf16()).sum()
}

/// A UTF-16 offset as a byte offset, on a character boundary, at most the text's length.
pub fn from_utf16(text: &str, at: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= at {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// Where the caret can stop: the start and end of every letter as a reader sees it (a grapheme cluster, UAX #29), from
/// 0 to the text's length. Vowel signs, hasanta conjuncts, ZWJ emoji and flags stay whole.
pub fn boundaries(text: &str) -> Vec<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut found: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
    if found.is_empty() {
        found.push(0);
    }
    if !text.is_empty() {
        found.push(text.len());
    }
    found
}

/// The last place the caret can stop before `at`, or 0.
pub fn prev_boundary(text: &str, at: usize) -> usize {
    boundaries(text).into_iter().rev().find(|&b| b < at).unwrap_or(0)
}

/// The first place the caret can stop after `at`, or the end.
pub fn next_boundary(text: &str, at: usize) -> usize {
    boundaries(text).into_iter().find(|&b| b > at).unwrap_or(text.len())
}

/// The place the caret can stop at or just before `at`: a click inside a letter lands before it.
pub fn floor_boundary(text: &str, at: usize) -> usize {
    boundaries(text).into_iter().rev().find(|&b| b <= at).unwrap_or(0)
}

/// The text's letters, each as its byte range and whether it's part of a word.
fn letters(text: &str) -> Vec<(Range<usize>, bool)> {
    let b = boundaries(text);
    let mut letters: Vec<(Range<usize>, bool)> = b
        .windows(2)
        .map(|w| {
            let word = text[w[0]..w[1]].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
            (w[0]..w[1], word)
        })
        .collect();
    // don't, it’s: an apostrophe between letters keeps the word whole
    for n in 1..letters.len().saturating_sub(1) {
        if matches!(&text[letters[n].0.clone()], "'" | "’") && letters[n - 1].1 && letters[n + 1].1 {
            letters[n].1 = true;
        }
    }
    letters
}

/// The start of the word before `at`, past any spaces and punctuation first: ⌥-Left.
pub fn prev_word(text: &str, at: usize) -> usize {
    let letters = letters(text);
    let mut n = letters.iter().take_while(|(r, _)| r.start < at).count();
    while n > 0 && !letters[n - 1].1 {
        n -= 1;
    }
    while n > 0 && letters[n - 1].1 {
        n -= 1;
    }
    letters.get(n).map_or(0, |(r, _)| r.start.min(at))
}

/// The end of the word after `at`, past any spaces and punctuation first: ⌥-Right.
pub fn next_word(text: &str, at: usize) -> usize {
    let letters = letters(text);
    let mut n = letters.iter().take_while(|(r, _)| r.end <= at).count();
    while n < letters.len() && !letters[n].1 {
        n += 1;
    }
    while n < letters.len() && letters[n].1 {
        n += 1;
    }
    if n == 0 { at.min(text.len()) } else { letters[n - 1].0.end.max(at.min(text.len())) }
}

/// The start of the word after `at`, or the end: Ctrl+Right.
pub fn next_word_start(text: &str, at: usize) -> usize {
    let mut rest = letters(text).into_iter().filter(|(range, _)| range.start >= at).peekable();
    while rest.next_if(|(_, word)| *word).is_some() {}
    while rest.next_if(|(_, word)| !*word).is_some() {}
    rest.peek().map_or(text.len(), |(range, _)| range.start)
}

/// How far the text is scrolled left so the caret shows: as little as it can move from `scroll`, never past the
/// text's end, and with room for the caret itself. All in pixels.
pub fn scrolled(scroll: f32, caret: f32, width: f32, view: f32, caret_width: f32) -> f32 {
    let room = (view - caret_width).max(0.);
    let most = (width + caret_width - view).max(0.);
    let mut scroll = scroll.clamp(0., most);
    if caret < scroll {
        scroll = caret;
    } else if caret > scroll + room {
        scroll = caret - room;
    }
    scroll.clamp(0., most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_as_windows_has_them() {
        let press = |edit: &mut Edit, key, shift, control| match command_elsewhere(key, shift, false, control) {
            Some(Command::Move { step, forward, select }) => edit.go(step, forward, select),
            Some(Command::Delete { step, forward }) => _ = edit.delete(step, forward),
            other => panic!("{key}: {other:?}"),
        };
        let mut edit = Edit::new(100);
        edit.lines = true;
        edit.load("don't stop, আমি যাব\nnow");
        edit.move_to(0);
        let mut stops = Vec::new();
        for _ in 0..5 {
            press(&mut edit, "right", false, true);
            stops.push(edit.text[edit.caret()..].chars().next());
        }
        assert_eq!(stops, [Some('s'), Some('আ'), Some('য'), Some('n'), None], "each word's start, then the end");
        press(&mut edit, "home", false, false);
        assert_eq!(&edit.text[edit.caret()..], "now", "the line's start");
        press(&mut edit, "home", false, true);
        assert_eq!(edit.caret(), 0, "and with Ctrl, of everything");
        press(&mut edit, "delete", false, true);
        assert_eq!(edit.text, "stop, আমি যাব\nnow");
        press(&mut edit, "end", true, false);
        assert_eq!(edit.selected_text(), "stop, আমি যাব");
        press(&mut edit, "end", false, true);
        press(&mut edit, "backspace", false, true);
        assert_eq!(edit.text, "stop, আমি যাব\n");
        let does = |key, shift, control| command_elsewhere(key, shift, false, control);
        assert_eq!(does("y", false, true), Some(Command::Redo));
        assert_eq!(does("z", true, true), Some(Command::Redo));
        assert_eq!(
            (does("insert", true, false), does("delete", true, false)),
            (Some(Command::Paste), Some(Command::Cut))
        );
        assert_eq!(does("a", false, false), None, "a letter is typed");
        assert_eq!(command_elsewhere("a", false, true, true), None, "and so is one with AltGr");
    }

    #[test]
    fn notes_longer_than_it_holds_are_loaded_whole_and_typing_still_stops_at_the_limit() {
        let mut edit = Edit::new(10);
        edit.lines = true;
        edit.load("one\ttwo three four");
        assert_eq!(edit.text, "one two three four", "nothing cut, and the tab a space");
        edit.insert("!");
        assert_eq!(edit.text, "one two three four!", "typing at the end is kept too");
        edit.load("short");
        edit.insert(" and then much more");
        assert_eq!(edit.text.chars().count(), 10, "filled with less, it holds what it did");
    }

    /// The text split where the caret can stop.
    fn split(text: &str) -> Vec<&str> {
        boundaries(text).windows(2).map(|w| &text[w[0]..w[1]]).collect()
    }

    fn edit(text: &str, caret: usize) -> Edit {
        Edit { text: text.into(), selected: caret..caret, limit: 500, ..Edit::default() }
    }

    #[test]
    fn plain_letters_are_one_each() {
        assert_eq!(split("ab c"), ["a", "b", " ", "c"]);
        assert_eq!(split(""), Vec::<&str>::new());
        assert_eq!(split("a\r\nb"), ["a", "\r\n", "b"]);
    }

    #[test]
    fn bangla_vowel_signs_stay_with_their_consonant() {
        // কি: ka and the i-sign, which is drawn before it
        assert_eq!(split("কি"), ["কি"]);
        assert_eq!(split("কো"), ["কো"]);
        // আমি বাংলায় গান গাই
        assert_eq!(split("আমি বাংলায়"), ["আ", "মি", " ", "বাং", "লা", "য়"]);
        // candrabindu and khanda ta
        assert_eq!(split("চাঁদ"), ["চাঁ", "দ"]);
        assert_eq!(split("উৎসব"), ["উ", "ৎ", "স", "ব"]);
    }

    #[test]
    fn bangla_conjuncts_stay_whole() {
        assert_eq!(split("ক্ষ"), ["ক্ষ"]);
        assert_eq!(split("ক্ষমা"), ["ক্ষ", "মা"]);
        // three consonants: ন্ত্র in মন্ত্রী
        assert_eq!(split("মন্ত্রী"), ["ম", "ন্ত্রী"]);
        // র‍্য, with a ZWJ for the ra-phala's shape
        assert_eq!(split("র‍্যাব"), ["র‍্যা", "ব"]);
        // a hasanta at the end of a word doesn't swallow the space
        assert_eq!(split("কাক্ ক"), ["কা", "ক্", " ", "ক"]);
    }

    #[test]
    fn hindi_too() {
        assert_eq!(split("नमस्ते"), ["न", "म", "स्ते"]);
    }

    #[test]
    fn accents_emoji_and_flags() {
        assert_eq!(split("e\u{301}t"), ["e\u{301}", "t"]);
        assert_eq!(split("👍🏽!"), ["👍🏽", "!"]);
        assert_eq!(split("👩‍💻x"), ["👩‍💻", "x"]);
        assert_eq!(split("🇧🇩🇬🇧"), ["🇧🇩", "🇬🇧"]);
        assert_eq!(split("❤️a"), ["❤️", "a"]);
    }

    #[test]
    fn mixed_english_and_bangla() {
        assert_eq!(split("ok কি?"), ["o", "k", " ", "কি", "?"]);
    }

    #[test]
    fn left_and_right_step_whole_letters() {
        let text = "কি হলো";
        let mut e = edit(text, text.len());
        let mut stops = vec![e.caret()];
        while e.caret() > 0 {
            e.go(Step::Letter, false, false);
            stops.push(e.caret());
        }
        assert_eq!(stops.iter().rev().map(|&at| &text[..at]).collect::<Vec<_>>(), ["", "কি", "কি ", "কি হ", "কি হলো"]);
        e.go(Step::Letter, true, false);
        assert_eq!(e.caret(), "কি".len());
        // at the ends, nothing moves
        e.go(Step::Line, true, false);
        e.go(Step::Letter, true, false);
        assert_eq!(e.caret(), text.len());
    }

    #[test]
    fn a_move_without_shift_collapses_the_selection() {
        let mut e = edit("hello world", 0);
        e.selected = 2..8;
        e.go(Step::Letter, false, false);
        assert_eq!(e.selected, 2..2);
        e.selected = 2..8;
        e.go(Step::Letter, true, false);
        assert_eq!(e.selected, 8..8);
    }

    #[test]
    fn shift_selects_and_turns_round() {
        let mut e = edit("abcd", 2);
        e.go(Step::Letter, true, true);
        assert_eq!((e.selected.clone(), e.reversed), (2..3, false));
        e.go(Step::Letter, false, true);
        e.go(Step::Letter, false, true);
        assert_eq!((e.selected.clone(), e.reversed), (1..2, true));
        assert_eq!(e.caret(), 1);
        e.go(Step::Line, false, true);
        assert_eq!(e.selected, 0..2);
        e.go(Step::Line, true, true);
        assert_eq!((e.selected.clone(), e.reversed), (2..4, false));
        assert_eq!(e.selected_text(), "cd");
    }

    #[test]
    fn words() {
        let text = "what's next,  then  ok";
        assert_eq!(prev_word(text, text.len()), text.len() - 2);
        assert_eq!(prev_word(text, 20), 14);
        assert_eq!(prev_word(text, 11), 7);
        assert_eq!(prev_word(text, 7), 0);
        assert_eq!(prev_word(text, 0), 0);
        assert_eq!(next_word(text, 0), 6);
        assert_eq!(next_word(text, 6), 11);
        assert_eq!(next_word(text, 11), 18);
        assert_eq!(next_word(text, text.len()), text.len());
        // from inside a word
        assert_eq!(next_word(text, 2), 6);
        assert_eq!(prev_word(text, 3), 0);
    }

    #[test]
    fn bangla_words() {
        let text = "আমি বাংলায় গান";
        let gan = text.rfind(' ').unwrap() + 1;
        assert_eq!(prev_word(text, text.len()), gan);
        assert_eq!(prev_word(text, gan), "আমি ".len());
        assert_eq!(next_word(text, 0), "আমি".len());
        assert_eq!(next_word(text, "আমি".len()), "আমি বাংলায়".len());
    }

    #[test]
    fn backspace_and_delete() {
        let mut e = edit("কি হলো", "কি".len());
        assert!(e.delete(Step::Letter, false));
        assert_eq!((e.text.as_str(), e.caret()), (" হলো", 0));
        assert!(!e.delete(Step::Letter, false));
        assert!(e.delete(Step::Letter, true));
        assert_eq!(e.text, "হলো");
        e.move_to(e.text.len());
        assert!(!e.delete(Step::Letter, true));
        assert!(e.delete(Step::Letter, false));
        assert_eq!(e.text, "হ");
    }

    #[test]
    fn deleting_a_selection_ignores_the_step() {
        let mut e = edit("hello world", 0);
        e.selected = 0..6;
        assert!(e.delete(Step::Word, false));
        assert_eq!((e.text.as_str(), e.selected.clone()), ("world", 0..0));
    }

    #[test]
    fn option_and_command_backspace() {
        let mut e = edit("ask about the launch", 20);
        e.delete(Step::Word, false);
        assert_eq!(e.text, "ask about the ");
        e.delete(Step::Word, false);
        assert_eq!(e.text, "ask about ");
        e.move_to(4);
        e.delete(Step::Word, true);
        assert_eq!(e.text, "ask  ");
        e.move_to(4);
        e.delete(Step::Line, false);
        assert_eq!((e.text.as_str(), e.caret()), (" ", 0));
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut e = edit("hello world", 0);
        e.selected = 6..11;
        e.insert("there");
        assert_eq!((e.text.as_str(), e.caret()), ("hello there", 11));
        e.insert("\t!\n");
        assert_eq!(e.text, "hello there!");
    }

    #[test]
    fn the_limit_holds_and_never_splits_a_letter() {
        let mut e = Edit::new(5);
        e.insert("abc");
        // কি is two characters, ক্ষ three: only কি fits
        e.insert("কিক্ষ");
        assert_eq!(e.text, "abcকি");
        e.insert("x");
        assert_eq!(e.text, "abcকি");
        e.select_all();
        e.insert("hello world");
        assert_eq!(e.text, "hello");
    }

    #[test]
    fn a_dead_key_composes_then_commits() {
        // ⌥E then E on the US layout: ´ is marked, then é replaces it
        let mut e = edit("caf", 3);
        e.replace_and_mark(None, "´", Some(1..1));
        assert_eq!((e.text.as_str(), e.marked.clone(), e.caret()), ("caf´", Some(3..5), 5));
        e.replace(None, "é");
        assert_eq!((e.text.as_str(), e.marked.clone(), e.caret()), ("café", None, 5));
    }

    #[test]
    fn an_input_method_can_rewrite_what_it_composed() {
        // a phonetic Bangla input method: k, then ki, then commits কি
        let mut e = edit("", 0);
        e.replace_and_mark(None, "k", None);
        e.replace_and_mark(None, "ক", None);
        e.replace_and_mark(None, "কি", None);
        assert_eq!((e.text.as_str(), e.marked.clone()), ("কি", Some(0..6)));
        e.unmark();
        e.insert(" ");
        assert_eq!(e.text, "কি ");
        // the system Bangla keyboard types letter by letter, with no composing
        e.insert("ক");
        e.insert("ো");
        assert_eq!(e.text, "কি কো");
        e.delete(Step::Letter, false);
        assert_eq!(e.text, "কি ");
    }

    #[test]
    fn replacing_a_range_given_in_utf16() {
        let mut e = edit("👍 ok", 0);
        // the emoji is two UTF-16 units
        assert_eq!(e.utf16_at(e.text.len()), 5);
        assert_eq!(e.byte_at(2), 4);
        let range = e.byte_range(&(3..5));
        e.replace(Some(range), "no");
        assert_eq!((e.text.as_str(), e.caret()), ("👍 no", 7));
        // out of range is clamped, not a panic
        let range = e.byte_range(&(40..90));
        e.replace(Some(range), "!");
        assert_eq!(e.text, "👍 no!");
    }

    #[test]
    fn mouse_positions_snap_to_letters() {
        let text = "কি";
        assert_eq!(floor_boundary(text, 3), 0);
        assert_eq!(floor_boundary(text, 6), 6);
    }

    #[test]
    fn keys() {
        let c = |key, shift, alt, cmd| command(key, shift, alt, cmd, false);
        let go = |step, forward, select| Some(Command::Move { step, forward, select });
        assert_eq!(c("left", false, false, false), go(Step::Letter, false, false));
        assert_eq!(c("left", true, true, false), go(Step::Word, false, true));
        assert_eq!(c("right", true, false, true), go(Step::Line, true, true));
        assert_eq!(c("home", false, false, false), go(Step::Line, false, false));
        assert_eq!(c("end", true, false, false), go(Step::Line, true, true));
        assert_eq!(c("backspace", false, true, false), Some(Command::Delete { step: Step::Word, forward: false }));
        assert_eq!(c("backspace", false, false, true), Some(Command::Delete { step: Step::Line, forward: false }));
        assert_eq!(c("delete", false, false, false), Some(Command::Delete { step: Step::Letter, forward: true }));
        assert_eq!(c("a", false, false, true), Some(Command::SelectAll));
        assert_eq!(c("c", false, false, true), Some(Command::Copy));
        assert_eq!(c("x", false, false, true), Some(Command::Cut));
        assert_eq!(c("v", false, false, true), Some(Command::Paste));
        // letters and space arrive as text, never as commands
        assert_eq!(c("a", false, false, false), None);
        assert_eq!(c("space", false, false, false), None);
        assert_eq!(c("enter", false, false, false), None);
        assert_eq!(command("e", false, false, false, true), go(Step::Line, true, false));
    }

    #[test]
    fn the_other_keys_of_the_mac() {
        let held = |key| command(key, false, false, false, true);
        assert_eq!(held("k"), Some(Command::Delete { step: Step::Line, forward: true }));
        assert_eq!(held("d"), Some(Command::Delete { step: Step::Letter, forward: true }));
        assert_eq!(command("z", false, false, true, false), Some(Command::Undo));
        assert_eq!(command("z", true, false, true, false), Some(Command::Redo));
        let mut e = edit("one\ntwo\nthree", 5);
        e.lines = true;
        e.go(Step::All, true, true);
        assert_eq!(e.selected_text(), "wo\nthree");
        e.go(Step::All, false, false);
        assert_eq!(e.caret(), 0);
    }

    #[test]
    fn a_click_takes_the_place_the_word_or_the_line() {
        let e = edit("one two\nthree", 0);
        assert_eq!(e.around(5, Step::Letter), 5..5);
        assert_eq!(e.around(5, Step::Word), 4..7);
        assert_eq!(e.around(5, Step::Line), 0..7);
        assert_eq!(e.around(9, Step::Line), 8..13);
    }

    #[test]
    fn scrolling_keeps_the_caret_in_view() {
        // short text: never scrolls
        assert_eq!(scrolled(0., 50., 100., 200., 2.), 0.);
        assert_eq!(scrolled(30., 50., 100., 200., 2.), 0.);
        // caret past the right edge: scrolls just enough
        assert_eq!(scrolled(0., 500., 600., 200., 2.), 302.);
        // caret back inside the view: stays put
        assert_eq!(scrolled(302., 400., 600., 200., 2.), 302.);
        // caret left of the view: scrolls back to it
        assert_eq!(scrolled(302., 100., 600., 200., 2.), 100.);
        // text shortened: no empty space after its end
        assert_eq!(scrolled(302., 150., 160., 200., 2.), 0.);
    }

    #[test]
    fn several_lines_keep_their_breaks_and_move_one_at_a_time() {
        let mut e = Edit { lines: true, ..Edit::new(100) };
        e.insert("one two\nthree\tfour\nfive");
        assert_eq!(e.text, "one two\nthreefour\nfive", "other control characters go");
        e.move_to(10);
        e.go(Step::Line, false, false);
        assert_eq!(e.caret(), 8);
        e.go(Step::Line, true, true);
        assert_eq!(e.selected_text(), "threefour");
        e.go(Step::Letter, true, false);
        assert!(e.delete(Step::Letter, true), "joins the next line on");
        assert_eq!(e.text, "one two\nthreefourfive");
        e.clear();
        e.insert("a\nb");
        assert_eq!(e.text, "a\nb", "still several lines once cleared");
    }
}
