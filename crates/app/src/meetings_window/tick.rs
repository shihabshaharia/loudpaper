// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What ticking something off looks like: its circle fills and springs, bits of colour fly off it, and a line runs
//! through its words. What's done today is a row of dots, and once nothing is left, the face hops. With Reduce Motion
//! it's all there at once, and nothing flies.

use super::parts::{quiet, title};
use crate::{
    face::{Alive, blinks, listening_face, spring},
    look::{CARD, INK, INK_BODY, INK_QUIET, LINE, VOICE, rgb, rgba},
    motion::{self, mix},
};
use gpui::{
    App, Bounds, Div, HighlightStyle, IntoElement, PathBuilder, Pixels, Point, Rgba, StrikethroughStyle, StyledText,
    Window, canvas, div, point, prelude::*, px, quad, size,
};
use std::time::{Duration, Instant};

/// What flies, and the dots: Loudpaper's own colours, bright on light and on dark.
const COLOURS: [u32; 5] = [0xff5a2b, 0xffb71b, 0xff8dc0, 0x17a37f, 0x7f93ff];
/// The check on the colour of the voice.
pub(super) const CHECK: u32 = 0x141413;
/// How long the bits fly, in seconds, after a moment for the circle to fill.
const FLIES: f32 = 0.7;
const FILLS: f32 = 0.09;
/// When the line begins to run through the words, and how long it takes, in milliseconds.
const STRIKES: (u64, u64) = (120, 340);
/// The face hops, and bits fly around it, for this long.
const CHEERS: u64 = 1_900;
/// How wide a day's bar is.
const BAR: f32 = 10.;
/// The most dots there are: more are only counted.
const DOTS: usize = 12;

pub(super) fn colour(n: usize) -> Rgba {
    gpui::rgb(COLOURS[n % COLOURS.len()])
}

/// Where one of `many` bits is, `t` seconds after they set off: from the middle, and how much of it is left. Each goes
/// its own way, and falls a little.
fn bit(n: usize, many: usize, t: f32, far: f32) -> Option<((f32, f32), f32)> {
    let part = t / FLIES;
    if !(0. ..1.).contains(&part) {
        return None;
    }
    // unlike its neighbours, but the same every time
    let own = (n as f32 * 0.618_034 + 0.13).fract();
    let turn = (n as f32 + 0.6 * own) / many as f32 * std::f32::consts::TAU;
    let out = far * mix(0.62, 1., own) * (1. - (1. - part).powi(3));
    let falls = far * 0.35 * part * part;
    Some(((turn.cos() * out, turn.sin() * out + falls), 1. - part.powi(3)))
}

fn dot(window: &mut Window, at: Point<Pixels>, wide: f32, colour: Rgba) {
    let around = Bounds::centered_at(at, size(px(wide), px(wide)));
    window.paint_quad(quad(around, px(wide / 2.), colour, px(0.), colour, Default::default()));
}

/// Bits flying from `middle`, the first of them beginning at `from` wide.
fn burst(window: &mut Window, middle: Point<Pixels>, many: usize, t: f32, from: f32, far: f32) {
    for n in 0..many {
        if let Some(((x, y), left)) = bit(n, many, t, far) {
            let (long, own) = ((x * x + y * y).sqrt().max(0.01), if n % 2 == 0 { 5.6 } else { 4. });
            let starts = from / long;
            dot(window, middle + point(px(x * (1. + starts)), px(y * (1. + starts))), own * left, colour(n));
        }
    }
}

/// The filled circle of one ticked then, `high` wide.
pub(super) fn ticked(since: Instant, high: f32) -> impl IntoElement {
    let t = if motion::is_reduced() { 9. } else { since.elapsed().as_secs_f32() };
    let draw = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let middle = bounds.center();
        // a ring that opens and thins as it goes
        let opens = ((t - FILLS) / 0.42).clamp(0., 1.);
        if opens > 0. && opens < 1. {
            let wide = high * mix(1., 2.1, 1. - (1. - opens).powi(3));
            let mut ring: Rgba = rgb(VOICE);
            ring.a = 0.55 * (1. - opens);
            let around = Bounds::centered_at(middle, size(px(wide), px(wide)));
            let none = Rgba { a: 0., ..ring };
            window.paint_quad(quad(around, px(wide / 2.), none, px(2.4 * (1. - opens)), ring, Default::default()));
        }
        burst(window, middle, 11, t - FILLS, high / 2., 24.);
        // it's pressed in, then springs out past its size
        let filled = mix(0.55, 1., spring(t + 0.02, 24., 0.42));
        dot(window, middle, high * filled, rgb(VOICE));
        let drawn = ((t - 0.1) / 0.2).clamp(0., 1.);
        if drawn > 0. {
            let one = high * filled / 20.;
            let at = |(x, y): (f32, f32)| middle + point(px(x * one), px(y * one));
            let (from, turn, to) = ((-4.4, 0.3), (-1.3, 3.4), (4.6, -3.2));
            let mut line = PathBuilder::stroke(px(2.1 * one));
            line.move_to(at(from));
            // the short part is a third of the way
            let (first, rest) = ((drawn * 3.).min(1.), ((drawn - 1. / 3.) * 1.5).max(0.));
            line.line_to(at((mix(from.0, turn.0, first), mix(from.1, turn.1, first))));
            if rest > 0. {
                line.line_to(at((mix(turn.0, to.0, rest), mix(turn.1, to.1, rest))));
            }
            if let Ok(line) = line.build() {
                window.paint_path(line, gpui::rgb(CHECK));
            }
        }
    };
    canvas(|_, _, _| (), draw).size(px(high)).flex_none()
}

/// How many bytes of `text` the line has run through, `part` of the way: never into the middle of a letter.
fn struck_to(text: &str, part: f32) -> usize {
    let letters = (text.chars().count() as f32 * part).round() as usize;
    text.char_indices().nth(letters).map_or(text.len(), |(at, _)| at)
}

/// Its words, with a line running through them from when it was ticked, in the colour of the voice.
pub(super) fn struck(text: &str, since: Instant) -> StyledText {
    let part = motion::come(since, STRIKES.0, STRIKES.1);
    let to = struck_to(text, part);
    let line = StrikethroughStyle { thickness: px(1.5), color: Some(rgb(VOICE).into()) };
    let struck = HighlightStyle { strikethrough: Some(line), color: Some(rgb(INK_QUIET).into()), ..Default::default() };
    StyledText::new(text.to_string()).with_highlights((to > 0).then_some((0..to, struck)))
}

/// "3 done today", with a dot for each. The last of them came at `since`, if that was a moment ago.
pub(super) fn tally(many: usize, since: Option<Instant>) -> Option<Div> {
    if many == 0 {
        return None;
    }
    let shown = many.min(DOTS);
    let dots = (0..shown).map(|n| {
        let t = since.filter(|_| n + 1 == shown && !motion::is_reduced());
        // after the circle, as if it went from there to here
        let there = t.map_or(1., |since| spring(since.elapsed().as_secs_f32() - 0.3, 17., 0.38));
        let wide = 7. * there.max(0.);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(7.))
            .w(px(7. * there.clamp(0., 1.)))
            .child(div().flex_none().size(px(wide)).rounded_full().bg(colour(n)))
    });
    let dots = div().flex().flex_none().items_center().gap(px(3.)).children(dots);
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .child(dots)
            .child(quiet(format!("{many} done today"))),
    )
}

/// Whether the face still hops, or bits still fly around it.
pub(super) fn cheers(since: Instant) -> bool {
    motion::is_on(since, CHEERS)
}

/// How high off the ground the face is, `t` seconds in, as a part of its height: two hops, the second a small one.
fn hop(t: f32) -> f32 {
    let one = |from: f32, takes: f32, high: f32| {
        let part = (t - from) / takes;
        if (0. ..1.).contains(&part) { high * 4. * part * (1. - part) } else { 0. }
    };
    one(0.28, 0.46, 0.3) + one(0.74, 0.3, 0.1)
}

/// "One thing finished today."
pub(super) fn finished(many: usize, when: &str) -> String {
    match many {
        1 => format!("One thing finished {when}."),
        many => format!("{many} things finished {when}."),
    }
}

/// How high a day's bar is, with this many done in it and `most` in the fullest day.
fn bar(many: usize, most: usize, high: f32) -> f32 {
    // a day with one is well over an empty one, and few in all aren't made to look like many
    if many == 0 { BAR } else { mix(BAR * 2., high, many as f32 / most.max(4) as f32) }
}

/// The last days as bars like the voice's, each as high as what was done in it: its letter, its colour and how many.
/// The last of them is today.
pub(super) fn week(days: &[(&'static str, usize, usize)]) -> Div {
    let most = days.iter().map(|day| day.2).max().unwrap_or(0);
    let last = days.len().saturating_sub(1);
    let bars = days.iter().enumerate().map(|(n, &(letter, shade, many))| {
        let today = n == last;
        let shape = div().w(px(BAR)).h(px(bar(many, most, 56.))).rounded_full();
        let shape = if many == 0 { shape.bg(rgba(LINE)) } else { shape.bg(colour(shade)) };
        let name = div().text_size(px(12.)).text_color(if today { rgb(INK) } else { rgb(INK_QUIET) }).child(letter);
        div().flex().flex_col().items_center().justify_end().gap(px(6.)).w(px(16.)).child(shape).child(name)
    });
    div().flex().flex_none().items_end().gap(px(5.)).children(bars)
}

/// Nothing is left to do: the face, happy, and what it `says` under `head`, with something `beside` it. It hops if the
/// last was ticked just now.
pub(super) fn all_done(
    head: &'static str,
    says: String,
    since: Option<Instant>,
    small: bool,
    beside: Option<Div>,
) -> Div {
    let since = since.filter(|since| cheers(*since));
    let t = since.map(|since| since.elapsed().as_secs_f32());
    let high = if small { 40. } else { 72. };
    let (grown, up) = t.map_or((1., 0.), |t| (mix(0.6, 1., spring(t, 13., 0.55)), hop(t) * high));
    let face = listening_face(Alive { blink: t.map_or(0., |t| blinks(t + 2.95)), ..Default::default() }, high * grown);
    let bits = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if let Some(t) = t {
                let middle = bounds.center();
                burst(window, middle, 18, t - 0.3, high * 0.5, high * 0.62);
                burst(window, middle, 13, t - 0.52, high * 0.42, high * 0.95);
            }
        },
    )
    .absolute()
    .inset_0();
    let face = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(high))
        .child(bits)
        .child(div().relative().top(px(-up)).child(face));
    // the words come up once it has landed
    let come = since.map_or(1., |since| motion::come(since, 260, 380));
    let words = div().flex_1().min_w_0().relative().top(px(8. * (1. - come))).opacity(come);
    let words = words.flex().flex_col().gap(px(2.));
    let words = words
        .child(title(head, if small { 18. } else { 24. }))
        .child(div().text_color(rgb(INK_BODY)).text_size(px(if small { 13. } else { 15. })).child(says));
    let card = div().flex().items_center().rounded(px(16.)).bg(rgb(CARD)).border_1().border_color(rgba(LINE));
    // it opens from about as high as the line it takes the place of
    let opens = since.map_or(1., |since| motion::come(since, 0, 300));
    match small {
        true => card.h(px(mix(44., 72., opens))).gap(px(16.)).px(px(18.)),
        false => card.h(px(mix(96., 130., opens))).gap(px(24.)).px(px(28.)),
    }
    .child(face)
    .child(words)
    .children(beside.map(|beside| beside.opacity(come)))
}

/// How long one that's ticked stays, for all of that to be seen.
pub(super) const STAYS: Duration = Duration::from_millis(1_050);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_fly_outward_all_round_and_are_gone_in_time() {
        for many in [11, 13, 18] {
            let at = |t| (0..many).map(|n| bit(n, many, t, 24.)).collect::<Vec<_>>();
            assert!(at(-0.01).iter().chain(&at(FLIES)).all(Option::is_none), "only while they fly");
            let there: Vec<_> = at(0.3).into_iter().flatten().collect();
            assert_eq!(there.len(), many);
            assert!(there.iter().all(|((x, y), left)| x.hypot(*y) < 24. * 1.35 && *left > 0.5));
            for (right, down) in [(true, true), (true, false), (false, true), (false, false)] {
                assert!(there.iter().any(|((x, y), _)| (*x > 0.) == right && (*y > 0.) == down), "on every side");
            }
        }
        assert!(Duration::from_secs_f32(FILLS + FLIES) < STAYS, "seen to the end before the row folds");
        assert!(Duration::from_millis(STRIKES.0 + STRIKES.1) < STAYS);
    }

    #[test]
    fn a_fuller_day_has_a_higher_bar_and_none_is_too_high() {
        let bars: Vec<f32> = (0..=9).map(|many| bar(many, 9, 56.)).collect();
        assert!(bars.is_sorted() && bars[0] == BAR && bars[9] == 56.);
        assert!(bar(1, 1, 56.) < 40., "one thing in a week isn't a full bar");
        assert_eq!(finished(1, "today"), "One thing finished today.");
    }

    #[test]
    fn the_line_never_cuts_a_letter() {
        for text in ["Send the deck", "ডেকটা পাঠাও", "डेक भेजो", "é", ""] {
            for part in 0..=20 {
                assert!(text.is_char_boundary(struck_to(text, part as f32 / 20.)));
            }
            assert_eq!((struck_to(text, 0.), struck_to(text, 1.)), (0, text.len()));
        }
    }

    #[test]
    fn the_face_lands_before_it_is_over() {
        assert!(hop(0.51) > 0.29 && hop(0.) == 0. && hop(CHEERS as f32 / 1_000.) == 0.);
        assert!((0..190).all(|n| (hop(n as f32 / 100.) - hop((n + 1) as f32 / 100.)).abs() < 0.04), "no jumps");
        assert!(tally(0, None).is_none() && tally(40, None).is_some());
    }
}
