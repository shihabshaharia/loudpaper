// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The list of microphones to choose from, which opens from the pill and from the meeting bar.

use crate::{
    look::{GOOD, Icon, LIGHT_QUIET, VOICE, dark, icon},
    mic::Microphone,
};
use gpui::{App, Div, div, prelude::*, px, rgb, rgba};
use std::rc::Rc;

pub const WIDTH: f32 = 260.;
/// How many lights the level under it has.
const LIGHTS: usize = 14;

/// `chosen`: the one ticked, by name. `level`: how loud the one in use is, 0 to 1, while it's listening.
pub fn draw(
    microphones: &[Microphone],
    chosen: Option<&str>,
    level: Option<f32>,
    pick: impl Fn(String, &mut App) + 'static,
) -> Div {
    let pick = Rc::new(pick);
    let rows = microphones.iter().enumerate().map(|(n, microphone)| {
        let (name, pick) = (microphone.name.clone(), pick.clone());
        let check = if chosen == Some(name.as_str()) { 1. } else { 0. };
        let note = microphone.note().map(|note| div().text_size(px(12.)).text_color(rgb(LIGHT_QUIET)).child(note));
        let label = div().truncate().child(microphone.label().to_string());
        div()
            .id(("microphone", n))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(9.))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(0xffffff14)))
            .on_click(move |_, _, cx| pick(name.clone(), cx))
            .child(icon(Icon::Check, 14., GOOD).opacity(check))
            .child(div().flex().flex_col().flex_1().min_w_0().child(label).children(note))
    });
    let none = microphones.is_empty().then(|| div().px(px(10.)).py(px(7.)).child("None plugged in"));
    let level = level.map(|level| {
        let lit = (level * LIGHTS as f32).round() as usize;
        div().flex().gap(px(2.)).pt(px(6.)).pb(px(10.)).pl(px(32.)).pr(px(10.)).children((0..LIGHTS).map(|n| {
            let colour = if n < lit { rgb(VOICE) } else { rgba(0xffffff26) };
            div().flex_1().h(px(4.)).rounded_full().bg(colour)
        }))
    });
    let heading =
        div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_size(px(12.)).text_color(rgb(LIGHT_QUIET)).child("Microphone");
    dark(16.)
        .flex_col()
        .w(px(WIDTH))
        .p(px(4.))
        .text_size(px(13.))
        .line_height(px(17.))
        .child(heading)
        .children(none)
        .child(div().id("microphones").max_h(px(300.)).overflow_y_scroll().children(rows))
        .children(level)
}
