// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Things to do in one of Ask's answers, to put in Action items. Whoever answers only writes them: what's said in a
//! meeting is other people's words, and could tell an AI to change something. So nothing goes on the list until the
//! person has ticked it and pressed the button.

use super::{
    MeetingsWindow, Page,
    parts::{quiet, still},
    weave::{Kind, Line},
};
use crate::look::{CARD, CLAY, INK, INK_BODY, INK_QUIET, Icon, SOFTER, button, icon, rgb, rgba};
use gpui::{AnyElement, Context, Div, div, prelude::*, px};
use voice_notes::to_do::{List, OWN};

/// More than this isn't a list of things to do.
const MOST: usize = 40;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Found {
    /// Which of the answer's lines it is.
    line: usize,
    text: String,
    /// Theirs to do, and not someone else's.
    yours: bool,
}

/// The things to do in an answer: its lines with a box to tick or, when they asked for things to do to be made, every
/// point in it.
pub(super) fn found(question: &str, lines: &[Line]) -> Vec<Found> {
    let boxed = |line: &Line| line.text.strip_prefix("[ ] ").map(|text| text.trim().to_string());
    let any_boxed = lines.iter().any(|line| boxed(line).is_some());
    if !any_boxed && !asks_to_make(question) {
        return Vec::new();
    }
    let mut yours = true;
    let mut found = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let text = match line.kind {
            _ if any_boxed => boxed(line),
            Kind::Item(0) if !line.text.ends_with(':') => Some(line.text.clone()),
            _ => None,
        };
        match text.filter(|text| !text.is_empty()) {
            Some(text) => found.push(Found { line: n, text, yours }),
            // "For you", then "For Riley"
            None => {
                let head = line.text.to_lowercase();
                if line.kind == Kind::Item(0) {
                } else if let Some(whose) = head.strip_prefix("for ") {
                    yours = ["you", "both", "everyone"].iter().any(|who| whose.starts_with(who));
                } else if ["shared", "both", "together", "everyone"].iter().any(|who| head.starts_with(who)) {
                    yours = true;
                }
            }
        }
    }
    if found.len() > MOST { Vec::new() } else { found }
}

/// "Create action items of these", and not "what are my action items", whose answer may be on the list already.
fn asks_to_make(question: &str) -> bool {
    let question = question.to_lowercase();
    let words: Vec<&str> = question.split(|c: char| !c.is_alphanumeric()).collect();
    let makes = ["create", "make", "add", "turn", "put", "save"].iter().any(|verb| words.contains(verb));
    makes && ["action item", "to-do", "to do", "todo", "task"].iter().any(|what| question.contains(what))
}

/// Whether it's on the list, or was and is done.
fn is_there(list: &List, text: &str) -> bool {
    // as the list writes it
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    list.own.contains(&text)
        || list.done.iter().any(|(of, what)| of == OWN && *what == text)
        || list.ticked.iter().any(|(of, what)| of.is_none() && *what == text)
}

impl MeetingsWindow {
    /// Theirs are ticked until they say otherwise, and other people's aren't.
    fn picks(&self, of: &str, found: &Found) -> bool {
        let changed = self.to_do.off.iter().any(|(answer, what)| answer == of && *what == found.text);
        found.yours != changed
    }

    /// One of an answer's lines with its box, if it's a thing to do.
    pub(super) fn suggested_line(
        &self,
        key: usize,
        found: &[Found],
        line: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let found = found.iter().find(|found| found.line == line)?;
        let of = of(key);
        let there = is_there(&self.to_do.list, &found.text);
        let tick = div().flex().flex_none().items_center().justify_center().size(px(18.)).mt(px(2.)).rounded(px(5.));
        let tick = match (there, self.picks(&of, found)) {
            (true, _) => tick.child(icon(Icon::Check, 14., CLAY)),
            (_, true) => tick.bg(rgb(CLAY)).child(icon(Icon::Check, 11., CARD)),
            _ => tick.border_1().border_color(rgb(INK_QUIET)),
        };
        let words =
            div().flex_1().min_w_0().text_color(rgb(if there { INK_BODY } else { INK })).child(found.text.clone());
        let row = still(div().id(("suggested", key * 100 + line)))
            .flex()
            .gap(px(11.))
            .mx(px(-8.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(10.))
            .child(tick)
            .child(words);
        if there {
            return Some(row.into_any_element());
        }
        let step = (of, found.text.clone());
        let row =
            row.cursor_pointer().hover(|style| style.bg(rgba(SOFTER))).on_click(cx.listener(move |this, _, _, cx| {
                let off = &mut this.to_do.off;
                match off.iter().position(|other| *other == step) {
                    Some(at) => drop(off.remove(at)),
                    None => off.push(step.clone()),
                }
                cx.notify();
            }));
        Some(row.into_any_element())
    }

    /// Under an answer with things to do: puts the ticked ones in Action items, or says they're there.
    pub(super) fn add_suggested(&self, key: usize, found: &[Found], cx: &mut Context<Self>) -> Option<Div> {
        if found.is_empty() {
            return None;
        }
        let of = of(key);
        let (there, new): (Vec<_>, Vec<_>) = found.iter().partition(|found| is_there(&self.to_do.list, &found.text));
        let picked: Vec<String> =
            new.iter().filter(|found| self.picks(&of, found)).map(|found| found.text.clone()).collect();
        let none = there.is_empty() && picked.is_empty();
        let row = div().flex().flex_wrap().items_center().gap(px(12.));
        let row = row.when(!picked.is_empty(), |d| {
            let label =
                if picked.len() == new.len() { "Add to Action items" } else { "Add the ticked to Action items" };
            d.child(button("add-suggested", label, true).id(("add-suggested", key)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.put_on_the_list(&picked, cx);
                },
            )))
        });
        let row = row.when(!there.is_empty(), |d| {
            let says = if there.len() == 1 {
                "1 is in Action items".into()
            } else {
                format!("{} are in Action items", there.len())
            };
            let see = still(div().id(("see-suggested", key)))
                .cursor_pointer()
                .text_color(rgb(INK_BODY))
                .hover(|style| style.text_color(rgb(CLAY)))
                .child("See")
                .on_click(cx.listener(|this, _, window, cx| this.go(Page::ActionItems, window, cx)));
            d.child(quiet(says)).child(see)
        });
        Some(row.when(none, |d| d.child(quiet("Tick what you want in Action items."))))
    }
}

/// What an answer's are remembered by.
fn of(key: usize) -> String {
    format!("answer {key}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings_window::weave;

    fn all(question: &str, answer: &str) -> Vec<(String, bool)> {
        let lines: Vec<_> = answer.lines().filter_map(weave::line).collect();
        found(question, &lines).into_iter().map(|found| (found.text, found.yours)).collect()
    }

    #[test]
    fn whats_to_do_is_found_with_whose_it_is() {
        let answer = "From your call with Riley.\n**For you**\n*Booking page*\n- [ ] Move the button\n- [ ] Send \
                      the photos\n- [x] Call Dev\n**For Riley**\n- [ ] Check the design\n**Shared**\n- [ ] Pick a day\n\nNo dates were given.";
        let is = |text: &str, yours| (text.to_string(), yours);
        assert_eq!(
            all("what came of it?", answer),
            [
                is("Move the button", true),
                is("Send the photos", true),
                is("Check the design", false),
                is("Pick a day", true)
            ]
        );
    }

    #[test]
    fn points_are_things_to_do_only_when_asked_to_make_them() {
        let answer = "Here they are:\n- Move the button\n- Riley will check:\n  - the design";
        assert_eq!(all("Can you create action items of these please", answer), [("Move the button".into(), true)]);
        assert_eq!(all("What are my action items?", answer), []);
        assert_eq!(all("What did Riley make?", answer), []);
    }

    #[test]
    fn one_on_the_list_or_done_isnt_offered_again() {
        let mut list = List::default();
        assert!(!is_there(&list, "Move the button"));
        list.own.push("Move the button".into());
        assert!(is_there(&list, "Move  the button"));
        list.finish(None, "Move the button", false);
        assert!(list.own.is_empty() && is_there(&list, "Move the button"));
    }
}
