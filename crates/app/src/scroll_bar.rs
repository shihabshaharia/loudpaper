// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The bar at the side of what scrolls, as the Mac's: over the page, there while it scrolls and gone a moment later, and
//! to be dragged while it's there. Put it last in what scrolls.

use crate::{
    look::{INK, rgb},
    motion,
};
use gpui::{
    App, Bounds, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, Window,
    canvas, fill, point, prelude::*, px, size,
};
use std::time::{Duration, Instant};

const WIDE: f32 = 7.;
const FROM_EDGE: f32 = 3.;
/// However long the page, there's this much to take hold of.
const SHORTEST: f32 = 32.;
const STAYS: Duration = Duration::from_millis(1_000);
const FADES: u64 = 250;

#[derive(Default)]
struct Seen {
    at: Option<Pixels>,
    moved: Option<Instant>,
    /// How far down the bar it was taken hold of.
    held: Option<Pixels>,
}

#[derive(IntoElement)]
pub struct ScrollBar {
    id: ElementId,
    scroll: ScrollHandle,
}

pub fn scroll_bar(id: &'static str, scroll: &ScrollHandle) -> ScrollBar {
    ScrollBar { id: id.into(), scroll: scroll.clone() }
}

/// Where the bar is and how long, down a view this high; none when all of it shows.
fn placed(view: f32, most: f32, down: f32) -> Option<(f32, f32)> {
    if most < 1. || view < SHORTEST * 2. {
        return None;
    }
    let room = view - 2. * FROM_EDGE;
    let long = (room * view / (view + most)).max(SHORTEST);
    Some((FROM_EDGE + (room - long) * (down / most).clamp(0., 1.), long))
}

/// How far down the page is with the top of the bar here.
fn down_at(top: f32, view: f32, most: f32) -> f32 {
    let Some((_, long)) = placed(view, most, 0.) else { return 0. };
    ((top - FROM_EDGE) / (view - 2. * FROM_EDGE - long)).clamp(0., 1.) * most
}

impl RenderOnce for ScrollBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let seen = window.use_keyed_state(self.id, cx, |_, _| Seen::default());
        let now = self.scroll.offset().y;
        let shown = seen.update(cx, |seen, cx| {
            // where it was as the page came doesn't count as scrolling
            if seen.at.replace(now).is_some_and(|before| before != now) {
                if seen.moved.is_none_or(|at| at.elapsed() >= STAYS) {
                    cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor().timer(STAYS).await;
                            let over = this.update(cx, |seen: &mut Seen, cx| {
                                cx.notify();
                                seen.moved.is_none_or(|at| at.elapsed() >= STAYS)
                            });
                            if over.unwrap_or(true) {
                                return;
                            }
                        }
                    })
                    .detach();
                }
                seen.moved = Some(Instant::now());
            }
            match seen.moved {
                _ if seen.held.is_some() => 1.,
                Some(at) if at.elapsed() < STAYS => 1.,
                Some(at) => {
                    let left = 1. - motion::part(at + STAYS, FADES);
                    if left > 0. {
                        window.request_animation_frame();
                    }
                    left
                }
                None => 0.,
            }
        });
        let scroll = self.scroll;
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let view = scroll.bounds();
                let (high, most) = (f32::from(view.size.height), f32::from(scroll.max_offset().y));
                let Some((top, long)) = placed(high, most, -f32::from(scroll.offset().y)).filter(|_| shown > 0.) else {
                    return;
                };
                let left = view.right() - px(WIDE + FROM_EDGE);
                let bar = Bounds::new(point(left, view.top() + px(top)), size(px(WIDE), px(long)));
                let mut colour = rgb(INK);
                colour.a = 0.38 * shown;
                window.paint_quad(fill(bar, colour).corner_radii(px(WIDE / 2.)));

                let taken = seen.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    // a little beside it counts
                    if phase.capture()
                        && event.button == MouseButton::Left
                        && bar.dilate(px(3.)).contains(&event.position)
                    {
                        taken.update(cx, |seen, _| seen.held = Some(event.position.y - bar.top()));
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
                let (dragged, page) = (seen.clone(), scroll.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    let Some(held) = dragged.read(cx).held.filter(|_| phase.capture()) else { return };
                    let down = down_at(f32::from(event.position.y - held - view.top()), high, most);
                    page.set_offset(point(page.offset().x, px(-down)));
                    window.refresh();
                    cx.stop_propagation();
                });
                let let_go = seen.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && let_go.read(cx).held.is_some() {
                        let_go.update(cx, |seen, cx| {
                            (seen.held, seen.moved) = (None, Some(Instant::now()));
                            cx.notify();
                        });
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_is_as_long_as_the_part_that_shows_and_goes_from_end_to_end() {
        assert_eq!(placed(600., 0., 0.), None, "all of it shows");
        let (top, long) = placed(600., 600., 0.).unwrap();
        assert_eq!((top, long), (FROM_EDGE, 297.));
        let (top, long) = placed(600., 600., 600.).unwrap();
        assert_eq!(top + long, 600. - FROM_EDGE);
        assert_eq!(placed(600., 100_000., 0.).unwrap().1, SHORTEST);
    }

    #[test]
    fn dragged_there_it_is_there() {
        for down in [0., 120., 777., 2_000.] {
            let (top, _) = placed(500., 2_000., down).unwrap();
            assert!((down_at(top, 500., 2_000.) - down).abs() < 0.5);
        }
        assert_eq!(down_at(-50., 500., 2_000.), 0.);
        assert_eq!(down_at(900., 500., 2_000.), 2_000.);
    }
}
