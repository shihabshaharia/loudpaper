// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Turning other sound down while the person dictates, and back to exactly where it was. The volume is theirs: it's
//! never left low, and a change they make meanwhile stands.

/// Where the volume is, 0 to 1, on one device: the app's own hands on the computer's sound.
pub trait Speaker {
    /// None when the device isn't there.
    fn volume(&self, device: &str) -> Option<f32>;
    fn set(&mut self, device: &str, volume: f32);
}

/// Devices round what they're set to. The volume keys move it by 1/16, much more than this.
const ROUNDING: f32 = 0.025;
/// Steps of a fade, one each time it's tended (60 times a second): a quarter of a second down, under half a second up.
const STEPS_DOWN: f32 = 15.;
const STEPS_UP: f32 = 26.;

#[derive(Clone, Debug, PartialEq)]
struct Turned {
    device: String,
    /// What it was, to go back to.
    was: f32,
    /// What it's turned down to.
    low: f32,
    going_back: bool,
    /// Between these it's as this left it: a device may take a moment to say what it was just set to.
    from: f32,
    to: f32,
    arrived: bool,
}

/// What's left to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// More of the fade: tend it again soon.
    Fading,
    /// It's low, and waits to be put back.
    Low,
    /// The device went away while it was low. Look for it now and then.
    Away,
    /// Nothing of this is on the volume.
    Free,
}

#[derive(Debug, Default)]
pub struct Quieter {
    turned: Option<Turned>,
}

impl Quieter {
    /// What a Loudpaper that ended without warning left behind, from [`Quieter::record`]; on its way back.
    pub fn left(record: &str) -> Self {
        let read = || {
            let mut lines = record.lines();
            let device = lines.next().filter(|d| !d.is_empty())?.to_string();
            let mut number = || lines.next()?.parse::<f32>().ok().filter(|v| (0. ..=1.).contains(v));
            let (was, low) = (number()?, number()?);
            let arrived = lines.next() == Some("low");
            // it may have ended halfway down
            let from = if arrived { low } else { was };
            Some(Turned { device, was, low, going_back: true, from, to: low, arrived: false })
        };
        Self { turned: read().filter(|t| t.low < t.was) }
    }

    /// What to keep in a file while the volume is low, so it's put back whatever happens; None when there's nothing.
    pub fn record(&self) -> Option<String> {
        let t = self.turned.as_ref()?;
        let state = if t.arrived && !t.going_back { "low" } else { "fading" };
        Some(format!("{}\n{}\n{}\n{state}\n", t.device, t.was, t.low))
    }

    pub fn is_low(&self) -> bool {
        self.turned.is_some()
    }

    /// Turns `device` down to `share` of what it is now, or of what it was if it's still low from before. False when
    /// there's nothing to turn down.
    pub fn lower(&mut self, speaker: &impl Speaker, device: &str, share: f32) -> bool {
        if let Some(turned) = &mut self.turned
            && turned.device == device
            && speaker.volume(device).is_some_and(|now| turned.is_ours(now))
        {
            turned.low = turned.was * share;
            turned.going_back = false;
            turned.arrived = false;
            return true;
        }
        // one that's low on another device goes back first: see `tend`
        if self.turned.is_some() {
            return false;
        }
        let Some(was) = speaker.volume(device).filter(|now| *now > ROUNDING * 2.) else { return false };
        let low = was * share;
        self.turned =
            Some(Turned { device: device.into(), was, low, going_back: false, from: was, to: was, arrived: false });
        true
    }

    /// Starts putting it back.
    pub fn back(&mut self) {
        if let Some(turned) = self.turned.as_mut().filter(|t| !t.going_back) {
            turned.going_back = true;
            turned.arrived = false;
        }
    }

    /// Puts it back at once, with no fade: Loudpaper is closing.
    pub fn back_now(&mut self, speaker: &mut impl Speaker) {
        if let Some(turned) = self.turned.take() {
            match speaker.volume(&turned.device) {
                Some(now) if turned.is_ours(now) => speaker.set(&turned.device, turned.was),
                Some(_) => {}
                // still away: kept for the next start
                None => self.turned = Some(turned),
            }
        }
    }

    /// The next step of a fade.
    pub fn tend(&mut self, speaker: &mut impl Speaker) -> Next {
        let Some(turned) = &mut self.turned else { return Next::Free };
        let Some(now) = speaker.volume(&turned.device) else { return Next::Away };
        if !turned.is_ours(now) {
            // they changed it themselves, or the device did: it's theirs again
            self.turned = None;
            return Next::Free;
        }
        if turned.arrived {
            // by now the device says what it was set to, so anything else is theirs
            if (now - turned.to).abs() <= ROUNDING {
                turned.from = turned.to;
            }
            return Next::Low;
        }
        let (goal, steps) = if turned.going_back { (turned.was, STEPS_UP) } else { (turned.low, STEPS_DOWN) };
        let step = (turned.was - turned.low) / steps;
        let next = if turned.to < goal { (turned.to + step).min(goal) } else { (turned.to - step).max(goal) };
        speaker.set(&turned.device, next);
        (turned.from, turned.to) = (now, next);
        if next != goal {
            return Next::Fading;
        }
        if !turned.going_back {
            turned.arrived = true;
            return Next::Low;
        }
        // back where it was: once more if the device didn't take it
        if speaker.volume(&turned.device).is_some_and(|now| (now - goal).abs() > ROUNDING) {
            return Next::Fading;
        }
        self.turned = None;
        Next::Free
    }
}

impl Turned {
    fn is_ours(&self, now: f32) -> bool {
        (self.from.min(self.to) - ROUNDING..=self.from.max(self.to) + ROUNDING).contains(&now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Made-up devices, which round to 1/64 as real ones do.
    #[derive(Default)]
    struct Made(HashMap<String, f32>);

    impl Speaker for Made {
        fn volume(&self, device: &str) -> Option<f32> {
            self.0.get(device).copied()
        }
        fn set(&mut self, device: &str, volume: f32) {
            if let Some(now) = self.0.get_mut(device) {
                *now = (volume * 64.).round() / 64.;
            }
        }
    }

    fn speakers(volume: f32) -> Made {
        Made(HashMap::from([("speakers".into(), volume)]))
    }

    fn settle(quieter: &mut Quieter, made: &mut Made) -> Next {
        for _ in 0..200 {
            let next = quieter.tend(made);
            if next != Next::Fading {
                return next;
            }
        }
        panic!("never ends");
    }

    #[test]
    fn it_goes_down_and_back_to_exactly_where_it_was() {
        for was in [0.09375, 0.25, 0.5, 0.8125, 1.] {
            for share in [0., 0.1, 0.2, 0.5] {
                let (mut made, mut quieter) = (speakers(was), Quieter::default());
                assert!(quieter.lower(&made, "speakers", share));
                assert_eq!(settle(&mut quieter, &mut made), Next::Low);
                assert!((made.0["speakers"] - was * share).abs() < 0.01, "{was} {share}");
                assert_eq!(quieter.tend(&mut made), Next::Low, "and stays there");
                quieter.back();
                assert_eq!(settle(&mut quieter, &mut made), Next::Free);
                assert_eq!(made.0["speakers"], was);
                assert_eq!(quieter.record(), None);
            }
        }
    }

    #[test]
    fn it_fades_in_small_steps() {
        let (mut made, mut quieter) = (speakers(1.), Quieter::default());
        quieter.lower(&made, "speakers", 0.);
        let mut before = 1.;
        while quieter.tend(&mut made) == Next::Fading {
            assert!(before - made.0["speakers"] < 0.09);
            before = made.0["speakers"];
        }
    }

    #[test]
    fn many_short_dictations_never_wear_it_down() {
        let (mut made, mut quieter) = (speakers(0.75), Quieter::default());
        for n in 0..500 {
            assert!(quieter.lower(&made, "speakers", 0.2));
            // let go of halfway down, and pressed again halfway back
            for _ in 0..n % 23 {
                quieter.tend(&mut made);
            }
            quieter.back();
            for _ in 0..n % 31 {
                quieter.tend(&mut made);
            }
        }
        quieter.back();
        settle(&mut quieter, &mut made);
        assert_eq!(made.0["speakers"], 0.75);
    }

    #[test]
    fn what_they_change_themselves_stands() {
        for (low, theirs) in [(true, 0.4), (true, 0.), (true, 1.), (false, 0.0)] {
            let (mut made, mut quieter) = (speakers(0.8), Quieter::default());
            quieter.lower(&made, "speakers", 0.2);
            if low {
                settle(&mut quieter, &mut made);
            } else {
                quieter.tend(&mut made);
            }
            made.0.insert("speakers".into(), theirs);
            quieter.back();
            assert_eq!(settle(&mut quieter, &mut made), Next::Free);
            assert_eq!(made.0["speakers"], theirs);
        }
    }

    #[test]
    fn one_press_of_a_volume_key_counts_as_theirs() {
        let (mut made, mut quieter) = (speakers(1.), Quieter::default());
        quieter.lower(&made, "speakers", 0.);
        settle(&mut quieter, &mut made);
        quieter.tend(&mut made);
        made.0.insert("speakers".into(), 1. / 16.);
        quieter.back();
        assert_eq!(settle(&mut quieter, &mut made), Next::Free);
        assert_eq!(made.0["speakers"], 1. / 16.);
    }

    #[test]
    fn already_silent_is_left_alone() {
        let mut quieter = Quieter::default();
        assert!(!quieter.lower(&speakers(0.), "speakers", 0.2));
        assert!(!quieter.lower(&Made::default(), "a monitor with no volume", 0.2));
        assert!(!quieter.is_low());
    }

    #[test]
    fn headphones_pulled_out_are_put_back_when_they_return() {
        let (mut made, mut quieter) = (speakers(0.6), Quieter::default());
        quieter.lower(&made, "speakers", 0.2);
        settle(&mut quieter, &mut made);
        let low = made.0.remove("speakers").unwrap();
        quieter.back();
        assert_eq!(quieter.tend(&mut made), Next::Away);
        made.0.insert("others".into(), 0.5);
        assert!(!quieter.lower(&made, "others", 0.2), "one at a time");
        made.0.insert("speakers".into(), low);
        assert_eq!(settle(&mut quieter, &mut made), Next::Free);
        assert!((made.0["speakers"] - 0.6).abs() < 0.01);
        assert_eq!(made.0["others"], 0.5);
    }

    #[test]
    fn after_a_crash_the_next_one_puts_it_back() {
        for steps in [0, 1, 7, 100] {
            let (mut made, mut quieter) = (speakers(0.5), Quieter::default());
            quieter.lower(&made, "speakers", 0.2);
            for _ in 0..steps {
                quieter.tend(&mut made);
            }
            let mut after = Quieter::left(&quieter.record().unwrap());
            assert_eq!(settle(&mut after, &mut made), Next::Free);
            assert_eq!(made.0["speakers"], 0.5, "after {steps}");
        }
        // unless they turned it up themselves since
        let (mut made, mut quieter) = (speakers(0.5), Quieter::default());
        quieter.lower(&made, "speakers", 0.2);
        settle(&mut quieter, &mut made);
        made.0.insert("speakers".into(), 0.3);
        let mut after = Quieter::left(&quieter.record().unwrap());
        assert_eq!(settle(&mut after, &mut made), Next::Free);
        assert_eq!(made.0["speakers"], 0.3);
        for broken in ["", "speakers", "speakers\nhalf\n0.1\nlow", "speakers\n0.1\n0.5\nlow", "speakers\n9\n0.1\nlow"] {
            assert!(!Quieter::left(broken).is_low(), "{broken:?}");
        }
    }

    #[test]
    fn closing_puts_it_back_at_once() {
        let (mut made, mut quieter) = (speakers(0.5), Quieter::default());
        quieter.lower(&made, "speakers", 0.);
        settle(&mut quieter, &mut made);
        quieter.back_now(&mut made);
        assert_eq!(made.0["speakers"], 0.5);
        assert_eq!(quieter.record(), None);
    }
}
