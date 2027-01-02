// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Choosing who answers what's asked here, this Mac or their own Claude or Codex ([`crate::own_ai`]), stopping one that's
//! answering, and "Check Slack" beside an action item.

use super::{
    MeetingsWindow,
    ai::app_sign,
    parts::{answer_to_come, quiet, still, working},
    to_do::{Item, stem},
};
use crate::{
    look::{CLAY, INK, INK_BODY, INK_QUIET, LINE, Press, SOFTER, app_icon, button, rgb, rgba},
    motion,
    own_ai::{self, Found, Promised},
    settings,
};
use gpui::{AnyElement, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px};
use std::time::Instant;
use voice_core::settings::OwnAi;
use voice_notes::{day::Day, to_do::Step};

type Cx<'a> = Context<'a, MeetingsWindow>;

/// What was looked up in Slack since the window opened: None while it's looking.
#[derive(Default)]
pub(super) struct Slack(Vec<(Step, Option<Result<Found, String>>)>);

fn link(id: impl Into<gpui::ElementId>, says: &'static str) -> Stateful<Div> {
    still(div().id(id))
        .flex_none()
        .text_size(px(13.))
        .text_color(rgb(INK_QUIET))
        .press()
        .role(gpui::Role::Link)
        .aria_label(says)
        .cursor_pointer()
        .hover(|style| style.text_color(rgb(CLAY)))
        .child(says)
}

impl MeetingsWindow {
    /// Who answers, to choose, and what that means for where their meetings go. Nothing where neither is installed.
    pub(super) fn who_answers(&self, cx: &mut Cx) -> Option<Div> {
        let there: Vec<OwnAi> = OwnAi::ALL.into_iter().filter(|ai| self.ai.has(own_ai::app(*ai))).collect();
        let by = own_ai::answers_by();
        if there.is_empty() && by.is_none() {
            return None;
        }
        let one = |ai: Option<OwnAi>, cx: &mut Cx| {
            let (id, says, sign): (_, _, AnyElement) = match ai {
                None => ("answers-here", "Loudpaper", app_icon(14.).into_any_element()),
                Some(OwnAi::Claude) => ("answers-claude", "Claude", app_sign(own_ai::app(OwnAi::Claude), 14.)),
                Some(OwnAi::Codex) => ("answers-codex", "Codex", app_sign(own_ai::app(OwnAi::Codex), 14.)),
            };
            let chosen = by == ai;
            still(div().id(id))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(if chosen { rgb(CLAY) } else { rgba(LINE) })
                .text_size(px(13.))
                .text_color(rgb(if chosen { INK } else { INK_BODY }))
                .press()
                .hover(|style| style.bg(rgba(SOFTER)))
                .child(sign)
                .child(says)
                .on_click(cx.listener(move |this, _, _, cx| this.answer_by(ai, cx)))
        };
        let choices: Vec<_> = [None].into_iter().chain(there.iter().copied().map(Some)).map(|ai| one(ai, cx)).collect();
        // for each there is, read before it's chosen as well
        let means = match by {
            Some(ai) => vec![own_ai::about(ai)],
            None => there.iter().map(|ai| own_ai::about(*ai)).collect(),
        };
        let slack = "“Check Slack” beside an action item lets Claude search the Slack connected to it, private messages \
                     too. Only when you click it, and it can’t send anything.";
        let slack = there.contains(&OwnAi::Claude).then(|| slack.to_string());
        let line = |says: String| quiet(says).text_size(px(12.)).line_height(px(17.)).max_w(px(460.));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(quiet("Who answers").text_size(px(13.)).mr(px(4.)))
                        .children(choices),
                )
                .children(means.into_iter().chain(slack).map(line)),
        )
    }

    pub(super) fn answer_by(&mut self, ai: Option<OwnAi>, cx: &mut Cx) {
        let mut saved = settings::load();
        saved.answers_by = ai;
        self.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
        cx.notify();
    }

    /// While an answer is worked out: by whom, and the way to stop it when it's not Loudpaper.
    pub(super) fn stop_answer(&self, id: usize, cx: &mut Cx) -> AnyElement {
        button("stop-asking", "Stop", false)
            .id(("stop-asking", id))
            .on_click(cx.listener(|_, _, _, cx| {
                own_ai::stop_asking();
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn thinking(&self, id: usize, by: Option<OwnAi>, since: Instant, cx: &mut Cx) -> AnyElement {
        let stop = by.map(|_| self.stop_answer(id, cx));
        let what = by.map_or("Thinking".into(), |by| format!("{} is reading your meetings", own_ai::name(by)));
        answer_to_come(working(what, since, motion::beat(self.made)).children(stop), motion::beat(self.made))
    }

    /// Under an action item from a meeting: the way to look for it in Slack, and what was found. Only once Claude was chosen
    /// to answer. It never ticks anything.
    pub(super) fn slack_line(&self, n: usize, item: &Item, cx: &mut Cx) -> Option<Div> {
        let step = (item.meeting.clone()?, item.text.clone());
        if item.done.is_some() || own_ai::answers_by() != Some(OwnAi::Claude) {
            return None;
        }
        let looked = self.slack.0.iter().find(|(of, _)| *of == step).map(|(_, found)| found);
        let row = div().flex().flex_wrap().items_baseline().gap_x(px(10.)).pt(px(6.)).text_size(px(13.));
        let check = |says| {
            link(("check-slack", n), says).on_click(cx.listener(move |this, _, _, cx| this.look_in_slack(n, cx)))
        };
        let says = |head: &'static str, why: &str| {
            let head = div().font_weight(FontWeight::MEDIUM).text_color(rgb(INK_BODY)).child(head);
            row_words(head, why)
        };
        let see = |link_to: &String| {
            let to = link_to.clone();
            // only ever a message in Slack: checked when it was found
            link(("see-in-slack", n), "See the message").on_click(move |_, _, cx| cx.open_url(&to))
        };
        Some(match looked {
            None => row.child(check("Check Slack")),
            Some(None) => row.child(quiet("Claude is looking in Slack…").text_size(px(13.))).child(
                link(("stop-slack", n), "Stop").on_click(cx.listener(|_, _, _, cx| {
                    own_ai::stop_asking();
                    cx.notify();
                })),
            ),
            Some(Some(Err(why))) => row.child(quiet(why.clone()).text_size(px(13.))).child(check("Try again")),
            Some(Some(Ok(Found::Done { why, link }))) => {
                row.child(says("Looks done.", why)).child(see(link)).child(check("Check again"))
            }
            Some(Some(Ok(Found::Nothing { why }))) => {
                row.child(says("Nothing in Slack yet.", why)).child(check("Check again"))
            }
            Some(Some(Ok(Found::Unsure { why, link }))) => {
                row.child(says("Not sure.", why)).children(link.as_ref().map(see)).child(check("Check again"))
            }
        })
    }

    fn look_in_slack(&mut self, n: usize, cx: &mut Cx) {
        let Some(item) = self.to_do.items.get(n) else { return };
        let Some(of) = item.meeting.clone() else { return };
        let step = (of, item.text.clone());
        if self.slack.0.iter().any(|(other, found)| *other == step && found.is_none()) {
            return;
        }
        let meeting = self.meetings.iter().find(|meeting| stem(meeting) == step.0);
        let on = meeting.map(|meeting| {
            let (year, month, day) = Day(meeting.at().minutes().div_euclid(24 * 60)).to_civil();
            format!("{year}-{month:02}-{day:02}")
        });
        let promised = Promised {
            by: item.waits().then(|| item.to.clone()).flatten(),
            to: if item.waits() { None } else { item.to.clone() },
            what: item.text.clone(),
            said: item.said.as_ref().map(|(_, said)| said.clone()),
            on,
        };
        self.slack.0.retain(|(other, _)| *other != step);
        self.slack.0.push((step.clone(), None));
        let looking = cx.background_executor().spawn(async move { own_ai::check_slack(&promised) });
        cx.spawn(async move |this, cx| {
            let found = looking.await;
            // the window may have closed meanwhile
            let _ = this.update(cx, |this, cx| {
                if let Some((_, waits)) = this.slack.0.iter_mut().find(|(other, _)| *other == step) {
                    *waits = Some(found);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// On lines of its own, above what can be clicked.
fn row_words(head: Div, why: &str) -> Div {
    let why = quiet(SharedString::from(why.to_string())).text_size(px(13.)).line_height(px(18.));
    div().w_full().min_w_0().flex().flex_col().child(head).child(why)
}
