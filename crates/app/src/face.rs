// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The bars of a dictation become the face, the app's sign: the voice goes quiet, two bars stay standing and are the
//! eyes, the others sink and run together into the smile. scripts/voice-to-face.py draws the same for the web page.
//! After that it's alive, as on the web page: its mouth is a wave while it hears somebody, a smile when they stop.

use crate::look::{DARK, VOICE, rgb};
use crate::motion::{self, mix};
use gpui::{App, Bounds, IntoElement, PathBuilder, Pixels, Rgba, Styled, Window, canvas, point, px, quad, size};
use std::time::Instant;

/// All of it, with the blink at the end: after this it's still.
const TAKES: f32 = 4.4;
/// What it's drawn on, in the units of the numbers here: the icon's grid, with room at the sides for the bars.
const WIDE: f32 = 1_010.;
const HIGH: f32 = 860.;

/// The smile, as points evenly along it from the middle of the icon.
const SMILE: [(f32, f32); 25] = [
    (-244.0, 146.0),
    (-231.0, 124.2),
    (-213.0, 106.4),
    (-189.5, 97.5),
    (-164.9, 102.5),
    (-144.9, 118.0),
    (-130.0, 138.6),
    (-117.5, 160.7),
    (-101.1, 180.1),
    (-81.6, 196.4),
    (-59.8, 209.3),
    (-36.1, 218.7),
    (-11.5, 225.1),
    (13.7, 228.3),
    (39.1, 228.7),
    (64.4, 226.4),
    (89.3, 221.2),
    (113.5, 213.5),
    (136.9, 203.5),
    (158.9, 190.7),
    (179.5, 175.8),
    (198.4, 158.9),
    (215.6, 140.1),
    (230.8, 119.7),
    (244.0, 98.0),
];

/// The syllables said: when, how loud, and how much of each a bar shows.
#[rustfmt::skip]
const SAID: [(f32, f32, [f32; 11]); 7] = [
    (0.02, 0.55, [0.33, 0.52, 0.65, 0.50, 0.63, 1.00, 0.59, 0.55, 0.78, 0.56, 0.39]),
    (0.24, 0.95, [0.43, 0.57, 0.53, 0.55, 0.94, 0.99, 0.81, 0.84, 0.63, 0.67, 0.35]),
    (0.47, 0.60, [0.44, 0.51, 0.56, 0.75, 0.67, 1.00, 0.98, 0.55, 0.60, 0.45, 0.32]),
    (0.78, 1.00, [0.53, 0.50, 0.48, 0.78, 0.65, 1.00, 0.66, 0.50, 0.50, 0.47, 0.42]),
    (1.00, 0.70, [0.53, 0.58, 0.55, 0.50, 0.63, 1.00, 0.78, 0.79, 0.45, 0.37, 0.52]),
    (1.24, 0.85, [0.45, 0.46, 0.54, 0.53, 0.64, 0.63, 0.97, 0.69, 0.47, 0.60, 0.35]),
    (1.52, 0.42, [0.31, 0.55, 0.76, 0.50, 0.95, 0.72, 0.60, 0.50, 0.54, 0.59, 0.42]),
];

/// The bars that stay standing.
const EYES: [usize; 2] = [3, 7];
const GAP: f32 = 74.;

fn soft(part: f32) -> f32 {
    let v = part.clamp(0., 1.);
    v * v * v * (v * (v * 6. - 15.) + 10.)
}

/// Let go at 0, it goes to 1, a little past it, and settles.
pub fn spring(t: f32, speed: f32, damping: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    let turn = speed * (1. - damping * damping).sqrt();
    1. - (-damping * speed * t).exp() * ((turn * t).cos() + damping * speed / turn * (turn * t).sin())
}

fn voice(t: f32, bar: usize) -> f32 {
    let from_middle = (bar as f32 - 5.).abs();
    let said = SAID.iter().map(|(at, loud, shape)| {
        let since = t - at - 0.018 * from_middle;
        if since <= 0. {
            return 0.;
        }
        loud * shape[bar] * (1. - (-since / 0.035).exp()) * (-(since - 0.06).max(0.) / 0.15).exp()
    });
    said.fold(0., f32::max) + 0.03
}

/// A line of one width and colour with round ends; 0 is as the voice is drawn, 1 as the face is.
struct Stroke {
    along: Vec<(f32, f32)>,
    width: f32,
    white: f32,
}

struct Scene {
    wide: f32,
    high: f32,
    round: f32,
    strokes: Vec<Stroke>,
}

fn scene(t: f32) -> Scene {
    // how far each point is on its way: the middle goes first, the ends follow
    let gone = |u: f32| spring(t - 1.78 - 0.09 * (2. * u - 1.).powi(2), 5.5, 0.68);
    let join = soft((gone(0.5) - 0.12) / 0.42);
    let grin = 0.5 * (spring(t - 3.15, 6., 0.72) - soft((t - 3.9) / 0.5));
    let blink = if t < 3.87 { soft((t - 3.76) / 0.09) } else { 1. - soft((t - 3.87) / 0.19) };
    let width = |gone: f32| mix(36., 75., mix(gone.clamp(0., 1.), gone, 0.4));
    // `from`: where on the row of bars, in bars from the middle
    let place = |u: f32, from: f32| {
        let end = u * (SMILE.len() - 1) as f32;
        let n = (end as usize).min(SMILE.len() - 2);
        let (a, b, part) = (SMILE[n], SMILE[n + 1], end - n as f32);
        let far = (2. * u - 1.).powi(2);
        let x = mix(a.0, b.0, part) + (u - 0.5) * 22. * grin;
        let y = mix(a.1, b.1, part) + (7. - 16. * far) * grin - blink * 8. * far;
        let row = mix(from, (u - 0.5) * 10., join) * GAP;
        (mix(row, x, gone(u)), mix(0., y, gone(u)))
    };
    let mut strokes = Vec::new();
    let mouth: Vec<usize> = (0..11).filter(|bar| !EYES.contains(bar)).collect();
    if join < 1. {
        let hush = soft((t - 1.62) / 0.4);
        for (n, &bar) in mouth.iter().enumerate() {
            let u = n as f32 / 8.;
            let (x, y) = place(u, bar as f32 - 5.);
            let half = 100. * voice(t, bar) * (1. - hush);
            let width = width(gone(u)) * (1. - 0.4 * join);
            strokes.push(Stroke { along: vec![(x, y - half), (x, y + half)], width, white: gone(u) });
        }
    }
    if join > 0. {
        let bar_at = |u: f32| {
            let n = ((u * 8.) as usize).min(7);
            mix(mouth[n] as f32, mouth[n + 1] as f32, u * 8. - n as f32) - 5.
        };
        let along = (0..=48).map(|n| n as f32 / 48.).map(|u| place(u, bar_at(u))).collect();
        strokes.push(Stroke { along, width: width(gone(0.25)) * join, white: gone(0.5) });
    }
    for (n, bar) in EYES.into_iter().enumerate() {
        let late = n as f32;
        let up = spring(t - 1.86 - 0.06 * late, 6., 0.62);
        let said = 200. * voice(t, bar);
        let bar_high = 36. + mix(said, said.max(108.), soft((t - 1.36 - 0.05 * late) / 0.42));
        let high = mix(bar_high, 184. * (1. - 0.88 * blink), up);
        let wide = mix(36., 80. + 16. * blink, up.clamp(0., 1.));
        let x = mix((bar as f32 - 5.) * GAP, if n == 0 { -136. } else { 136. }, up);
        let y = mix(0., 16. * blink - 116., up);
        // open it stands; shut it's a lid, lying
        let (dx, dy) = (((wide - high) / 2.).max(0.), ((high - wide) / 2.).max(0.));
        let white = if n == 0 { up } else { 0. };
        strokes.push(Stroke { along: vec![(x - dx, y - dy), (x + dx, y + dy)], width: wide.min(high), white });
    }
    let grown = spring(t - 1.8, 5.3, 0.76);
    Scene {
        wide: mix(1_000., 824., spring(t - 1.84, 5.3, 0.72)),
        high: mix(300., 824., grown),
        round: mix(150., 185., grown.clamp(0., 1.)),
        strokes,
    }
}

/// How the face is at a moment, once it's there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Alive {
    /// How much of the smile is a wave: 0 when nobody talks, 1 while it hears them.
    pub hears: f32,
    /// How loud they are, 0 to 1.
    pub loud: f32,
    /// Seconds, for what sways.
    pub clock: f32,
    /// 1 with the eyes shut.
    pub blink: f32,
}

/// How far shut the eyes are, that long after it became a face: now and then, for a moment.
pub fn blinks(t: f32) -> f32 {
    let t = t.max(0.) % 4.3 - 3.9;
    if t < 0.11 { soft(t / 0.09) } else { 1. - soft((t - 0.11) / 0.19) }
}

fn alive(how: Alive) -> Scene {
    let mut scene = scene(TAKES);
    let [mouth, eyes @ ..] = &mut scene.strokes[..] else { return scene };
    let last = (mouth.along.len() - 1) as f32;
    for (n, (x, y)) in mouth.along.iter_mut().enumerate() {
        let u = n as f32 / last;
        let sways = (u * 11. - how.clock * 10.).sin() * 46. + (u * 17. + how.clock * 12.).sin() * 16.;
        let hum = sways * mix(0.12, 1., how.loud) * (std::f32::consts::PI * (0.1 + 0.8 * u)).sin();
        *x = mix(*x, 488. * u - 244., how.hears);
        *y = mix(*y, *y * 0.35 + 106.6 + hum, how.hears);
    }
    for eye in eyes {
        // a little taller on the loud parts
        let high = 184. * mix(1., 0.92 + 0.14 * how.loud, how.hears) * (1. - 0.88 * how.blink);
        let wide = 80. + 16. * how.blink;
        let (x, y) = (eye.along[0].0.signum() * 136., 16. * how.blink - 116.);
        let (dx, dy) = (((wide - high) / 2.).max(0.), ((high - wide) / 2.).max(0.));
        (eye.along, eye.width) = (vec![(x - dx, y - dy), (x + dx, y + dy)], wide.min(high));
    }
    scene
}

/// The face, listening or not, this high.
pub fn listening_face(how: Alive, high: f32) -> impl IntoElement {
    drawn(alive(how), high)
}

/// Whether one begun then still moves.
pub fn moves(since: Instant) -> bool {
    motion::is_on(since, (TAKES * 1_000.) as u64)
}

/// The voice becoming the face, begun then, this high. Still, as the face, once it's over and with Reduce Motion.
pub fn voice_to_face(since: Instant, high: f32) -> impl IntoElement {
    let t = if moves(since) { since.elapsed().as_secs_f32() } else { TAKES };
    drawn(scene(t), high)
}

fn drawn(scene: Scene, high: f32) -> impl IntoElement {
    let draw = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let (one, middle) = (high / HIGH, bounds.center());
        let around = Bounds::centered_at(middle, size(px(scene.wide * one), px(scene.high * one)));
        window.paint_quad(quad(around, px(scene.round * one), rgb(DARK), px(0.), rgb(DARK), Default::default()));
        let at = |(x, y): (f32, f32)| middle + point(px(x * one), px(y * one));
        for stroke in &scene.strokes {
            let colour = blend(rgb(VOICE), stroke.white);
            let half = stroke.width / 2.;
            for &(x, y) in [stroke.along.first(), stroke.along.last()].into_iter().flatten() {
                let end = Bounds::centered_at(at((x, y)), size(px(stroke.width * one), px(stroke.width * one)));
                window.paint_quad(quad(end, px(half * one), colour, px(0.), colour, Default::default()));
            }
            let mut line = PathBuilder::stroke(px(stroke.width * one));
            line.move_to(at(stroke.along[0]));
            stroke.along[1..].iter().for_each(|&to| line.line_to(at(to)));
            if let Ok(line) = line.build() {
                window.paint_path(line, colour);
            }
        }
    };
    canvas(|_, _, _| (), draw).w(px(high * WIDE / HIGH)).h(px(high)).flex_none()
}

/// From the voice's colour to the paper's, as it's nearly all the way.
fn blend(from: Rgba, white: f32) -> Rgba {
    let part = soft((white - 0.12) / 0.75);
    let paper = Rgba { r: 250. / 255., g: 249. / 255., b: 245. / 255., a: 1. };
    Rgba { r: mix(from.r, paper.r, part), g: mix(from.g, paper.g, part), b: mix(from.b, paper.b, part), a: 1. }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_as_eleven_bars_and_ends_as_the_face() {
        let bars = scene(0.3);
        assert_eq!(bars.strokes.len(), 11);
        assert!(bars.strokes.iter().all(|s| s.width == 36. && s.white == 0.), "all as the voice is drawn");
        assert_eq!((bars.wide, bars.high), (1_000., 300.));
        let face = scene(TAKES);
        assert_eq!(face.strokes.len(), 3, "a smile and two eyes");
        assert!((face.wide - 824.).abs() < 3. && (face.high - 824.).abs() < 3.);
        for (n, x) in [(1, -136.), (2, 136.)] {
            let (top, foot) = (face.strokes[n].along[0], face.strokes[n].along[1]);
            assert!((top.0 - x).abs() < 1. && (foot.1 - top.1 - 104.).abs() < 3., "{top:?} {foot:?}");
        }
    }

    #[test]
    fn it_listens_with_a_wave_and_smiles_after() {
        let (still, face) = (alive(Alive::default()), scene(TAKES));
        for (a, b) in still.strokes.iter().zip(&face.strokes) {
            assert!((a.width - b.width).abs() < 2., "the one the voice became");
            assert!(a.along.iter().zip(&b.along).all(|(a, b)| (a.0 - b.0).abs() < 2. && (a.1 - b.1).abs() < 2.));
        }
        let mut lowest = [f32::MAX, f32::MIN];
        for n in 0..240 {
            let how = Alive { hears: 1., loud: 1., clock: n as f32 / 60., blink: blinks(n as f32 / 30.) };
            let frame = alive(how);
            let mouth = &frame.strokes[0];
            for (x, y) in &mouth.along {
                assert!(y - mouth.width / 2. > 10. && y + mouth.width / 2. < 380. && x.abs() < 246., "{x} {y}");
                lowest = [lowest[0].min(*y), lowest[1].max(*y)];
            }
        }
        assert!(lowest[1] - lowest[0] > 90., "it moves: {lowest:?}");
        assert_eq!((blinks(1.), blinks(4.2) < 0.2, blinks(4.) > 0.99), (0., true, true));
        let frames: Vec<f32> = (0..1000).map(|n| blinks(n as f32 / 60.)).collect();
        assert!(frames.windows(2).all(|two| (two[0] - two[1]).abs() < 0.4));
    }

    #[test]
    fn nothing_jumps_and_nothing_leaves_the_box() {
        let frames: Vec<Scene> = (0..=528).map(|n| scene(n as f32 / 120.)).collect();
        for (n, two) in frames.windows(2).enumerate() {
            // the eyes are last in every frame
            for eye in 1..=2 {
                let [a, b] = [&two[0], &two[1]].map(|s| s.strokes[s.strokes.len() - eye].along[0]);
                assert!((a.0 - b.0).abs() < 16. && (a.1 - b.1).abs() < 26., "frame {n}: {a:?} {b:?}");
            }
        }
        for (n, frame) in frames.iter().enumerate() {
            for stroke in &frame.strokes {
                for (x, y) in &stroke.along {
                    let half = stroke.width / 2.;
                    assert!(x.abs() + half < frame.wide / 2. && y.abs() + half < frame.high / 2., "frame {n}: {x} {y}");
                }
            }
        }
    }
}
