// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! On Home, the models still coming: until they're in, nothing said can be read. How far they are, or why one didn't come,
//! with a way to try again.

use super::{
    MeetingsWindow,
    parts::{SHARE_WIDTH, offer, share_bar},
};
use crate::{
    fetch::{self, Pack, Status},
    look::{CLAY, Icon, RED, button, icon},
    settings,
};
use gpui::{Context, Div, prelude::*, px};

impl MeetingsWindow {
    pub(super) fn look_at_models(&mut self, cx: &mut Context<Self>) {
        let status = fetch::fetcher().map(fetch::Fetcher::status).unwrap_or_default();
        // a new percent is news, a new byte isn't
        let shown = |status: &Status| (status.line(), status.waiting.clone(), status.failures.clone(), status.offline);
        if shown(&status) != shown(&self.fetching) {
            self.fetching = status;
            cx.notify();
        }
    }

    pub(super) fn fetch_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let saved = settings::load();
        let wanted = fetch::wanted(&saved);
        // one that failed first: nothing else says so
        if let Some((pack, why)) = self.fetching.failures.iter().find(|(pack, _)| wanted.contains(pack)).cloned() {
            let again = button("fetch-again", "Try again", true).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(fetcher) = fetch::fetcher() {
                    fetcher.again(pack);
                }
                this.look_at_models(cx);
            }));
            let what = format!("{} couldn’t be downloaded", pack.name());
            return Some(offer(icon(Icon::Warn, 16., RED).into_any_element(), what, sentence(&why), [again]));
        }
        if self.fetching.offline {
            let note = "Your downloads go on by themselves once it’s back";
            return Some(offer(icon(Icon::Download, 16., CLAY).into_any_element(), "No internet", note, []));
        }
        let (pack, done, total) = self.fetching.fetching.filter(|(pack, ..)| wanted.contains(pack))?;
        let line = self.fetching.line()?;
        let note = note(pack, fetch::can_read_some(saved.languages()));
        let share = done as f32 / total.max(1) as f32;
        let card = offer(icon(Icon::Download, 16., CLAY).into_any_element(), format!("Downloading {line}"), note, []);
        Some(card.child(share_bar(share).mx(px(8.)).mb(px(8.)).w(px(SHARE_WIDTH))))
    }
}

/// `words` with a capital at the start.
fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// What waits for `pack`, and what doesn't.
fn note(pack: Pack, reads_some: bool) -> &'static str {
    match pack {
        Pack::Summaries => "Summaries start once it’s in. Everything else works meanwhile",
        // an update's new model, or one chosen in place of it
        Pack::English | Pack::Parakeet if reads_some => "English works meanwhile, with the model you have",
        _ if reads_some => "Your other languages work meanwhile",
        _ => "Dictation and meeting notes start working once it’s in",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_has_to_wait() {
        assert!(note(Pack::English, false).starts_with("Dictation and meeting notes"));
        assert!(note(Pack::English, true).starts_with("English works meanwhile"));
        assert!(note(Pack::Bangla, true).contains("other languages work"));
        assert_eq!(sentence("no connection"), "No connection");
        assert_eq!(sentence(""), "");
        assert!(note(Pack::Summaries, true).starts_with("Summaries"));
    }
}
