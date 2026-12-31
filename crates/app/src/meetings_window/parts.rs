// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The pieces the window's pages are made of.

use super::{
    field::TextField,
    weave::{Kind, Line},
};
use crate::look::{
    CARD, CLAY, DIMMED, HAIRLINE, INK, INK_BODY, INK_QUIET, Icon, LINE, Press, RED, SOFT, SOFTER, Shade, TITLE_FONT,
    WARNING, WARNING_INK, YOURS, bars, button, icon, lifted, lit, quiet_button, rgb, rgba,
};
use crate::motion;
use gpui::{
    AnyElement, AnyView, App, ClickEvent, Div, ElementId, Entity, Focusable, FontWeight, HighlightStyle, MouseButton,
    MouseDownEvent, Render, SharedString, Stateful, StyledText, Window, deferred, div, linear_color_stop,
    linear_gradient, prelude::*, px, relative,
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

/// A summary that was just written flows in as an answer does, a few words a frame: this many milliseconds a word, and
/// all of it within the longest, however long it is.
const A_WORD: u64 = 8;
const ALL_WORDS: std::ops::RangeInclusive<u64> = 200..=600;
/// Behind words that were searched for.
const MARKED: Shade = Shade(0xf1cdbdff, 0x8a4a2fff);

/// Lines still to come, and the light that runs over them, which fades out at both its ends.
const TO_COME: Shade = Shade(0x3d3d3a1a, 0xffffff1c);
const LIGHT: Shade = Shade(0xc6613f66, 0xe8a78d80);
const NO_LIGHT: Shade = Shade(0xc6613f00, 0xe8a78d00);
/// The light crosses a line in this many seconds, and its next round begins after a rest of a third of that.
const CROSSES: f32 = 1.3;
/// How long something takes is told from here on.
const LONG: Duration = Duration::from_secs(3);

/// The widest the words on a page get.
pub const COLUMN: f32 = 640.;

/// The side of the window, and the bar at the top of a page.
pub const SIDE_WIDTH: f32 = 232.;
pub const TOP: f32 = 48.;

/// Puts the cursor in `field`, for a click anywhere in its box.
pub fn focus_on(field: &Entity<TextField>, cx: &App) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
    let focus = field.read(cx).focus_handle(cx);
    move |_, window, cx| {
        window.focus(&focus, cx);
        // or the click gives the keys to what's around it
        window.prevent_default();
    }
}

/// Bars with a light running along them: something is being worked on. `at` as [`motion::beat`] says.
pub fn at_work(at: f32) -> Div {
    bars([6., 11., 14., 8.].into_iter().enumerate().map(|(n, height)| {
        let lit = lit(n, 4, at);
        let mut colour = rgb(CLAY);
        colour.a = 0.35 + 0.65 * lit;
        (motion::mix(4., height, lit), colour)
    }))
}

/// What's being worked on, and for how long already, once that's a while.
pub fn working(what: String, since: Instant, at: f32) -> Div {
    let passed = since.elapsed();
    let long = (passed >= LONG).then(|| quiet(so_long(passed.as_secs())).text_size(px(13.)));
    let words = div().flex().items_center().gap(px(10.)).text_size(px(14.)).text_color(rgb(INK));
    words.child(at_work(at)).child(what).children(long)
}

/// "12 s", "1 min 5 s"
fn so_long(seconds: u64) -> String {
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

/// Where lines of text will be, each this wide a part of the page and so far under the one before, with a light running
/// over them.
pub fn to_come(lines: &[(f32, f32)], at: f32) -> Div {
    let lines = lines.iter().enumerate().map(|(n, (wide, over))| {
        let round = (at / (CROSSES * 1.33) - n as f32 * 0.08).rem_euclid(1.) * 1.33;
        let half = |from: Shade, to: Shade| {
            div().h_full().w_1_2().bg(linear_gradient(
                90.,
                linear_color_stop(rgba(from), 0.),
                linear_color_stop(rgba(to), 1.),
            ))
        };
        let light = div().absolute().top_0().h_full().w(relative(0.5)).left(relative(-0.5 + 1.5 * round)).flex();
        div()
            .relative()
            .overflow_hidden()
            .h(px(12.))
            .mt(px(*over))
            .w(relative(*wide))
            .rounded(px(4.))
            .bg(rgba(TO_COME))
            .child(light.child(half(NO_LIGHT, LIGHT)).child(half(LIGHT, NO_LIGHT)))
    });
    div().flex().flex_col().w_full().children(lines)
}

/// An answer that's being worked out: `row` says so, over where it will be.
pub fn answer_to_come(row: Div, at: f32) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(row)
        .child(to_come(&[(0.92, 0.), (0.84, 13.), (0.56, 13.)], at))
        .into_any_element()
}

/// What the window is dragged by, at the top of the side and of the page.
pub fn handle(part: Div) -> Div {
    part.h(px(TOP)).flex_none().flex().items_center().on_mouse_down(
        MouseButton::Left,
        |event: &MouseDownEvent, window, _| {
            if event.click_count == 2 { window.titlebar_double_click() } else { window.start_window_move() }
        },
    )
}

/// Keeps a click on something in the bar at the top from moving the window.
pub fn still(part: Stateful<Div>) -> Stateful<Div> {
    part.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Something offered at the top of Home: its sign, what it is, a quieter line under it, and its buttons.
pub fn offer(
    sign: AnyElement,
    what: impl Into<SharedString>,
    note: impl Into<SharedString>,
    buttons: impl IntoIterator<Item = Stateful<Div>>,
) -> Div {
    let square = div().flex().flex_none().items_center().justify_center().size(px(36.)).rounded(px(8.));
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(div().child(what.into()))
        .child(quiet(note).text_size(px(13.)));
    // where there's no room for both beside each other, the buttons go under the words
    let about = div().flex().flex_1().min_w(px(230.)).items_center().gap(px(14.));
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(14.))
        .gap_y(px(10.))
        .pl(px(8.))
        .pr(px(10.))
        .py(px(6.))
        .child(about.child(square.bg(rgba(SOFTER)).child(sign)).child(words))
        .child(div().flex().flex_none().items_center().gap(px(6.)).children(buttons));
    div().flex().flex_col().bg(rgb(CARD)).border_1().border_color(rgba(LINE)).rounded(px(16.)).p(px(5.)).child(line)
}

/// Something that went wrong, on the page it's about, with a button to put it right if there's one.
pub fn warning(words: impl Into<SharedString>, button: Option<Stateful<Div>>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(10.))
        .bg(rgb(WARNING))
        .text_size(px(13.))
        .line_height(px(17.))
        .text_color(rgb(WARNING_INK))
        .child(div().flex_1().min_w_0().child(words.into()))
        .children(button)
}

/// How wide [`share_bar`] is on a card of Home's.
pub const SHARE_WIDTH: f32 = COLUMN - 28.;

/// How much of something is done, from 0 to 1.
pub fn share_bar(share: f32) -> Div {
    let done = div().h_full().w(relative(share.clamp(0., 1.))).rounded_full().bg(rgb(CLAY));
    div().h(px(4.)).rounded_full().bg(rgba(LINE)).child(done)
}

pub fn title(text: impl Into<SharedString>, size: f32) -> Div {
    let text: SharedString = text.into();
    div().font_family(TITLE_FONT).text_size(px(size)).line_height(px((size * 1.25).round())).child(text)
}

pub fn quiet(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(INK_QUIET)).child(text.into())
}

/// Words on a button, with an icon before them.
pub fn icon_button(id: &'static str, shape: Icon, label: &'static str, main: bool) -> Stateful<Div> {
    let colour = if main { crate::look::PAGE } else { INK };
    // the label is there already: turned round, the icon added after it comes first
    button(id, label, main).flex_row_reverse().child(icon(shape, 14., colour))
}

/// One without a background until it's pointed at.
pub fn plain_button(id: &'static str, shape: Icon, label: &'static str) -> Stateful<Div> {
    button_with(id, icon(shape, 14., INK_BODY).into_any_element(), label)
}

/// The same, with a sign of its own.
pub fn button_with(id: &'static str, sign: AnyElement, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(12.))
        .rounded_full()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(INK_BODY))
        .press()
        .aria_label(label.clone())
        .hover(|style| style.bg(rgba(SOFT)))
        .child(sign)
        .child(div().min_w_0().truncate().child(label))
}

/// What an icon is for, said when it's pointed at.
struct Tip(&'static str);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .font_family(crate::look::FONT)
            .mt(px(6.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(7.))
            .bg(rgb(INK))
            .text_color(rgb(crate::look::PAGE))
            .text_size(px(12.))
            .child(self.0)
    }
}

pub fn tip(text: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(text)).into()
}

/// A round button with only an icon, which says what it's for when pointed at.
pub fn sign(id: &'static str, shape: Icon, size: f32, what: &'static str) -> Stateful<Div> {
    quiet_button(id, shape, size).aria_label(what).tooltip(tip(what))
}

/// A fact about a meeting, under its title: nothing to click.
pub fn fact(shape: Icon, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .max_w(px(300.))
        .text_size(px(13.))
        .text_color(rgb(INK_QUIET))
        .child(icon(shape, 14., INK_QUIET))
        .child(div().min_w_0().truncate().child(text.into()))
}

/// Something about a meeting or an answer that can be clicked.
pub fn chip(id: &'static str, shape: Icon, text: impl Into<SharedString>) -> Stateful<Div> {
    chip_with(id, icon(shape, 14., INK_QUIET).into_any_element(), text)
}

/// The same, with a sign of its own.
pub fn chip_with(id: &'static str, sign: AnyElement, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .max_w(px(300.))
        .px(px(10.))
        .rounded_full()
        .border_1()
        .border_color(rgba(LINE))
        .text_size(px(13.))
        .text_color(rgb(INK_BODY))
        .child(sign)
        .child(div().min_w_0().truncate().child(text.into()))
}

/// A white box that floats over the page.
pub fn raised(radius: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(radius))
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgba(LINE))
        .shadow(lifted(16., 36., 0x00000038))
        .occlude()
        .cursor_default()
}

pub fn menu_line(id: impl Into<ElementId>, shape: Icon, label: impl Into<SharedString>, red: bool) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(9.))
        .h(px(32.))
        .px(px(10.))
        .rounded(px(8.))
        .text_size(px(14.))
        .text_color(rgb(if red { RED } else { INK }))
        .press()
        // it's over the page, which Tab passes by meanwhile
        .tab_stop(true)
        .role(gpui::Role::MenuItem)
        .aria_label(label.clone())
        .hover(|style| style.bg(rgba(SOFT)))
        .child(icon(shape, 15., if red { RED } else { INK_QUIET }))
        .child(div().min_w_0().truncate().child(label))
}

pub fn rule() -> Div {
    div().h(px(1.)).mx(px(8.)).my(px(5.)).bg(rgba(HAIRLINE))
}

/// The whole window under something open over it: a click there closes it.
pub fn backdrop(
    id: &'static str,
    dimmed: bool,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let cover = div().id(id).absolute().inset_0().occlude().on_click(close);
    // a double click in the bar at the top isn't for the window underneath
    let cover = cover.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    deferred(cover.when(dimmed, |cover| cover.bg(rgba(DIMMED)))).with_priority(1).into_any_element()
}

/// Something open over the page, above its backdrop.
pub fn over(part: impl IntoElement) -> AnyElement {
    deferred(part).with_priority(2).into_any_element()
}

/// Text with parts of it in bold.
pub fn with_bold(text: &str, bold: &[Range<usize>]) -> StyledText {
    StyledText::new(text.to_string()).with_highlights(bold.iter().map(|range| (range.clone(), bold_ink())))
}

fn bold_ink() -> HighlightStyle {
    HighlightStyle { color: Some(rgb(INK).into()), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }
}

/// How far a text that flows in has come: each word is laid out from the start and only shows later, so nothing moves.
#[derive(Clone, Copy)]
pub struct Flow {
    /// The word it has come to; the few before it are still fading up.
    head: f32,
    fades: f32,
}

impl Flow {
    /// How many milliseconds these lines take.
    pub fn takes(lines: &[Line]) -> u64 {
        (words_in(lines) as u64 * A_WORD).clamp(*ALL_WORDS.start(), *ALL_WORDS.end())
    }

    /// `part` of the way through these lines, 0 to 1.
    pub fn at(lines: &[Line], part: f32) -> Self {
        let all = words_in(lines) as f32;
        let fades = (all / 8.).max(4.);
        Self { head: part * (all + fades), fades }
    }

    /// How much of the word this many words in is there.
    fn shown(self, word: usize) -> f32 {
        ((self.head - word as f32) / self.fades).clamp(0., 1.)
    }

    /// One line, whose first word is the one this many words in.
    fn text(self, line: &Line, first: usize) -> StyledText {
        StyledText::new(line.text.clone()).with_highlights(self.parts(line, first))
    }

    fn parts(self, line: &Line, first: usize) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut parts: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let starts: Vec<usize> = word_starts(&line.text).collect();
        for (n, &from) in starts.iter().enumerate() {
            let to = starts.get(n + 1).copied().unwrap_or(line.text.len());
            let there = self.shown(first + n);
            // a word may be bold in part
            let edges = line.bold.iter().flat_map(|bold| [bold.start, bold.end]).filter(|at| from < *at && *at < to);
            let mut cuts: Vec<usize> = [from].into_iter().chain(edges).chain([to]).collect();
            cuts.sort_unstable();
            cuts.dedup();
            for cut in cuts.windows(2) {
                let is_bold = line.bold.iter().any(|bold| bold.contains(&cut[0]));
                // a see-through colour would be laid over the text's own and change nothing
                let style = if is_bold { bold_ink() } else { HighlightStyle::default() };
                let style = HighlightStyle { fade_out: Some(1. - there), ..style };
                parts.push((cut[0]..cut[1], style));
            }
        }
        parts
    }
}

fn word_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut before = true;
    text.char_indices().filter_map(move |(at, letter)| {
        let starts = before && !letter.is_whitespace();
        before = letter.is_whitespace();
        starts.then_some(at)
    })
}

fn words_in(lines: &[Line]) -> usize {
    lines.iter().map(|line| word_starts(&line.text).count()).sum()
}

/// Text with parts of it marked, as what was searched for.
pub fn with_mark(text: &str, marked: &[Range<usize>]) -> StyledText {
    let style = HighlightStyle {
        color: Some(rgb(INK).into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        background_color: Some(rgba(MARKED).into()),
        ..Default::default()
    };
    StyledText::new(text.to_string()).with_highlights(marked.iter().map(|range| (range.clone(), style)))
}

/// A summary or an answer. In a summary, what the person wrote is in ink, with a dot in colour, and the rest is a little
/// quieter. `flow`: how far it has come, when it's flowing in.
pub fn written(lines: &[Line], quieter: bool, flow: Option<Flow>) -> Div {
    written_with(lines, quieter, flow, |_| None)
}

/// As [`written`], with some of its lines, by their number, shown another way.
pub fn written_with(
    lines: &[Line],
    quieter: bool,
    flow: Option<Flow>,
    mut other: impl FnMut(usize) -> Option<AnyElement>,
) -> Div {
    let mut body = div().flex().flex_col().text_size(px(15.)).line_height(px(23.));
    let mut first = 0;
    for (n, line) in lines.iter().enumerate() {
        if let Some(other) = other(n) {
            body = body.child(other);
            continue;
        }
        let colour = rgb(if quieter && !line.mine && line.kind != Kind::Heading { INK_BODY } else { INK });
        let text = match flow {
            Some(flow) => flow.text(line, first),
            None => with_bold(&line.text, &line.bold),
        };
        let there = flow.map_or(1., |flow| flow.shown(first));
        first += word_starts(&line.text).count();
        let words = div().flex_1().min_w_0().text_color(colour).child(text);
        body = body.child(match line.kind {
            Kind::Heading => div()
                .when(n > 0, |d| d.mt(px(22.)))
                .mb(px(6.))
                .text_size(px(16.))
                .line_height(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words),
            Kind::Item(depth) => {
                let dot = if quieter && line.mine { rgb(CLAY) } else { colour };
                let dot = div().flex_none().size(px(5.)).mt(px(9.)).rounded_full().bg(dot).opacity(there);
                div().flex().gap(px(11.)).pl(px(4. + 18. * depth as f32)).py(px(3.)).child(dot).child(words)
            }
            Kind::Text => div().flex().py(px(3.)).child(words),
        });
    }
    body
}

/// One thing said: yours on the right, everyone else's on the left. `who`: over the first of a turn.
pub fn bubble(who: Option<AnyElement>, text: impl IntoElement, you: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .when(you, |d| d.items_end())
        .when(!you, |d| d.items_start())
        .children(who.map(|who| div().px(px(4.)).text_size(px(12.)).text_color(rgb(INK_QUIET)).child(who)))
        .child(
            div()
                .max_w(gpui::relative(0.82))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(16.))
                .bg(rgba(if you { YOURS } else { SOFT }))
                .text_size(px(14.))
                .line_height(px(20.))
                .child(text),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings_window::weave;

    fn summary(lines: usize) -> Vec<Line> {
        weave::weave(&"- **Dev** turns off the second reminder\n".repeat(lines), &[])
    }

    #[test]
    fn a_summary_flows_in_from_the_top_and_is_all_there_in_time() {
        for lines in [1, 12, 400] {
            let lines = summary(lines);
            let words = words_in(&lines);
            assert!(Flow::takes(&lines) <= 600, "{words} words take {} ms", Flow::takes(&lines));
            let (begun, half, over) = (Flow::at(&lines, 0.), Flow::at(&lines, 0.5), Flow::at(&lines, 1.));
            assert!((0..words).all(|n| begun.shown(n) == 0. && over.shown(n) == 1.));
            assert!(half.shown(0) >= half.shown(words - 1) && half.shown(0) > 0.);
        }
        assert!(Flow::takes(&summary(1)) < Flow::takes(&summary(12)));
    }

    #[test]
    fn the_parts_of_a_line_that_flows_in_never_overlap_or_split_a_letter() {
        let lines = [
            ("আমরা শুক্রবার শুরু করি  ", &[(0, 12)][..]),
            ("bold**mid** word and back-to-back", &[(2, 6), (6, 9), (12, 20)]),
            ("  spaces, before and after   ", &[(0, 3), (26, 29)]),
            ("", &[]),
            ("   ", &[(0, 3)]),
            ("“Pay” or “Book and pay”", &[(0, 9)]),
        ];
        for (text, bold) in lines {
            let bold = bold.iter().map(|&(from, to)| from..to).collect();
            let line = Line { text: text.into(), bold, kind: Kind::Text, mine: false };
            let first = word_starts(text).next();
            for head in [0., 1.5, 100.] {
                let parts = Flow { head, fades: 4. }.parts(&line, 0);
                assert_eq!(parts.first().map(|(range, _)| range.start), first, "{text}");
                assert!(parts.windows(2).all(|two| two[0].0.end == two[1].0.start), "{text}: {parts:?}");
                assert!(
                    parts.iter().all(|(range, _)| !range.is_empty() && text.get(range.clone()).is_some()),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn words_begin_after_spaces() {
        assert_eq!(word_starts(" one  two").collect::<Vec<_>>(), [1, 6]);
        assert_eq!(words_in(&summary(2)), 12);
    }
}
