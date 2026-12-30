// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! On Home, that a new version is out, until they get it or say not now.

use super::{MeetingsWindow, parts::offer};
use crate::{
    look::{CLAY, Icon, button, icon},
    quitting, settings,
    updates::{self, News},
};
use gpui::{Context, Div, prelude::*, px};

impl MeetingsWindow {
    pub(super) fn look_at_updates(&mut self, cx: &mut Context<Self>) {
        let news = updates::news();
        if self.news == news {
            return;
        }
        self.news = news;
        self.new_version = match news {
            News::New(version) | News::Ready(version) => Some(version).filter(|version| updates::is_told(*version)),
            // one coming by itself is said once it's here
            News::Getting(version) => self.getting_update.then_some(version),
            // still there while it's looked for again
            News::Looking => return,
            _ => None,
        };
        cx.notify();
    }

    /// Not while notes are being taken: it would have to close.
    pub(super) fn update_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let version = self.new_version.filter(|_| self.going.is_none())?;
        let later = button("update-later", "Not now", false).h(px(32.)).on_click(cx.listener(move |this, _, _, cx| {
            this.new_version = None;
            let mut saved = settings::load();
            saved.not_now_to = Some(version.to_string());
            this.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
            cx.notify();
        }));
        let sign = icon(Icon::Download, 16., CLAY).into_any_element();
        match self.news {
            News::Getting(_) => {
                let what = format!("Loudpaper {version} is on its way");
                return Some(offer(sign, what, "Go on as you were. It says here when it’s ready", []));
            }
            News::Ready(_) => {
                let restart =
                    button("update-restart", "Restart to update", true).on_click(|_, _, _| quitting::restart());
                let what = format!("Loudpaper {version} is ready");
                let note = "Restart now, or it goes in place the next time you quit";
                return Some(offer(sign, what, note, [later, restart]));
            }
            _ => {}
        }
        let by_itself = updates::place::can_get(version);
        // on its way by hand: Loudpaper can't be replaced while it runs
        if self.getting_update && !by_itself {
            let quit = button("update-quit", "Quit Loudpaper", true).on_click(|_, _, _| quitting::completely());
            let what = "Downloaded? Quit, then drag the new one into Applications";
            return Some(offer(sign, what, "If macOS stops it, click Open Anyway, as the first time", [quit]));
        }
        let get = button("update-get", "Get it", true).on_click(cx.listener(move |this, _, _, cx| {
            this.getting_update = true;
            updates::get(version);
            cx.notify();
        }));
        let what = format!("Loudpaper {version} is out");
        let note = match by_itself {
            true => "It downloads while you go on, then asks you to restart",
            false => "Download it, and Loudpaper shows you how to put it in place",
        };
        Some(offer(sign, what, note, [later, get]))
    }
}
