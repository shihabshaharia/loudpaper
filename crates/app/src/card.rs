// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The box at the top right that asks one thing about a call: whether to take notes, whether it ended, or, just before
//! a meeting in the calendar, whether to join it and take notes. A ring around Loudpaper's sign empties as its time runs out. It takes clicks, and never the cursor
//! from the call. It keeps clear of other apps' messages in the same corner, below them.

use crate::{
    look::{
        CARD, DARK, FONT, INK, INK_QUIET, Icon, LINE, Logo, VOICE, button, lifted, logo, mark, quiet_button,
        red_button, rgb, rgba,
    },
    motion::{Ease, Glide, Motion},
    overlay::{self, Drawn},
};
use gpui::{
    App, Bounds, ClickEvent, Context, Entity, FontWeight, PathBuilder, Pixels, Point, Rgba, SharedString, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div, point, prelude::*,
    px, size,
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use voice_core::calls::CallApp;

/// How wide it is when it asks whether to take notes, and whether the call ended, which has two buttons with words.
const OFFER_WIDTH: f32 = 344.;
const ENDING_WIDTH: f32 = 424.;
const HEIGHT: f32 = 62.;
/// Left of it, for its shadow.
const AROUND: f32 = 32.;
/// The ring around the sign: how wide across, and its line.
const RING: f32 = 42.;
const RING_LINE: f32 = 2.5;
/// It's drawn again once this much less is left: about half a point of it.
const RING_STEP: f32 = 1. / 240.;
/// From the edges of the screen.
const MARGIN: f32 = 16.;
/// Between it and another app's message above it.
const GAP: f32 = 6.;
/// Another app's message is no taller than this. Granola's window grows to 424 to have room for a menu, with most of it
/// empty: then it's as tall as it was before.
const TALLEST: f32 = 200.;
/// How often it looks for those, and how long it takes to get out of the way.
const LOOK_EVERY: Duration = Duration::from_millis(250);
const SLIDE: u64 = 260;
/// It goes back up once there has been room for this long: one message is often followed by the next.
const SETTLE: Duration = Duration::from_millis(1000);
/// But not with the mouse this close: it's about to be clicked.
const REACH: f32 = 120.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Offer,
    Ending,
    Coming,
    /// The app closed while notes were being taken.
    GoOn,
    /// The app closed in the middle of a dictation.
    CutOff,
    /// Quit Completely, while notes are being taken.
    Quitting,
    /// The same, while the last ones are finished.
    Finishing,
    /// A summary is ready, with something for them to do.
    ToDos,
}

pub struct Card {
    title: SharedString,
    words: SharedString,
    kind: Kind,
    /// The app the call is in, where it's known.
    app: Option<Logo>,
    /// How much of its time is left, 1 to 0.
    left: f32,
    answer: Option<bool>,
    /// How far down the screen it is, or is going.
    y: Glide,
    looked: Option<Instant>,
    /// Since when there has been room for it further up.
    room_since: Option<Instant>,
    /// How tall other apps' messages were when last no taller than `TALLEST`, by their windows' numbers.
    heights: HashMap<u32, f32>,
    motion: Motion,
    drawn: Drawn,
}

/// How far down something `HEIGHT` tall fits, from `y` on: below whatever is `taken`, top to bottom. Where it was, if
/// there's no room all the way down to `end`.
fn free(y: f32, taken: &[(f32, f32)], end: f32) -> f32 {
    let mut at = y;
    while let Some((_, bottom)) = taken.iter().find(|(top, bottom)| *top < at + HEIGHT && *bottom > at) {
        at = bottom + GAP;
    }
    if at + HEIGHT <= end { at } else { y }
}

/// Whether a mouse at `at`, from the top left of a window this `wide`, is close to a box `y` down in it.
fn within_reach(at: Point<Pixels>, wide: f32, y: f32) -> bool {
    let (x, down) = (f32::from(at.x), f32::from(at.y));
    (-REACH..=wide + REACH).contains(&x) && (y - REACH..=y + HEIGHT + REACH).contains(&down)
}

/// How tall a window's message is, when the window is `height` tall.
fn seen_height(heights: &mut HashMap<u32, f32>, window: u32, height: f32) -> f32 {
    if height <= TALLEST {
        heights.insert(window, height);
    }
    heights.get(&window).copied().unwrap_or(height)
}

/// Opens the window `card` is drawn in: a strip at the right of the screen, so it can move down in it. `None` when there
/// is no screen.
pub fn open(card: Entity<Card>, cx: &mut App) -> Option<Task<gpui::Result<WindowHandle<Card>>>> {
    let screen = cx.primary_display()?.visible_bounds();
    let size = size(px(card.read(cx).width() + MARGIN + AROUND), screen.size.height);
    let origin = point(screen.right() - size.width, screen.top());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size })),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // `overlay::float` shows it
        // (Windows only puts it in its place when it is shown at once, which leaves the cursor alone)
        show: cfg!(windows),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    Some(cx.open_window(options, |_, _| card))
}

impl Card {
    /// A call began: take notes of it?
    pub fn offer(call: CallApp) -> Self {
        let app = match call {
            CallApp::Slack => Some(Logo::Slack),
            CallApp::WhatsApp => Some(Logo::WhatsApp),
            // macOS doesn't say which site
            CallApp::Chrome | CallApp::Arc | CallApp::Safari => None,
        };
        Self { app, ..Self::new(call.call().into(), "Take notes?".into(), Kind::Offer) }
    }

    /// It seems to have ended: end the notes now, or keep going?
    pub fn ending(words: SharedString) -> Self {
        Self::new("Did your call end?".into(), words, Kind::Ending)
    }

    /// Nobody has talked for a long while: is it over?
    pub fn quiet(words: SharedString) -> Self {
        Self::new("Is the meeting over?".into(), words, Kind::Ending)
    }

    /// Quit Completely was chosen while notes are being taken.
    pub fn quitting() -> Self {
        Self::new("Loudpaper is taking notes".into(), "Stop them and quit?".into(), Kind::Quitting)
    }

    /// The app quits once the notes are written.
    pub fn finishing() -> Self {
        Self::new("Finishing your notes".into(), "Then Loudpaper quits".into(), Kind::Finishing)
    }

    /// A meeting in the calendar is about to start: join it and take notes?
    pub fn coming(title: SharedString, when: SharedString) -> Self {
        Self::new(title, when, Kind::Coming)
    }

    /// The app closed while it was taking notes of this one: go on with them?
    pub fn go_on(title: SharedString) -> Self {
        Self::new("Resume your notes?".into(), title, Kind::GoOn)
    }

    /// The app closed in the middle of a dictation this long: type the rest of it out?
    pub fn cut_off(length: &str) -> Self {
        Self::new("Finish your dictation?".into(), format!("{length}, cut off").into(), Kind::CutOff)
    }

    /// The summary of the meeting `title` is ready, and has this many things to do.
    pub fn to_dos(title: &str, many: usize) -> Self {
        let many = if many == 1 { "1 action item".to_string() } else { format!("{many} action items") };
        Self::new("Your summary is ready".into(), format!("{many} · {title}").into(), Kind::ToDos)
    }

    fn width(&self) -> f32 {
        if self.kind == Kind::Offer { OFFER_WIDTH } else { ENDING_WIDTH }
    }

    fn new(title: SharedString, words: SharedString, kind: Kind) -> Self {
        Self {
            title,
            words,
            kind,
            app: None,
            left: 1.,
            answer: None,
            y: Glide::at(MARGIN),
            looked: None,
            room_since: None,
            heights: HashMap::new(),
            motion: Motion::default(),
            drawn: Drawn::default(),
        }
    }

    pub fn say(&mut self, words: SharedString, cx: &mut Context<Self>) {
        if self.words != words {
            self.words = words;
            cx.notify();
        }
    }

    /// How much of its time is left, 1 to 0.
    pub fn count_down(&mut self, left: f32, cx: &mut Context<Self>) {
        if (self.left - left).abs() >= RING_STEP {
            self.left = left;
            cx.notify();
        }
    }

    /// Call at every look while its window is open. What was answered, once: take notes or end
    /// the call, or neither.
    pub fn tend(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<bool> {
        let mouse = self.drawn.mouse(window);
        if !self.motion.is_going() && self.looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
            self.looked = Some(Instant::now());
            self.keep_clear(mouse.at, cx);
        }
        if !self.motion.has_come() {
            self.motion.come();
            cx.notify();
        }
        self.answer.take()
    }

    /// Moves below other apps' messages, and back up once they've gone, unless the mouse is close.
    fn keep_clear(&mut self, mouse: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(screen) = cx.primary_display().map(|display| display.visible_bounds()) else { return };
        let (left, right) = (screen.right() - px(MARGIN + self.width()), screen.right() - px(MARGIN));
        let taken: Vec<(f32, f32)> = overlay::others()
            .iter()
            .filter(|(_, other)| other.left() < right && other.right() > left)
            .map(|(window, other)| {
                let top = f32::from(other.top() - screen.top());
                (top, top + seen_height(&mut self.heights, *window, other.size.height.into()))
            })
            .collect();
        let (now, end) = (self.y.to(), screen.size.height.into());
        let mut y = free(now, &taken, end);
        let up = free(MARGIN, &taken, end);
        if y != now || up >= now || within_reach(mouse, self.width() + MARGIN + AROUND, now) {
            self.room_since = None;
        } else if self.room_since.get_or_insert_with(Instant::now).elapsed() >= SETTLE {
            self.room_since = None;
            y = up;
        }
        if y != now {
            eprintln!("card: {now} to {y} down, others at {taken:?}");
            if self.motion.has_come() {
                self.y.go(y, SLIDE, Ease::Out);
            } else {
                self.y = Glide::at(y);
            }
            cx.notify();
        }
    }

    /// Goes out; its window can be closed once it [`Self::is_gone`].
    pub fn go(&mut self, cx: &mut Context<Self>) {
        self.motion.go();
        cx.notify();
    }

    pub fn is_gone(&self) -> bool {
        self.motion.is_gone()
    }
}

/// A ring with this much of it left, 1 to 0, from the top around the way a clock goes: what's gone went first.
fn ring(left: f32) -> impl IntoElement {
    let draw = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let (centre, radius) = (bounds.center(), (RING - RING_LINE) / 2.);
        let mut arc = |from: f32, to: f32, colour: Rgba| {
            let at = |turn: f32| {
                let angle = (turn - 0.25) * std::f32::consts::TAU;
                centre + point(px(radius * angle.cos()), px(radius * angle.sin()))
            };
            let mut line = PathBuilder::stroke(px(RING_LINE));
            line.move_to(at(from));
            // in quarters: an arc all the way round has no beginning or end
            let parts = ((to - from) * 4.).ceil().max(1.);
            for part in 1..=parts as usize {
                let next = at(from + (to - from) * part as f32 / parts);
                line.arc_to(point(px(radius), px(radius)), px(0.), false, true, next);
            }
            if let Ok(line) = line.build() {
                window.paint_path(line, colour);
            }
        };
        arc(0., 1., rgba(LINE));
        if left > 0. {
            arc(1. - left.min(1.), 1., rgb(VOICE));
        }
    };
    canvas(|_, _, _| (), draw).absolute().top_0().left_0().size_full()
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn.clear();
        if self.motion.moves() || self.y.moves() {
            window.request_animation_frame();
        }
        let shown = self.motion.shown();
        let sign = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .relative()
            .size(px(RING))
            .child(ring(self.left))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(RING - 10.))
                    .rounded_full()
                    .bg(rgb(DARK))
                    .child(mark(16., VOICE)),
            );
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_weight(FontWeight::MEDIUM)
                    .children(self.app.map(|app| logo(app, 14.)))
                    .child(div().min_w_0().truncate().child(self.title.clone())),
            )
            .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).truncate().child(self.words.clone()));
        let answer = |yes: bool| cx.listener(move |this: &mut Self, _: &ClickEvent, _, _| this.answer = Some(yes));
        let buttons = div().flex().flex_none().items_center();
        let buttons = match self.kind {
            Kind::Offer => buttons
                .gap(px(4.))
                .child(button("yes", "Take notes", true).on_click(answer(true)))
                .child(quiet_button("no", Icon::Close, 28.).on_click(answer(false))),
            Kind::GoOn => buttons
                .gap(px(6.))
                .pr(px(3.))
                .child(button("no", "Not now", false).h(px(32.)).on_click(answer(false)))
                .child(button("yes", "Resume", true).on_click(answer(true))),
            Kind::CutOff => buttons
                .gap(px(6.))
                .pr(px(3.))
                .child(button("no", "Delete it", false).h(px(32.)).on_click(answer(false)))
                .child(button("yes", "Finish it", true).on_click(answer(true))),
            Kind::Coming => buttons
                .gap(px(4.))
                .child(button("yes", "Join & take notes", true).on_click(answer(true)))
                .child(quiet_button("no", Icon::Close, 28.).on_click(answer(false))),
            Kind::Ending => buttons
                .gap(px(6.))
                .pr(px(3.))
                .child(button("no", "Keep going", false).h(px(32.)).on_click(answer(false)))
                .child(red_button("yes", "Stop notes").on_click(answer(true))),
            Kind::Quitting => buttons
                .gap(px(6.))
                .pr(px(3.))
                .child(button("no", "Cancel", false).h(px(32.)).on_click(answer(false)))
                .child(red_button("yes", "Stop and quit").on_click(answer(true))),
            Kind::ToDos => buttons
                .gap(px(4.))
                .child(button("yes", "See them", true).on_click(answer(true)))
                .child(quiet_button("no", Icon::Close, 28.).on_click(answer(false))),
            Kind::Finishing => {
                buttons.pr(px(3.)).child(button("yes", "Quit now", false).h(px(32.)).on_click(answer(true)))
            }
        };
        let card = div()
            .absolute()
            .top(px(self.y.now()))
            // in from the edge of the screen, and out to it
            .right(px(MARGIN - (1. - shown) * (self.width() + MARGIN) / 2.))
            .opacity(shown)
            .flex()
            .items_center()
            .gap(px(12.))
            .w(px(self.width()))
            .h(px(HEIGHT))
            .pl(px(11.))
            .pr(px(9.))
            .rounded(px(20.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .shadow(lifted(8., 24., 0x00000059))
            .child(sign)
            .child(words)
            .child(buttons);
        div()
            .size_full()
            .relative()
            .font_family(FONT)
            .text_size(px(14.))
            .line_height(px(18.))
            .text_color(rgb(INK))
            // nothing to click on its way out
            .child(if self.motion.is_going() { card } else { self.drawn.seen(card) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_below_whatever_is_in_its_place() {
        let end = 900.;
        assert_eq!(free(16., &[], end), 16.);
        // Granola's, 104 high from the top
        assert_eq!(free(16., &[(0., 104.)], end), 104. + GAP);
        // two under each other, in any order, with no room between
        assert_eq!(free(16., &[(110., 200.), (0., 104.)], end), 200. + GAP);
        // one further down isn't in the way
        assert_eq!(free(16., &[(300., 400.)], end), 16.);
        // room between two
        assert_eq!(free(16., &[(0., 50.), (200., 300.)], end), 50. + GAP);
        assert_eq!(free(16., &[(0., 880.)], end), 16., "no room anywhere");
    }

    #[test]
    fn stays_put_with_the_mouse_close() {
        let wide = 472.;
        assert!(within_reach(point(px(300.), px(180.)), wide, 160.), "on it");
        assert!(within_reach(point(px(300.), px(320.)), wide, 160.), "on its way to it");
        assert!(!within_reach(point(px(300.), px(600.)), wide, 160.));
        assert!(!within_reach(point(px(-700.), px(180.)), wide, 160.));
    }

    #[test]
    fn room_for_a_menu_is_not_a_taller_message() {
        let mut heights = HashMap::new();
        let seen: Vec<f32> = [60., 104., 424., 424., 110.].map(|height| seen_height(&mut heights, 7, height)).to_vec();
        assert_eq!(seen, [60., 104., 104., 104., 110.], "it still grows as it opens");
        assert_eq!(seen_height(&mut heights, 8, 300.), 300., "one that was always tall is");
    }
}
