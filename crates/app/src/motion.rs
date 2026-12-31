// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How things on screen move: how far along something is, and whether the next frame looks different. With Reduce
//! Motion on, in the Mac's Accessibility settings, everything is where it's going at once, and what runs over and over
//! stands still.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

static REDUCED: AtomicBool = AtomicBool::new(false);

/// Reduce Motion is on.
pub fn is_reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// Asks the Mac about it; asked often, since it may be turned on at any time.
pub fn look() {
    REDUCED.store(asked_for(), Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
fn asked_for() -> bool {
    use objc2::msg_send;
    use objc2_app_kit::NSWorkspace;

    // SAFETY: a plain getter of NSWorkspace, there since macOS 10.12
    unsafe { msg_send![&*NSWorkspace::sharedWorkspace(), accessibilityDisplayShouldReduceMotion] }
}

/// "Animation effects" is off, in Windows' Accessibility settings.
#[cfg(not(target_os = "macos"))]
fn asked_for() -> bool {
    use windows::{
        Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
        core::BOOL,
    };
    let mut moves = BOOL::from(true);
    // SAFETY: a value of our own of the size this one is, to fill in
    let asked = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut moves).cast()), Default::default())
    };
    asked.is_ok() && !moves.as_bool()
}

/// All motion goes by this clock.
fn passed(since: Instant) -> Duration {
    since.elapsed()
}

/// Seconds since then, for what runs over and over: the same all the time with Reduce Motion.
pub fn beat(since: Instant) -> f32 {
    if is_reduced() { 0.5 } else { passed(since).as_secs_f32() }
}

/// Fast at first, for what comes; slow at first, for what goes; or both, for what moves aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Out,
    In,
    InOut,
}

impl Ease {
    /// How far it has moved, 0 to 1, when this part of its time has passed.
    fn at(self, part: f32) -> f32 {
        let part = part.clamp(0., 1.);
        match self {
            Self::Out => 1. - (1. - part).powi(3),
            Self::In => part.powi(2),
            Self::InOut if part < 0.5 => 4. * part.powi(3),
            Self::InOut => 1. - (2. - 2. * part).powi(3) / 2.,
        }
    }
}

/// Between two numbers, or two sizes: `part` of the way.
pub fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

/// How far something begun then is after `wait` and then `takes` milliseconds, 0 to 1.
pub fn come(since: Instant, wait: u64, takes: u64) -> f32 {
    come_at(passed(since), wait, takes, is_reduced())
}

fn come_at(passed: Duration, wait: u64, takes: u64, reduced: bool) -> f32 {
    if reduced {
        return 1.;
    }
    let after = passed.as_secs_f32() - wait as f32 / 1_000.;
    Ease::Out.at(after / (takes as f32 / 1_000.))
}

/// The part of `takes` milliseconds that has passed since then, 0 to 1: for what goes at the same speed all the way.
pub fn part(since: Instant, takes: u64) -> f32 {
    if is_reduced() { 1. } else { (passed(since).as_secs_f32() * 1_000. / takes as f32).min(1.) }
}

/// The same, slow at both ends: for what goes, and makes room.
pub fn fold(since: Instant, wait: u64, takes: u64) -> f32 {
    let after = passed(since).as_secs_f32() - wait as f32 / 1_000.;
    if is_reduced() { f32::from(after >= 0.) } else { Ease::InOut.at(after / (takes as f32 / 1_000.)) }
}

/// Whether something begun then isn't over yet, `takes` milliseconds on.
pub fn is_on(since: Instant, takes: u64) -> bool {
    !is_reduced() && passed(since) < Duration::from_millis(takes)
}

/// A number on its way from one to another. Sent somewhere else on its way, it goes on from where it is.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    from: f32,
    to: f32,
    since: Instant,
    takes: Duration,
    ease: Ease,
}

impl Glide {
    /// Already there.
    pub fn at(to: f32) -> Self {
        Self { from: to, to, since: Instant::now(), takes: Duration::ZERO, ease: Ease::Out }
    }

    /// Sets off to `to`, there in this many milliseconds.
    pub fn go(&mut self, to: f32, takes: u64, ease: Ease) {
        *self = Self { from: self.now(), to, since: Instant::now(), takes: Duration::from_millis(takes), ease };
    }

    pub fn to(&self) -> f32 {
        self.to
    }

    pub fn now(&self) -> f32 {
        self.after(passed(self.since), is_reduced())
    }

    fn after(&self, passed: Duration, reduced: bool) -> f32 {
        if reduced || passed >= self.takes {
            return self.to;
        }
        mix(self.from, self.to, self.ease.at(passed.as_secs_f32() / self.takes.as_secs_f32()))
    }

    /// Whether the next frame looks different.
    pub fn moves(&self) -> bool {
        self.moves_after(passed(self.since), is_reduced())
    }

    fn moves_after(&self, passed: Duration, reduced: bool) -> bool {
        !reduced && self.from != self.to && passed < self.takes
    }
}

/// Something that comes in, and later goes.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    shown: Glide,
    came: bool,
    going: bool,
    /// How many milliseconds it takes to come, and to go.
    takes: (u64, u64),
}

impl Default for Motion {
    fn default() -> Self {
        Self::taking(200, 160)
    }
}

impl Motion {
    pub fn taking(come: u64, go: u64) -> Self {
        Self { shown: Glide::at(0.), came: false, going: false, takes: (come, go) }
    }

    /// Begins to come in. Until then it isn't there.
    pub fn come(&mut self) {
        (self.came, self.going) = (true, false);
        self.shown.go(1., self.takes.0, Ease::Out);
    }

    pub fn has_come(&self) -> bool {
        self.came
    }

    pub fn go(&mut self) {
        if !self.going {
            self.going = true;
            self.shown.go(0., self.takes.1, Ease::In);
        }
    }

    pub fn is_going(&self) -> bool {
        self.going
    }

    pub fn is_gone(&self) -> bool {
        self.going && !self.shown.moves()
    }

    /// How much of it is there, 0 to 1.
    pub fn shown(&self) -> f32 {
        self.shown.now()
    }

    /// Whether the next frame looks different.
    pub fn moves(&self) -> bool {
        self.shown.moves()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Duration = Duration::from_millis(50);
    const WHOLE: Duration = Duration::from_millis(100);

    fn going(ease: Ease) -> Glide {
        let mut glide = Glide::at(0.);
        glide.go(10., 100, ease);
        // set off from exactly there
        Glide { from: 0., ..glide }
    }

    #[test]
    fn it_gets_there_and_then_nothing_is_drawn_again() {
        for ease in [Ease::Out, Ease::In, Ease::InOut] {
            let glide = going(ease);
            assert_eq!(glide.after(Duration::ZERO, false), 0.);
            assert_eq!((glide.after(WHOLE, false), glide.moves_after(WHOLE, false)), (10., false), "{ease:?}");
            assert!(glide.moves_after(HALF, false));
            let steps: Vec<f32> = (0..=20).map(|n| glide.after(HALF * n / 10, false)).collect();
            assert!(steps.is_sorted(), "{ease:?} goes back: {steps:?}");
        }
        assert!(going(Ease::Out).after(HALF, false) > 5. && going(Ease::In).after(HALF, false) < 5.);
        assert!(!Glide::at(4.).moves(), "at rest");
        let mut same = Glide::at(4.);
        same.go(4., 100, Ease::Out);
        assert!(!same.moves(), "there already");
    }

    #[test]
    fn with_reduce_motion_it_is_there_at_once() {
        let glide = going(Ease::Out);
        assert_eq!((glide.after(Duration::ZERO, true), glide.moves_after(Duration::ZERO, true)), (10., false));
        assert_eq!(come_at(Duration::ZERO, 500, 240, true), 1.);
    }

    #[test]
    fn lines_come_one_after_another() {
        let line = |n: u64| come_at(Duration::from_millis(200), n * 90, 240, false);
        assert!(line(0) > line(1) && line(1) > line(2) && line(2) > 0. && line(3) == 0.);
        assert_eq!(come_at(Duration::from_millis(330), 90, 240, false), 1.);
    }

    #[test]
    fn what_comes_can_go() {
        let mut motion = Motion::default();
        assert_eq!((motion.has_come(), motion.is_gone(), motion.shown()), (false, false, 0.));
        motion.come();
        assert!(motion.has_come() && motion.moves() && !motion.is_going());
        motion.go();
        assert!(motion.is_going());
        motion.come();
        assert!(!motion.is_going(), "asked back on its way out");
    }
}
