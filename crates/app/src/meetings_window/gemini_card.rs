// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Ways outside Settings to have the summaries written by their own Claude or Codex, or with a Gemini key: an offer on
//! Home until one is chosen or it's closed, and a button on a meeting that has no summary. Both open Settings.

use super::{MeetingsWindow, parts::offer};
use crate::{
    local_notes::{self, Writer},
    look::{CLAY, Icon, button, icon},
    own_ai, preferences, settings,
};
use gpui::{Context, Div, Stateful, Window, prelude::*, px};
use voice_core::settings::OwnAi;

impl MeetingsWindow {
    pub(super) fn gemini_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.gemini_card_closed || local_notes::writer() != Writer::Mac {
            return None;
        }
        let later = button("gemini-later", "Not now", false).h(px(32.)).on_click(cx.listener(|this, _, _, cx| {
            this.gemini_card_closed = true;
            let mut saved = settings::load();
            saved.gemini_card_closed = true;
            this.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
            cx.notify();
        }));
        let there: Vec<_> = OwnAi::ALL.into_iter().filter(|ai| self.ai.has(own_ai::app(*ai))).collect();
        let (what, note, label) = match there[..] {
            [] => (
                "Get summaries and answers with your Gemini key".to_string(),
                "No download. Your meetings’ words go to Google".to_string(),
                "Add key",
            ),
            [ai] => (
                format!("Let your {} write summaries and answer", own_ai::name(ai)),
                format!("No key, no download. Your meetings’ words go to {}", own_ai::company(ai)),
                "Choose",
            ),
            _ => (
                "Let your Claude or Codex write summaries and answer".into(),
                "No key, no download. Your meetings’ words go to the one you choose".into(),
                "Choose",
            ),
        };
        let own = !there.is_empty();
        let add = button("gemini-add", label, true).on_click(cx.listener(move |this, _, window, cx| {
            if own { this.show_settings(preferences::Page::Meetings, window, cx) } else { this.ask_for_key(window, cx) }
        }));
        Some(offer(icon(Icon::Points, 16., CLAY).into_any_element(), what, note, [later, add]))
    }

    /// On a meeting without a summary: to add a key, or to change the one that didn't do.
    pub(super) fn key_button(&self, failed: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let label = match local_notes::writer() {
            Writer::Gemini if failed => "Change key",
            Writer::Own(_) if failed => return Some(self.other_writer(cx)),
            Writer::Gemini | Writer::Own(_) => return None,
            Writer::Mac if OwnAi::ALL.into_iter().any(|ai| self.ai.has(own_ai::app(ai))) => {
                return Some(self.other_writer(cx));
            }
            Writer::Mac => "Use my Gemini key",
        };
        Some(
            button("summary-key", label, false)
                .on_click(cx.listener(|this, _, window, cx| this.ask_for_key(window, cx))),
        )
    }

    fn other_writer(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        button("summary-writer", "Choose who writes it", false)
            .on_click(cx.listener(|this, _, window, cx| this.show_settings(preferences::Page::Meetings, window, cx)))
    }

    fn ask_for_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(preferences::Page::Meetings, window, cx);
        self.settings.update(cx, |settings, cx| settings.ask_for_key(cx));
    }
}
