//! Ways to a Gemini key outside Settings: an offer on Home until there's a key or it's closed, and a button on a meeting
//! that has no summary. Both open Settings where the key is pasted.

use super::{MeetingsWindow, parts::offer};
use crate::{
    gemini,
    look::{CLAY, Icon, button, icon},
    preferences, settings,
};
use gpui::{Context, Div, Stateful, Window, prelude::*, px};

impl MeetingsWindow {
    pub(super) fn gemini_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.gemini_card_closed || gemini::chosen() {
            return None;
        }
        let later = button("gemini-later", "Not now", false).h(px(32.)).on_click(cx.listener(|this, _, _, cx| {
            this.gemini_card_closed = true;
            let mut saved = settings::load();
            saved.gemini_card_closed = true;
            this.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
            cx.notify();
        }));
        let add = button("gemini-add", "Add key", true)
            .on_click(cx.listener(|this, _, window, cx| this.ask_for_key(window, cx)));
        Some(offer(
            icon(Icon::Points, 16., CLAY).into_any_element(),
            "Get summaries and answers with your Gemini key",
            "No download. Your meetings’ words go to Google",
            [later, add],
        ))
    }

    /// On a meeting without a summary: to add a key, or to change the one that didn't do.
    pub(super) fn key_button(&self, failed: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let label = match gemini::chosen() {
            false => "Use my Gemini key",
            true if failed => "Change key",
            true => return None,
        };
        Some(
            button("summary-key", label, false)
                .on_click(cx.listener(|this, _, window, cx| this.ask_for_key(window, cx))),
        )
    }

    fn ask_for_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(preferences::Page::Meetings, window, cx);
        self.settings.update(cx, |settings, cx| settings.ask_for_key(cx));
    }
}
