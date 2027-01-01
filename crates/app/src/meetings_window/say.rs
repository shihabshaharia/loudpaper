// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The mic in a text box: a click starts hands-free, and what's said goes in that box, never into another app.
//!
//! To give a box one:
//! 1. Add it to [`MicBox`], and say in [`MeetingsWindow::field_of`] which field it is, and in
//!    [`MeetingsWindow::words_for`] what Return does. The field has to be among the window's `fields()`.
//! 2. In the box, at the right: `.child(self.mic_in(MicBox::ToDo, cx))`. While it listens this is the stop button.
//! 3. In place of the field: `if self.listens_in(MicBox::ToDo) { self.hearing("Return adds it.", cx) } else { field }`.
//!    It has the keys while it's there. With no hint it's one line, for a low box.
//! 4. First in the box's `on_key_down`: `if self.mic_key(&event.keystroke.key, cx) { return cx.stop_propagation(); }`.
//!
//! Return and Stop keep the words after what was typed, to look over: Return again sends. Escape adds nothing. Leaving the page, closing the
//! window, or the box going from the page adds nothing either. The window sees to all of these.

use super::{
    MeetingsWindow, Wish,
    field::TextField,
    parts::{quiet, tip},
    wish,
};
use crate::{
    look::{INK, INK_BODY, Icon, Press, SOFT, VOICE, icon, rgb, rgba},
    meeting, motion, reply,
};
use gpui::{Context, Div, Entity, Focusable, FontWeight, MouseButton, Stateful, Window, div, prelude::*, px};
use std::time::{Duration, Instant};

/// What's on the colour of the voice, light or dark.
const ON_VOICE: u32 = 0x141413;
/// Escape is seen by the app before the window has it: this soon after, it was for the mic and not for what's typed.
const SAME_KEY: Duration = Duration::from_millis(300);

/// The text boxes with a mic.
#[allow(dead_code, reason = "the last two are for the Action items page")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MicBox {
    /// Asking about the meetings.
    Question,
    /// Something they'll do.
    ToDo,
    /// A message to somebody, there to change.
    Reply,
}

/// The box being spoken into.
pub(super) struct Say {
    into: MicBox,
    /// They've stopped, and it's being read.
    reading: bool,
}

/// What was typed, with what was said after it.
pub(super) fn joined(typed: &str, said: &str) -> String {
    let (before, said) = (typed.trim_end(), said.trim());
    match (before.is_empty(), said.is_empty()) {
        (_, true) => typed.to_string(),
        (true, _) => said.to_string(),
        // on a line of its own, if they had begun one
        _ if typed.ends_with('\n') => format!("{typed}{said}"),
        _ => format!("{before} {said}"),
    }
}

/// Why the mic can't be used now, if it can't.
fn why_not(meeting: bool, dictating: bool, now: Option<&Say>, which: MicBox) -> Option<&'static str> {
    match now {
        Some(say) if say.reading => Some("Reading what you said…"),
        Some(say) if say.into != which => Some("Listening in another box"),
        Some(_) => None,
        None if meeting => Some("Not during a meeting: it would go into its notes"),
        None if dictating => Some("You’re dictating already"),
        None => None,
    }
}

/// Bars that go with their voice; a light runs along them while there's none.
pub(super) fn voice_bars(since: Instant, level: f32, tall: f32) -> Div {
    const MANY: usize = 14;
    let at = if motion::is_reduced() { 0.4 } else { since.elapsed().as_secs_f32() };
    let bars = (0..MANY).map(|n| {
        let middle = (std::f32::consts::PI * (n as f32 + 1.) / (MANY as f32 + 1.)).sin();
        let sways = 0.5 + 0.5 * (at * 9. + n as f32 * 1.9).sin();
        let rest = 0.12 + 0.12 * crate::look::lit(n, MANY, at);
        let high = (rest + level * middle * (0.35 + 0.65 * sways)).min(1.);
        div().w(px(3.)).h(px(tall * high)).rounded_full().bg(rgb(VOICE))
    });
    div().flex().flex_none().items_center().gap(px(3.)).h(px(tall)).children(bars)
}

impl MeetingsWindow {
    fn field_of(&self, which: MicBox) -> &Entity<TextField> {
        match which {
            MicBox::Question => &self.question,
            MicBox::ToDo => &self.new_to_do,
            MicBox::Reply => &self.message,
        }
    }

    /// Where finished words arrive: `said` is empty when nothing was, or when it was cancelled. `submit`: with Return.
    fn words_for(&mut self, which: MicBox, said: String, submit: bool, window: &mut Window, cx: &mut Context<Self>) {
        // these are written up, or told apart, first
        match which {
            MicBox::ToDo if !said.trim().is_empty() => return self.said_to_do(&said, submit, window, cx),
            MicBox::Reply if !said.trim().is_empty() => return self.said_for_reply(said, window, cx),
            _ => {}
        }
        let field = self.field_of(which).clone();
        if !said.trim().is_empty() {
            let text = joined(field.read(cx).text(), &said);
            field.update(cx, |field, cx| field.put(&text, window, cx));
        }
        window.focus(&field.read(cx).focus_handle(cx), cx);
        match which {
            MicBox::Question if submit => self.ask_typed(window, cx),
            MicBox::ToDo if submit => self.add_to_do(window, cx),
            // they copy it and send it themselves
            MicBox::Question | MicBox::ToDo | MicBox::Reply => {}
        }
        cx.notify();
    }

    /// The mic in a box; while that box listens, what stops it and keeps the words.
    pub(super) fn mic_in(&self, which: MicBox, cx: &mut Context<Self>) -> Stateful<Div> {
        let meeting = self.going.is_some() || meeting::recording_now().is_some();
        let why = why_not(meeting, reply::is_dictating(), self.mic.as_ref(), which);
        let stops = why.is_none() && self.listens_in(which);
        let id = match which {
            MicBox::Question => "mic-question",
            MicBox::ToDo => "mic-to-do",
            MicBox::Reply => "mic-reply",
        };
        let (shape, colour) = if stops { (Icon::Stop, ON_VOICE.into()) } else { (Icon::Mic, INK_BODY) };
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded_full()
            .tooltip(tip(why.unwrap_or(if stops { "Stop and keep the words" } else { "Say it" })))
            // only the mic, not also a click on the box
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(why.is_some(), |d| d.opacity(0.4))
            .when(stops, |d| d.bg(rgb(VOICE)))
            .when(why.is_none() && !stops, |d| d.hover(|style| style.bg(rgba(SOFT))))
            .when(why.is_none(), |d| {
                d.press().on_click(cx.listener(move |this, _, window, cx| {
                    if stops { this.stop_mic(false, cx) } else { this.start_mic(which, window, cx) }
                }))
            })
            .child(icon(shape, 16., colour))
    }

    /// This box is being spoken into, or what was said is being read.
    pub(super) fn listens_in(&self, which: MicBox) -> bool {
        self.mic.as_ref().is_some_and(|say| say.into == which)
    }

    /// In place of the field that listens: their voice, and what was typed before. `hint` says what the keys do; without
    /// one it's one line.
    pub(super) fn hearing(&self, hint: &'static str, cx: &mut Context<Self>) -> Div {
        let row = div().flex().flex_1().min_w_0();
        let Some(say) = &self.mic else { return row };
        let field = self.field_of(say.into).read(cx);
        let typed = field.text().trim().to_string();
        // the box's keys still come to it, and nothing is typed
        let row = row.track_focus(&field.focus_handle(cx));
        let level = if say.reading { 0. } else { reply::level() };
        let says = if say.reading { "Reading what you said…" } else { "Listening…" };
        if hint.is_empty() {
            let bars = voice_bars(self.made, level, 20.);
            // the end of it, which is where they go on
            let words = if typed.is_empty() {
                quiet(says).truncate()
            } else {
                div().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_color(rgb(INK)).child(typed)
            };
            return row.items_center().h(px(28.)).gap(px(12.)).child(words.flex_1().min_w_0()).child(bars);
        }
        let hint = (!say.reading).then(|| quiet(hint).text_size(px(13.)));
        let says = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(says))
            .children(hint);
        let typed = (!typed.is_empty()).then(|| div().line_height(px(22.)).text_color(rgb(INK)).child(typed));
        row.flex_col()
            .gap(px(8.))
            .children(typed)
            .child(div().flex().items_center().gap(px(14.)).child(voice_bars(self.made, level, 30.)).child(says))
    }

    /// Listens for words for this box.
    pub(super) fn start_mic(&mut self, which: MicBox, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_mic();
        // a message written up already stays: it may be what's being said more of
        if !self.has_message() {
            self.drop_reply();
        }
        crate::hear::stop();
        reply::take_sent();
        reply::tell(reply::Now::Listening);
        wish(Wish::Say);
        if which != MicBox::Question {
            // the model's ready for when they stop talking
            crate::tidy::warm(voice_core::settings::Tidy::Mac);
        }
        self.mic = Some(Say { into: which, reading: false });
        window.focus(&self.field_of(which).read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// Enough was said: its words go in the box, and with `submit`, from its send button, they're sent.
    pub(super) fn stop_mic(&mut self, submit: bool, cx: &mut Context<Self>) {
        let Some(say) = &mut self.mic else { return };
        if submit {
            reply::sent();
        }
        if !std::mem::replace(&mut say.reading, true) {
            wish(Wish::EndReply { keep: true });
        }
        cx.notify();
    }

    /// Lets go of what's being said: nothing of it goes in the box.
    pub(super) fn drop_mic(&mut self) {
        if self.mic.take().is_some() {
            reply::take_sent();
            wish(Wish::EndReply { keep: false });
            self.mic_ended = Some(Instant::now());
        }
    }

    /// Return and Escape, while a box listens. False when the key wasn't for it.
    pub(super) fn mic_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "enter" if self.mic.is_some() => self.stop_mic(false, cx),
            "escape" if self.mic.is_some() => {
                self.drop_mic();
                cx.notify();
            }
            "escape" => return self.mic_ended.is_some_and(|at| at.elapsed() < SAME_KEY),
            _ => return false,
        }
        true
    }

    /// Called often: puts the words in the box once they're in.
    pub(super) fn tend_mic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(which) = self.mic.as_ref().map(|say| say.into) else { return };
        let field = self.field_of(which);
        if !self.fields().iter().any(|(shown, on)| *on && *shown == field) {
            self.drop_mic();
            return cx.notify();
        }
        // stopped some other way: the talk key, the pill, a meeting that began
        if reply::now() == reply::Now::Reading
            && let Some(say) = &mut self.mic
            && !std::mem::replace(&mut say.reading, true)
        {
            cx.notify();
        }
        let Some(said) = reply::take() else { return };
        self.mic = None;
        self.mic_ended = Some(Instant::now());
        self.words_for(which, said.unwrap_or_default(), reply::take_sent(), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whats_said_comes_after_whats_typed() {
        assert_eq!(joined("", " What did Riley say? "), "What did Riley say?");
        assert_eq!(joined("About the prices: ", "what did Riley say?"), "About the prices: what did Riley say?");
        assert_eq!(joined("Hi Riley,\n", "it’s ready."), "Hi Riley,\nit’s ready.");
        assert_eq!(joined("দাম", "কত?"), "দাম কত?");
        assert_eq!(joined("typed ", "  "), "typed ", "nothing was said, or it was cancelled");
    }

    #[test]
    fn one_box_listens_at_a_time_and_none_in_a_meeting_or_a_dictation() {
        let say = |reading| Say { into: MicBox::Question, reading };
        let why = |meeting, dictating, now: Option<&Say>| why_not(meeting, dictating, now, MicBox::Question);
        assert_eq!(why(false, false, None), None);
        assert!(why(true, false, None).is_some_and(|why| why.contains("meeting")));
        assert!(why(false, true, None).is_some_and(|why| why.contains("dictating")));
        assert_eq!(why(false, false, Some(&say(false))), None, "it can be stopped");
        assert!(why(false, false, Some(&say(true))).is_some(), "stopped already");
        assert!(why_not(false, false, Some(&say(false)), MicBox::ToDo).is_some());
    }
}
