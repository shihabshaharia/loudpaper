// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What a field held before each change, for Undo and Redo. Letters typed one after another are one change, as on the
//! Mac; so is what an input method composes, however often it rewrites it.

use super::edit::Edit;
use std::{
    ops::Range,
    time::{Duration, Instant},
};

/// How many changes can be taken back.
const MOST: usize = 200;
/// Typing after a pause this long is another change.
const PAUSE: Duration = Duration::from_secs(4);

/// What made a change: the same again, straight after, is part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Typing,
    Deleting,
    /// Pasting, cutting, or words that were said: each is one of its own.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Then {
    text: String,
    selected: Range<usize>,
    reversed: bool,
}

impl Then {
    fn of(edit: &Edit) -> Self {
        Self { text: edit.text.clone(), selected: edit.selected.clone(), reversed: edit.reversed }
    }

    fn put_back(self, edit: &mut Edit) {
        edit.marked = None;
        (edit.text, edit.selected, edit.reversed) = (self.text, self.selected, self.reversed);
    }
}

#[derive(Default)]
pub struct Past {
    before: Vec<Then>,
    undone: Vec<Then>,
    /// The last change, while it can still go on.
    last: Option<(By, Instant)>,
}

impl Past {
    /// Changes `edit`, and remembers how it was if that changed its text.
    pub fn change<T>(&mut self, edit: &mut Edit, by: By, now: Instant, how: impl FnOnce(&mut Edit) -> T) -> T {
        let was = Then::of(edit);
        let composing = edit.marked.is_some();
        let done = how(edit);
        if edit.text == was.text {
            return done;
        }
        // typed over a selection, it's a change of its own
        let goes_on = self.last.is_some_and(|(last, at)| {
            last == by && by != By::Other && was.selected.is_empty() && now.duration_since(at) < PAUSE
        });
        if !goes_on && !(composing && self.last.is_some()) {
            self.before.push(was);
            if self.before.len() > MOST {
                self.before.remove(0);
            }
        }
        self.undone.clear();
        self.last = Some((by, now));
        done
    }

    /// The caret was put somewhere else: what's typed there is another change.
    pub fn moved(&mut self) {
        self.last = None;
    }

    /// The field holds something else now, which isn't theirs to take back.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn undo(&mut self, edit: &mut Edit) -> bool {
        Self::step(&mut self.before, &mut self.undone, &mut self.last, edit)
    }

    pub fn redo(&mut self, edit: &mut Edit) -> bool {
        Self::step(&mut self.undone, &mut self.before, &mut self.last, edit)
    }

    fn step(from: &mut Vec<Then>, to: &mut Vec<Then>, last: &mut Option<(By, Instant)>, edit: &mut Edit) -> bool {
        let Some(then) = from.pop() else { return false };
        to.push(Then::of(edit));
        then.put_back(edit);
        *last = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(past: &mut Past, edit: &mut Edit, text: &str, now: Instant) {
        for letter in text.chars() {
            past.change(edit, By::Typing, now, |edit| edit.insert(&letter.to_string()));
        }
    }

    #[test]
    fn letters_typed_in_a_row_go_together_and_come_back() {
        let (mut past, mut edit, now) = (Past::default(), Edit::new(100), Instant::now());
        typed(&mut past, &mut edit, "hello", now);
        assert!(past.undo(&mut edit));
        assert_eq!(edit.text, "");
        assert!(!past.undo(&mut edit), "nothing before that");
        assert!(past.redo(&mut edit));
        assert_eq!((edit.text.as_str(), edit.caret()), ("hello", 5));
        assert!(!past.can_redo());
    }

    #[test]
    fn a_pause_a_move_and_a_paste_each_begin_another() {
        let (mut past, mut edit, now) = (Past::default(), Edit::new(100), Instant::now());
        typed(&mut past, &mut edit, "one", now);
        typed(&mut past, &mut edit, " two", now + Duration::from_secs(10));
        past.moved();
        typed(&mut past, &mut edit, "!", now + Duration::from_secs(10));
        for pasted in ["a", "b"] {
            past.change(&mut edit, By::Other, now, |edit| edit.insert(pasted));
        }
        let mut seen = vec![edit.text.clone()];
        while past.undo(&mut edit) {
            seen.push(edit.text.clone());
        }
        assert_eq!(seen, ["one two!ab", "one two!a", "one two!", "one two", "one", ""]);
    }

    #[test]
    fn deleting_a_selection_brings_it_back_selected() {
        let (mut past, mut edit, now) = (Past::default(), Edit::new(100), Instant::now());
        edit.load("keep this");
        edit.selected = 4..9;
        past.change(&mut edit, By::Deleting, now, |edit| edit.insert(""));
        assert_eq!(edit.text, "keep");
        past.undo(&mut edit);
        assert_eq!((edit.text.as_str(), edit.selected_text()), ("keep this", " this"));
    }

    #[test]
    fn what_changes_nothing_is_not_a_change_and_a_new_one_ends_redo() {
        let (mut past, mut edit, now) = (Past::default(), Edit::new(3), Instant::now());
        typed(&mut past, &mut edit, "abcdef", now);
        assert_eq!(edit.text, "abc", "full");
        past.undo(&mut edit);
        assert!(past.can_redo());
        typed(&mut past, &mut edit, "x", now);
        assert!(!past.can_redo());
    }

    #[test]
    fn a_composed_letter_is_part_of_the_typing_around_it() {
        let (mut past, mut edit, now) = (Past::default(), Edit::new(100), Instant::now());
        typed(&mut past, &mut edit, "caf", now);
        past.change(&mut edit, By::Typing, now, |edit| edit.replace_and_mark(None, "´", None));
        past.change(&mut edit, By::Typing, now, |edit| edit.replace(None, "é"));
        assert_eq!(edit.text, "café");
        past.undo(&mut edit);
        assert_eq!((edit.text.as_str(), edit.marked.clone()), ("", None));
    }

    #[test]
    fn only_so_many_are_kept() {
        let (mut past, mut edit, now) = (Past::default(), Edit::new(5_000), Instant::now());
        for _ in 0..MOST + 20 {
            past.change(&mut edit, By::Other, now, |edit| edit.insert("a"));
        }
        while past.undo(&mut edit) {}
        assert_eq!(edit.text.len(), 20);
    }
}
