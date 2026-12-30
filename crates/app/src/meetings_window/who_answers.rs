// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Who answers what's asked, as one small button in the Ask box: only the one chosen shows, and the others are in the
//! list it opens. And what can be asked next, under an answer.

use super::{
    MeetingsWindow, Menu, Page,
    ask::By,
    parts::{menu_line, over, quiet, raised, rule, still, tip},
    suggested, weave,
};
use crate::{
    chats::Chat,
    look::{CLAY, INK, INK_BODY, INK_QUIET, Icon, LINE, LINE_POINTED, SOFT, icon, rgb, rgba},
    own_ai, settings,
};
use gpui::{AnyElement, Context, Div, FontWeight, div, prelude::*, px};
use voice_core::settings::OwnAi;

/// How wide the button may be.
const WIDEST: f32 = 200.;

/// What an answer is often followed by; the first not when it has things to do already.
const NEXT: [&str; 3] = ["Turn this into action items", "Write a follow-up email", "What’s still open?"];

impl MeetingsWindow {
    /// The one that answers, and with `up` the list over it: there's no room under a box at the bottom. `small`: only its
    /// sign, for a low box.
    pub(super) fn who_button(
        &self,
        all: Vec<By>,
        by: By,
        up: bool,
        small: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if all.len() < 2 {
            return None;
        }
        let open = self.menu == Some(Menu::Who);
        let button = still(div().id("who"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .map(|d| match small {
                true => d.h(px(28.)).px(px(7.)).ml(px(-8.)).gap(px(3.)).when(open, |d| d.bg(rgba(SOFT))),
                false => d.h(px(30.)).max_w(px(WIDEST)).pl(px(10.)).pr(px(8.)).border_1().border_color(rgba(if open {
                    LINE_POINTED
                } else {
                    LINE
                })),
            })
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(INK))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(SOFT)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle(Menu::Who, cx);
                // they go on typing
                this.focus_question(window, cx);
            }))
            .child(by.sign(if small { 15. } else { 14. }))
            .when(!small, |d| {
                d.child(div().min_w_0().truncate().child(by.name()))
                    .children(Self::model_name(by).map(|name| quiet(name).text_size(px(13.))))
            })
            .child(icon(Icon::Down, 12., INK_QUIET));
        let button = button.when(!open, |d| d.tooltip(tip("Who answers, and with which model")));
        let menu = open.then(|| {
            let mut lines = Vec::new();
            for (n, one) in all.into_iter().enumerate() {
                lines.push(self.one_who(n, one, one == by, cx));
                if let By::Own(ai) = one {
                    lines.push(self.models(n, ai, one == by, cx));
                }
            }
            let more = menu_line("who-more", Icon::Plug, "Connect another app", false)
                .on_click(cx.listener(|this, _, window, cx| this.go(Page::AiApps, window, cx)));
            let list = raised(14.).absolute().left_0().w(px(290.)).p(px(5.)).children(lines).child(rule()).child(more);
            over(if up { list.bottom(px(36.)) } else { list.top(px(36.)) })
        });
        Some(div().relative().flex_none().child(button).children(menu).into_any_element())
    }

    /// Under one of theirs that answers here: its models, one click for both.
    fn models(&self, n: usize, ai: OwnAi, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let (all, chosen) = (own_ai::models(ai), own_ai::model(ai));
        let one = |(m, model): (usize, own_ai::Model), cx: &mut Context<Self>| {
            let on = on && model.id == chosen;
            still(div().id(("model", n * 100 + m)))
                .px(px(9.))
                .py(px(2.))
                .rounded_full()
                .border_1()
                .border_color(if on { rgb(CLAY) } else { rgba(LINE) })
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(rgb(if on { INK } else { INK_BODY }))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(SOFT)))
                .child(model.name)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.menu = None;
                    this.answer_with(ai, model.id.clone(), cx);
                    this.focus_question(window, cx);
                }))
        };
        let chips: Vec<_> = all.into_iter().enumerate().map(|model| one(model, cx)).collect();
        div()
            .flex()
            .flex_wrap()
            .gap(px(5.))
            .pl(px(36.))
            .pr(px(8.))
            .pt(px(2.))
            .pb(px(8.))
            .children(chips)
            .into_any_element()
    }

    fn answer_with(&mut self, ai: OwnAi, model: Option<String>, cx: &mut Context<Self>) {
        let mut saved = settings::load();
        *saved.model_of(ai) = model;
        match settings::save(&saved) {
            Ok(()) => self.answered_by(By::Own(ai), cx),
            Err(error) => {
                self.problem = Some(format!("Couldn’t save it: {error}"));
                cx.notify();
            }
        }
    }

    /// The model the one that answers was told to use, in a word; nothing when it's the usual one.
    fn model_name(by: By) -> Option<String> {
        let By::Own(ai) = by else { return None };
        let chosen = own_ai::model(ai)?;
        let name =
            own_ai::models(ai).into_iter().find(|model| model.id.as_ref() == Some(&chosen)).map(|model| model.name);
        Some(name.unwrap_or(chosen))
    }

    fn one_who(&self, n: usize, one: By, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().truncate().text_color(rgb(INK)).child(one.name()))
            .child(quiet(one.where_to(crate::gemini::chosen())).text_size(px(12.)).line_height(px(16.)));
        div()
            .id(("one-who", n))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .text_size(px(14.))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(SOFT)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.menu = None;
                this.answered_by(one, cx);
                this.focus_question(window, cx);
            }))
            .child(one.sign(16.))
            .child(words)
            .child(icon(Icon::Check, 14., CLAY).opacity(if on { 1. } else { 0. }))
            .into_any_element()
    }

    /// Under the last answer: what to ask next, one click each. Not for one that answers elsewhere, which doesn't know
    /// what "this" is.
    pub(super) fn asks_next(&self, chat: &Chat, cx: &mut Context<Self>) -> Option<Div> {
        let last = chat.turns.last()?;
        let lines: Vec<_> = last.reply.as_ref()?.text.lines().filter_map(weave::line).collect();
        let has_to_dos = !suggested::found(&last.question, &lines).is_empty();
        if !self.can_go_on_chatting() || matches!(self.by(), By::App(_)) {
            return None;
        }
        let new = NEXT
            .into_iter()
            .skip(usize::from(has_to_dos))
            .filter(|ask| !chat.turns.iter().any(|turn| turn.question == *ask));
        let asks: Vec<_> = new.enumerate().map(|(n, ask)| self.asks(n, ask.to_string(), cx)).collect();
        (!asks.is_empty()).then(|| div().flex().flex_wrap().gap(px(6.)).text_color(rgb(INK_BODY)).children(asks))
    }
}
