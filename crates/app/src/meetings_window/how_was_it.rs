//! Under a summary: was it right?

use super::{
    MeetingsWindow,
    notes::Meeting,
    parts::{quiet, sign, still},
};
use crate::{
    feedback,
    look::{CLAY, HAIRLINE, INK_BODY, Icon, button, icon, rgb, rgba},
};
use gpui::{Context, Div, div, prelude::*, px};
use std::path::PathBuf;
use voice_core::feedback::{About, Wrong};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// Not good: what was wrong is asked.
    Bad,
    Thanks,
}

/// What they've said about a summary while its page is open.
#[derive(Default)]
pub struct Rating(Option<(PathBuf, Said)>);

impl MeetingsWindow {
    fn rate(&mut self, said: Said, cx: &mut Context<Self>) {
        let Some(path) = self.shown().map(|meeting| meeting.path.clone()) else { return };
        if said == Said::Thanks {
            feedback::told_about(&path);
        }
        self.rating.0 = Some((path, said));
        cx.notify();
    }

    pub(super) fn how_was_it(&self, meeting: &Meeting, cx: &mut Context<Self>) -> Option<Div> {
        let said = self.rating.0.as_ref().filter(|(path, _)| *path == meeting.path).map(|(_, said)| *said);
        if said != Some(Said::Thanks) && !feedback::asks_about(&meeting.path) {
            return None;
        }
        let line = div().flex().flex_wrap().items_center().gap(px(6.)).min_h(px(30.)).text_size(px(13.));
        let line = match said {
            None => line
                .child(quiet("Was this summary right?").pr(px(4.)))
                .child(
                    still(sign("summary-good", Icon::Good, 28., "Yes"))
                        .on_click(cx.listener(|this, _, _, cx| this.rate(Said::Thanks, cx))),
                )
                .child(
                    still(sign("summary-bad", Icon::Bad, 28., "No"))
                        .on_click(cx.listener(|this, _, _, cx| this.rate(Said::Bad, cx))),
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
                line.child(div().w_full().text_color(rgb(INK_BODY)).child("What went wrong?"))
                    .children(choices)
                    .child(quiet(note).w_full())
            }
            Some(Said::Thanks) => line.child(icon(Icon::Check, 14., CLAY)).child(quiet("Thanks!")),
        };
        Some(line.pt(px(12.)).border_t_1().border_color(rgba(HAIRLINE)))
    }
}
