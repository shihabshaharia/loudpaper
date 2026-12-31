// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Where the window was when it was last open, and how big, kept in a file beside the settings. The Mac keeps that
//! itself: see [`crate::overlay::keep_place`].

use crate::settings;
use gpui::{App, Bounds, Pixels, WindowBounds, point, px, size};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const FILE: &str = "window.txt";
/// A window being dragged says so many times a second: it's written down no more often than this.
const EVERY: Duration = Duration::from_millis(400);

static LAST: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// "156 73 1200 801", and "filled" after it when it filled the screen: then it's what it goes back to.
fn line(bounds: WindowBounds) -> String {
    let (filled, at) = match bounds {
        WindowBounds::Windowed(at) => ("", at),
        WindowBounds::Maximized(at) | WindowBounds::Fullscreen(at) => (" filled", at),
    };
    let [x, y, wide, high] = [at.origin.x, at.origin.y, at.size.width, at.size.height].map(|n| f32::from(n).round());
    format!("{x} {y} {wide} {high}{filled}")
}

fn read(line: &str) -> Option<WindowBounds> {
    let mut words = line.split_whitespace();
    let mut number = || words.next()?.parse::<f32>().ok().filter(|n| n.is_finite());
    let (x, y, wide, high) = (number()?, number()?, number()?, number()?);
    if wide < 200. || high < 200. {
        return None;
    }
    let at = Bounds { origin: point(px(x), px(y)), size: size(px(wide), px(high)) };
    Some(if words.next() == Some("filled") { WindowBounds::Maximized(at) } else { WindowBounds::Windowed(at) })
}

/// Whether enough of its top is on one of the screens to take hold of: one may have been unplugged since.
fn can_be_reached(at: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> bool {
    let top = Bounds { origin: at.origin, size: size(at.size.width, px(32.)) };
    screens.iter().any(|screen| {
        let there = screen.intersect(&top);
        there.size.width >= px(120.) && there.size.height >= px(16.)
    })
}

/// Where it goes. `None` the first time, or when that's not on a screen any more.
pub fn last(cx: &App) -> Option<WindowBounds> {
    let there = read(&std::fs::read_to_string(settings::beside(FILE)?).ok()?)?;
    let screens: Vec<_> = cx.displays().iter().map(|screen| screen.bounds()).collect();
    can_be_reached(there.get_bounds(), &screens).then_some(there)
}

/// Said each time it's moved or made bigger or smaller by hand, and once more as it closes, with `now`.
pub fn keep(bounds: WindowBounds, now: bool) {
    let line = line(bounds);
    let Ok(mut last) = LAST.lock() else { return };
    if last.as_ref().is_some_and(|(before, at)| *before == line || (!now && at.elapsed() < EVERY)) {
        return;
    }
    if let Some(file) = settings::beside(FILE)
        && let Err(error) = std::fs::write(file, &line)
    {
        eprintln!("window: its place couldn't be kept: {error}");
    }
    *last = Some((line, Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, wide: f32, high: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(wide), px(high)) }
    }

    #[test]
    fn comes_back_as_it_was() {
        for bounds in
            [WindowBounds::Windowed(at(-900., 40., 1200., 800.)), WindowBounds::Maximized(at(10., 20., 900., 700.))]
        {
            assert_eq!(line(read(&line(bounds)).unwrap()), line(bounds));
        }
        assert!(matches!(read("10 20 900 700 filled"), Some(WindowBounds::Maximized(_))));
        for wrong in ["", "1 2 3", "a b c d", "0 0 10 10", "NaN 0 900 700"] {
            assert!(read(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn not_where_no_screen_is() {
        let screens = [at(0., 0., 1920., 1080.), at(1920., 0., 1280., 1024.)];
        assert!(can_be_reached(at(100., 100., 1200., 800.), &screens));
        assert!(can_be_reached(at(2500., 100., 1200., 800.), &screens), "on the second");
        assert!(!can_be_reached(at(2500., 100., 1200., 800.), &screens[..1]), "which is unplugged");
        assert!(!can_be_reached(at(100., -400., 1200., 800.), &screens), "its top is above the screen");
    }
}
