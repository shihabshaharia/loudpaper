// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Floating over a summary's page: was it right?

use super::{
    MeetingsWindow,
    notes::Meeting,
    parts::{quiet, raised, sign, still},
};
use crate::{
    feedback,
    look::{CLAY, INK_BODY, Icon, button, icon, rgb},
    motion,
};
use gpui::{Animation, AnimationExt, AnyElement, Context, div, ease_out_quint, prelude::*, px};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use voice_core::feedback::{About, Wrong};

/// How long the thanks stay.
const THANKS_FOR: Duration = Duration::from_millis(2_200);
/// How long it takes to come up, and from how far below.
const COMES: Duration = Duration::from_millis(260);
const RISES: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// Not good: what was wrong is asked.
    Bad,
    Thanks,
}

/// What they've said about a summary while its page is open.
#[derive(Default)]
pub struct Rating(Option<(PathBuf, Said, Instant)>);

impl Rating {
    /// Whether the thanks have been there long enough, and go now.
    pub fn fades(&mut self) -> bool {
        self.0.take_if(|(_, said, at)| *said == Said::Thanks && at.elapsed() >= THANKS_FOR).is_some()
    }
}

impl MeetingsWindow {
    fn rate(&mut self, said: Said, cx: &mut Context<Self>) {
        let Some(path) = self.shown().map(|meeting| meeting.path.clone()) else { return };
        if said == Said::Thanks {
            feedback::told_about(&path);
        }
        self.rating.0 = Some((path, said, Instant::now()));
        cx.notify();
    }

    /// They'd rather not say: this summary isn't asked about again.
    fn no_rating(&mut self, cx: &mut Context<Self>) {
        if let Some(meeting) = self.shown() {
            feedback::told_about(&meeting.path);
        }
        self.rating.0 = None;
        cx.notify();
    }

    /// Once the summary is all there, until they've said or closed it.
    pub(super) fn how_was_it(&self, meeting: &Meeting, cx: &mut Context<Self>) -> Option<AnyElement> {
        let writing = crate::local_notes::is_writing(&meeting.path);
        if self.summary.is_none() || writing || self.awaiting.is_some() || self.flows() {
            return None;
        }
        let said = self.rating.0.as_ref().filter(|(path, ..)| *path == meeting.path).map(|(_, said, _)| *said);
        if said != Some(Said::Thanks) && !feedback::asks_about(&meeting.path) {
            return None;
        }
        let close = still(sign("summary-unrated", Icon::Close, 28., "Don’t ask"))
            .on_click(cx.listener(|this, _, _, cx| this.no_rating(cx)));
        let line = || div().flex().items_center().gap(px(4.));
        let float = raised(20.).max_w_full().text_size(px(13.));
        let float = match said {
            None => float.pl(px(16.)).pr(px(6.)).py(px(5.)).child(
                line()
                    .child(div().pr(px(6.)).text_color(rgb(INK_BODY)).child("Was this summary right?"))
                    .child(
                        still(sign("summary-good", Icon::Good, 28., "Yes"))
                            .on_click(cx.listener(|this, _, _, cx| this.rate(Said::Thanks, cx))),
                    )
                    .child(
                        still(sign("summary-bad", Icon::Bad, 28., "No"))
                            .on_click(cx.listener(|this, _, _, cx| this.rate(Said::Bad, cx))),
                    )
                    .child(close),
            ),
            Some(Said::Bad) => {
                let choices = Wrong::SUMMARY.into_iter().enumerate().map(|(n, wrong)| {
                    let choice =
                        button("summary-wrong", wrong.label(), false).on_click(cx.listener(move |this, _, _, cx| {
                            feedback::report(About::Summary, wrong);
                            this.rate(Said::Thanks, cx);
                        }));
                    // told apart by what's around them
                    div().id(("wrong", n)).flex_none().child(choice)
                });
                let note = "Opens GitHub, where anyone can read what you post. You need a free account.";
                float
                    .gap(px(8.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .pt(px(8.))
                    .pb(px(14.))
                    .child(
                        line()
                            .justify_between()
                            .child(div().text_color(rgb(INK_BODY)).child("What went wrong?"))
                            .child(close),
                    )
                    .child(div().flex().flex_wrap().gap(px(6.)).pr(px(8.)).children(choices))
                    .child(quiet(note).pr(px(8.)))
            }
            Some(Said::Thanks) => float
                .px(px(16.))
                .py(px(10.))
                .child(line().gap(px(7.)).child(icon(Icon::Check, 14., CLAY)).child(quiet("Thanks!"))),
        };
        if motion::is_reduced() {
            return Some(float.into_any_element());
        }
        let comes = Animation::new(COMES).with_easing(ease_out_quint());
        let float = float
            .with_animation("summary-rating", comes, |float, part| float.opacity(part).top(px((1. - part) * RISES)));
        Some(float.into_any_element())
    }
}
