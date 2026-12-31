// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/asr/echoDetect.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/echoDetect.test.ts.

//! Is the other side's voice reaching the mic (no headphones)? Decided from the audio, not the words: the mic's
//! loudness envelope is compared with the Mac's sound's over 2 s windows while both carry sound; their voice from the
//! speakers makes the two move together, a little late, at the same lag every time. Two people talking over each
//! other correlate now and then, at random lags; so echo is a rate (a good share of the active windows) at a steady
//! lag, never a count. Without this evidence no line is ever hidden as an echo: with headphones a short reply that
//! repeats their words is the person's own.
//!
//! Once the room's lag is known, each mic line is also judged on its own span ([`EchoDetector::over`]): the windows
//! have holes, and the leak's level on the mic tells the person's own voice apart from their copy. The envelopes of
//! the last two hours are kept (10 ms blocks, 2.9 MB a track) and every verdict given is remembered.
//!
//! The two tracks can also sit apart on meeting time, the mic a steady way behind theirs for a whole meeting (830 ms
//! in one of Yogurt's, on built-in speakers). Windows that follow at none of the room's lags are looked at again out
//! to 2 s; an offset is believed only when a good share of the windows agree on one lag, strongly.

use crate::echo::{EchoCheck, Moment, Ms, Seg, echo_ids, plain_copies};
use crate::transcript::{Line, Track};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};

const BLOCK_MS: Ms = 10;
const WINDOW_BLOCKS: i64 = 200;
const WINDOW_MS: Ms = WINDOW_BLOCKS * BLOCK_MS;
const MAX_LAG_BLOCKS: i64 = 30;
/// The far search, for tracks that sit apart: 310 ms to 2 s.
const FAR_MAX_LAG_BLOCKS: i64 = 200;
/// Two hours of envelope.
const RING_BLOCKS: i64 = 2 * 3_600 * 100;
/// They are talking in a window from this mean level up; the mic shows something from this up.
const THEM_LOUD: f64 = 0.004;
const ME_SOME: f64 = 0.0006;
const CORRELATED: f64 = 0.6;
/// Evidence: at least this many windows with both sides active, and either most of them correlated (a room has more
/// than one path from the speakers to the mic), or a good share of them at one steady lag.
const MIN_ACTIVE: usize = 10;
const MIN_RATE: f64 = 0.4;
const MIN_STEADY: f64 = 0.7;
const STRONG_RATE: f64 = 0.55;
/// An offset between the tracks: this many windows looked at far, a good share at one lag, following closely.
const FAR_MIN_ACTIVE: usize = 15;
const FAR_STRONG: f64 = 0.7;
/// A line is judged on its own audio only with this much of their speech inside it (blocks of 10 ms).
const LINE_MIN_SPEAKING: usize = 20;
/// A lag behind this share of the correlated windows is one the room has (a second path from the speakers).
const KNOWN_LAG_SHARE: f64 = 0.2;
const LAG_SLACK: i64 = 2;
/// The mic over the whole line may be this many times the leak's usual level and still be judged by the words.
const LOUD_RATIO: f64 = 2.0;
/// Nothing on the mic but their voice: it follows their track closely, at the leak's level, over a good part of it.
const PURE_CORR: f64 = 0.8;
const PURE_RATIO: f64 = 1.5;
const PURE_COVER: f64 = 0.4;

/// Where a mic line is cut in two: the person talks alone for at least this long, 1.2 s (a line has no pause of even
/// half of that, so that's words of theirs),
const ALONE_BLOCKS: usize = 120;
/// and the other side for this long, 1.5 s, in the same line: a "haa" in the middle of what the person says isn't enough
/// to take the line for a copy, and cutting there would only make it harder to read.
const BOTH_BLOCKS: usize = 150;
/// They are still talking over a pause this short, 1 s, and for this long after: the room's tail, 0.3 s.
const PAUSE_BLOCKS: i64 = 100;
const TAIL_BLOCKS: i64 = 30;

const ME: usize = 0;
const THEM: usize = 1;

#[derive(Clone, Copy, Debug)]
struct Far {
    lag: i64,
    corr: f64,
    ratio: f64,
    window: i64,
}

pub struct EchoDetector {
    envelope: [Vec<f32>; 2],
    latest: [i64; 2],
    next_check: i64,
    /// Windows where both sides carried sound.
    active: usize,
    /// Of those, the windows where the mic followed their track: at what lag (blocks), and how loud the mic was.
    lags: Vec<i64>,
    ratios: Vec<f64>,
    correlated: HashSet<i64>,
    /// Every span judged, by offset, start and end.
    verdicts: HashMap<(i64, Ms, Ms), Moment>,
    /// Windows the room's lags did not explain, waiting for the mic to reach 2 s past them; and what was found there.
    far_pending: VecDeque<i64>,
    far_active: usize,
    far: Vec<Far>,
    steady_at: Option<(usize, usize, usize)>,
    steady: Vec<Far>,
    offset: i64,
    /// The lines last split showed the mic hears them, by the words.
    copied: bool,
}

impl Default for EchoDetector {
    fn default() -> Self {
        Self::new()
    }
}

/// Counts in the order first seen, as a JavaScript Map keeps them, so ties go the same way.
fn counts(values: impl IntoIterator<Item = i64>) -> Vec<(i64, usize)> {
    let mut out: Vec<(i64, usize)> = Vec::new();
    for v in values {
        match out.iter_mut().find(|(k, _)| *k == v) {
            Some((_, n)) => *n += 1,
            None => out.push((v, 1)),
        }
    }
    out
}

fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        cov += x * y;
        va += x * x;
        vb += y * y;
    }
    if va > 0.0 && vb > 0.0 { cov / (va * vb).sqrt() } else { 0.0 }
}

impl EchoDetector {
    pub fn new() -> Self {
        Self {
            envelope: [vec![0.0; RING_BLOCKS as usize], vec![0.0; RING_BLOCKS as usize]],
            latest: [-1, -1],
            next_check: WINDOW_BLOCKS,
            active: 0,
            lags: Vec::new(),
            ratios: Vec::new(),
            correlated: HashSet::new(),
            verdicts: HashMap::new(),
            far_pending: VecDeque::new(),
            far_active: 0,
            far: Vec::new(),
            steady_at: None,
            steady: Vec::new(),
            offset: 0,
            copied: false,
        }
    }

    /// Sound from one side at 16 kHz, starting at `ms` of meeting time.
    pub fn push(&mut self, track: Track, ms: Ms, samples: &[f32]) {
        let t = if track == Track::Me { ME } else { THEM };
        let first = ms.div_euclid(BLOCK_MS);
        let per = 16 * BLOCK_MS as usize;
        // a jump forward (a pause, a restart) leaves blocks from two hours ago in the ring: they are silence now
        if first > self.latest[t] + 1 {
            for i in (self.latest[t] + 1).max(first - RING_BLOCKS)..first {
                self.envelope[t][i.rem_euclid(RING_BLOCKS) as usize] = 0.0;
            }
        }
        for (b, block) in samples.chunks(per).enumerate() {
            let index = first + b as i64;
            if index < 0 {
                continue;
            }
            let sum: f64 = block.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
            self.envelope[t][index.rem_euclid(RING_BLOCKS) as usize] = (sum / block.len().max(1) as f64).sqrt() as f32;
            self.latest[t] = self.latest[t].max(index);
        }
        // a window is looked at once both tracks have reached past it (the mic's lagged blocks included); a gap in
        // either track lets the window go unchecked rather than hold every later one
        loop {
            let ready =
                self.latest[THEM] >= self.next_check - 1 && self.latest[ME] >= self.next_check + MAX_LAG_BLOCKS - 1;
            if ready {
                self.check(self.next_check - WINDOW_BLOCKS, self.next_check);
            } else if self.latest[THEM] <= self.next_check + 2 * WINDOW_BLOCKS {
                break;
            }
            self.next_check += WINDOW_BLOCKS;
        }
        while let Some(&from) = self.far_pending.front() {
            if self.latest[ME] < from + WINDOW_BLOCKS + FAR_MAX_LAG_BLOCKS - 1 {
                break;
            }
            self.far_pending.pop_front();
            self.check_far(from);
        }
        // a mic that stopped: an hour of windows at most waits for it
        if self.far_pending.len() > 1_800 {
            self.far_pending.pop_front();
        }
    }

    /// Recorded, and within the last two hours.
    fn in_ring(&self, t: usize, index: i64) -> bool {
        index >= 0 && index <= self.latest[t] && index > self.latest[t] - RING_BLOCKS
    }

    /// A block nobody recorded is silence.
    fn at(&self, t: usize, index: i64) -> f64 {
        if self.in_ring(t, index) { f64::from(self.envelope[t][index.rem_euclid(RING_BLOCKS) as usize]) } else { 0.0 }
    }

    /// One 2 s window of their track against the mic's, at lags of 0 to 300 ms.
    fn check(&mut self, from: i64, to: i64) {
        let them: Vec<f64> = (from..to).map(|i| self.at(THEM, i)).collect();
        let me: Vec<Vec<f64>> =
            (0..=MAX_LAG_BLOCKS).map(|lag| (from..to).map(|i| self.at(ME, i + lag)).collect()).collect();
        if mean(&them) < THEM_LOUD || mean(&me[0]) < ME_SOME {
            return;
        }
        self.active += 1;
        // only the moments they are speaking count: the person's own words in the same window would drown a faint leak
        let speaking: Vec<bool> = them.iter().map(|&v| v >= THEM_LOUD).collect();
        let pick = |xs: &[f64]| xs.iter().zip(&speaking).filter(|(_, s)| **s).map(|(v, _)| *v).collect::<Vec<_>>();
        let t = pick(&them);
        if t.len() < 20 {
            return;
        }
        let (mut best, mut best_lag) = (0.0, 0);
        for (lag, me) in me.iter().enumerate() {
            let c = pearson(&t, &pick(me));
            if c > best {
                (best, best_lag) = (c, lag);
            }
        }
        if best >= CORRELATED {
            self.lags.push(best_lag as i64);
            self.ratios.push(mean(&pick(&me[best_lag])) / mean(&t));
            self.correlated.insert(from.div_euclid(WINDOW_BLOCKS));
        } else {
            self.far_pending.push_back(from);
        }
    }

    /// An active window the room's lags did not explain, against the mic 310 ms to 2 s later.
    fn check_far(&mut self, from: i64) {
        let speaking: Vec<i64> = (from..from + WINDOW_BLOCKS).filter(|&i| self.at(THEM, i) >= THEM_LOUD).collect();
        if speaking.len() < 20 {
            return;
        }
        let t: Vec<f64> = speaking.iter().map(|&i| self.at(THEM, i)).collect();
        self.far_active += 1;
        let (mut best, mut best_lag, mut best_me) = (0.0, 0, Vec::new());
        for lag in MAX_LAG_BLOCKS + 1..=FAR_MAX_LAG_BLOCKS {
            let me: Vec<f64> = speaking.iter().map(|&i| self.at(ME, i + lag)).collect();
            let c = pearson(&t, &me);
            if c > best {
                (best, best_lag, best_me) = (c, lag, me);
            }
        }
        if best >= CORRELATED {
            let ratio = mean(&best_me) / mean(&t);
            self.far.push(Far { lag: best_lag, corr: best, ratio, window: from.div_euclid(WINDOW_BLOCKS) });
        }
    }

    /// The far windows at the tracks' offset, when there is one; worked out again only when a window has been added.
    fn steady_far(&mut self) -> &[Far] {
        let at = (self.far_active, self.far.len(), self.lags.len());
        if self.steady_at != Some(at) {
            self.steady_at = Some(at);
            self.steady = self.find_steady_far();
            let mut by_count = counts(self.steady.iter().map(|f| f.lag));
            by_count.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            self.offset = by_count.first().map_or(0, |(lag, _)| *lag);
        }
        &self.steady
    }

    fn find_steady_far(&self) -> Vec<Far> {
        let far_active = self.far_active as f64;
        if self.far_active < FAR_MIN_ACTIVE || (self.far.len() as f64) / far_active < MIN_RATE {
            return Vec::new();
        }
        let count = counts(self.far.iter().map(|f| f.lag));
        let n = |lag: i64| count.iter().find(|(k, _)| *k == lag).map_or(0, |(_, n)| *n);
        // the lag with most windows within a block of it
        let (mut mode, mut most) = (0, 0);
        for &(lag, here) in &count {
            let around = n(lag - 1) + here + n(lag + 1);
            if around > most {
                (most, mode) = (around, lag);
            }
        }
        let steady: Vec<Far> = self.far.iter().filter(|f| (f.lag - mode).abs() <= 1).copied().collect();
        let share = steady.len() as f64;
        if share / far_active < MIN_RATE || share / (self.far.len() as f64) < MIN_STEADY {
            return Vec::new();
        }
        if mean(&steady.iter().map(|f| f.corr).collect::<Vec<_>>()) < FAR_STRONG {
            return Vec::new();
        }
        // the room's own lags explain more of the meeting: no offset
        if self.lags.len() >= steady.len() {
            return Vec::new();
        }
        steady
    }

    /// The tracks' offset in blocks, the mic behind theirs; 0 when they are together.
    fn offset(&mut self) -> i64 {
        self.steady_far();
        self.offset
    }

    /// How far the mic track sits behind theirs, when it is past the room's own lags.
    pub fn offset_ms(&mut self) -> Option<Ms> {
        let offset = self.offset();
        (offset != 0).then_some(offset * BLOCK_MS)
    }

    /// Windows where both sides carried sound.
    pub fn active(&self) -> usize {
        self.active
    }

    /// Windows where the mic followed their track.
    pub fn windows(&self) -> usize {
        self.lags.len()
    }

    /// Echo has been heard in this meeting: a steady share of the active windows, at one lag.
    pub fn present(&mut self) -> bool {
        if self.offset() != 0 {
            return true;
        }
        let rate = self.lags.len() as f64 / self.active as f64;
        if self.active < MIN_ACTIVE || rate < MIN_RATE {
            return false;
        }
        if rate >= STRONG_RATE {
            return true;
        }
        let mut by_count = counts(self.lags.iter().copied());
        by_count.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let mode = by_count[0].0;
        let steady = self.lags.iter().filter(|l| (*l - mode).abs() <= 1).count();
        steady as f64 / self.lags.len() as f64 >= MIN_STEADY
    }

    /// The mic hears them: the audio shows it, or the lines last split did.
    pub fn leaks(&mut self) -> bool {
        self.copied || self.present()
    }

    /// Where to cut a line of the mic's, if the mic hears them (Loudpaper's own, not Yogurt's): where they begin after the
    /// person has talked alone for a while, or the other way around. Judged whole, a line that is half the person's own
    /// and half a copy of theirs went with the copy: on a real call the person's point was lost that way.
    pub fn cuts(&mut self, start_ms: Ms, end_ms: Ms) -> Vec<Ms> {
        if !self.leaks() {
            return Vec::new();
        }
        let offset = self.offset();
        let (from, to) = (start_ms.div_euclid(BLOCK_MS), end_ms.div_euclid(BLOCK_MS));
        // whether they are talking in each block of the line, as it reaches the mic
        let mut theirs = vec![false; (to - from).max(0) as usize];
        let mut last: Option<i64> = None;
        for i in from - PAUSE_BLOCKS..to + PAUSE_BLOCKS {
            if self.at(THEM, i - offset) < THEM_LOUD {
                continue;
            }
            let since = last.filter(|last| i - last <= PAUSE_BLOCKS).unwrap_or(i);
            for block in since..=i + TAIL_BLOCKS {
                if let Some(here) = usize::try_from(block - from).ok().and_then(|n| theirs.get_mut(n)) {
                    *here = true;
                }
            }
            last = Some(i);
        }
        let mut runs: Vec<(bool, usize)> = Vec::new();
        for talking in theirs {
            match runs.last_mut() {
                Some((same, blocks)) if *same == talking => *blocks += 1,
                _ => runs.push((talking, 1)),
            }
        }
        // a run too short to stand alone is part of the one before it
        let mut kept: Vec<(bool, usize)> = Vec::new();
        for (talking, blocks) in runs {
            let least = if talking { BOTH_BLOCKS } else { ALONE_BLOCKS };
            match kept.last_mut() {
                Some((same, sum)) if *same == talking || blocks < least => *sum += blocks,
                _ => kept.push((talking, blocks)),
            }
        }
        // and one too short at the start, of the one after
        if let [(talking, blocks), (_, next), ..] = &mut kept[..]
            && *blocks < if *talking { BOTH_BLOCKS } else { ALONE_BLOCKS }
        {
            *next += *blocks;
            kept.remove(0);
        }
        let mut at = from;
        let ends = kept.iter().map(|(_, blocks)| {
            at += *blocks as i64;
            at * BLOCK_MS
        });
        let mut cuts: Vec<Ms> = ends.collect();
        cuts.pop();
        cuts
    }

    /// The mic followed their track in the window holding this moment.
    pub fn correlated_at(&mut self, ms: Ms) -> bool {
        let offset = self.offset();
        let steady = self.steady_far();
        if !steady.is_empty() {
            // the mic at ms copies their window from the offset earlier
            let window = (ms - offset * BLOCK_MS).div_euclid(WINDOW_MS);
            return steady.iter().any(|f| f.window == window);
        }
        self.correlated.contains(&ms.div_euclid(WINDOW_MS))
    }

    /// The lags the room has shown (blocks), or the tracks' offset.
    fn known_lags(&mut self) -> Vec<i64> {
        let offset = self.offset();
        if offset != 0 {
            return vec![offset];
        }
        let total = self.lags.len() as f64;
        counts(self.lags.iter().copied())
            .into_iter()
            .filter(|(_, n)| *n as f64 / total >= KNOWN_LAG_SHARE)
            .map(|(lag, _)| lag)
            .collect()
    }

    /// The leak's usual level on the mic, as a share of their track's: the middle of the correlated windows.
    fn gain(&mut self) -> f64 {
        let steady = self.steady_far();
        let mut r: Vec<f64> =
            if steady.is_empty() { self.ratios.clone() } else { steady.iter().map(|f| f.ratio).collect() };
        r.sort_by(f64::total_cmp);
        r.get(r.len() / 2).copied().unwrap_or(0.0)
    }

    /// A transcript's lines split into those to show and the mic's copies of the other side, when echo has been heard
    /// or the words show it.
    pub fn split(&mut self, lines: &[Line]) -> (Vec<Line>, Vec<Line>) {
        let segs: Vec<(Track, Seg)> = lines
            .iter()
            .map(|l| (l.track, Seg { start_ms: l.start_ms as Ms, end_ms: l.end_ms as Ms, text: l.text.clone() }))
            .collect();
        let mut echoes = plain_copies(&segs);
        self.copied = !echoes.is_empty();
        if self.present() {
            let offset_ms = self.offset_ms();
            let detector = RefCell::new(self);
            let at = |ms: Ms| detector.borrow_mut().correlated_at(ms);
            let over = |a: Ms, b: Ms| detector.borrow_mut().over(a, b);
            let check = EchoCheck { echo: true, correlated_at: Some(&at), over: Some(&over), offset_ms };
            echoes.extend(echo_ids(&segs, &check));
        }
        let (mut kept, mut copies) = (Vec::new(), Vec::new());
        for (i, line) in lines.iter().enumerate() {
            if echoes.contains(&i) { copies.push(line.clone()) } else { kept.push(line.clone()) }
        }
        (kept, copies)
    }

    /// A mic line judged by its own audio: does the mic follow their track at the room's lag (correlated); is the mic,
    /// over the whole line, no louder than the leak usually is (loud); and is it so close a copy, at the leak's level,
    /// over enough of the line, that it sounds like nothing but their voice from the speakers (pure)? None before the
    /// room's lag is known, and for audio older than two hours that was never asked about.
    pub fn over(&mut self, start_ms: Ms, end_ms: Ms) -> Option<Moment> {
        let shift = self.offset();
        // a verdict given before the offset was known was judged at the wrong lag: asked again
        let key = (shift, start_ms, end_ms);
        if let Some(known) = self.verdicts.get(&key) {
            return Some(*known);
        }
        let lags_known = self.known_lags();
        if lags_known.is_empty() {
            return None;
        }
        // their audio that the mic's span copies: the offset earlier
        let a = start_ms.div_euclid(BLOCK_MS) - shift;
        let b = (end_ms + BLOCK_MS - 1).div_euclid(BLOCK_MS) - shift;
        if !self.in_ring(THEM, a) || !self.in_ring(ME, a + shift) {
            return None;
        }
        let speaking = (a..b).filter(|&i| self.at(THEM, i) >= THEM_LOUD).count();
        let verdict = if speaking < LINE_MIN_SPEAKING {
            Moment::default()
        } else {
            // the whole span, pauses included: the person's own words in the pauses pull the correlation down and the
            // level up, as they should
            let them: Vec<f64> = (a..b).map(|i| self.at(THEM, i)).collect();
            let mic = |lag: i64| (a..b).map(|i| self.at(ME, i + lag)).collect::<Vec<_>>();
            let (mut best, mut best_lag) = (0.0, lags_known[0]);
            let furthest = if shift != 0 { FAR_MAX_LAG_BLOCKS } else { MAX_LAG_BLOCKS };
            for &known in &lags_known {
                for lag in (known - LAG_SLACK).max(0)..=furthest.min(known + LAG_SLACK) {
                    let c = pearson(&them, &mic(lag));
                    if c > best {
                        (best, best_lag) = (c, lag);
                    }
                }
            }
            let ratio = mean(&mic(best_lag)) / mean(&them);
            let gain = self.gain();
            let cover = speaking as f64 / (b - a).max(1) as f64;
            Moment {
                correlated: best >= CORRELATED,
                loud: ratio <= LOUD_RATIO * gain,
                pure: best >= PURE_CORR && ratio <= PURE_RATIO * gain && cover >= PURE_COVER,
            }
        };
        self.verdicts.insert(key, verdict);
        Some(verdict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::echo::{EchoCheck, Seg, echo_ids};
    use std::cell::RefCell;

    const RATE: f64 = 16_000.0;

    /// The tests' random numbers, the same generator as Yogurt's, so two seeds are two talkers.
    struct Random(i32);
    impl Random {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
            f64::from(self.0) / f64::from(0x7fff_ffff)
        }
    }

    fn length(sec: f64) -> usize {
        (sec * RATE).round() as usize
    }

    /// Speech-like bursts: 300 ms on, 200 ms off, with a tone inside.
    fn bursts(sec: f64, amp: f64, seed: i32) -> Vec<f32> {
        let mut rnd = Random(seed);
        (0..length(sec))
            .map(|i| {
                let t = i as f64 / RATE;
                let on = if t % 0.5 < 0.3 { 1.0 } else { 0.02 };
                (amp * on * ((i as f64 / 7.0).sin() * 0.6 + (rnd.next() - 0.5) * 0.8)) as f32
            })
            .collect()
    }
    fn talk(sec: f64, seed: i32) -> Vec<f32> {
        bursts(sec, 0.3, seed)
    }
    fn quiet(sec: f64) -> Vec<f32> {
        vec![0.0; length(sec)]
    }
    /// The other side leaking into the mic: quieter, a little late.
    fn leak(them: &[f32], gain: f64, delay_ms: f64) -> Vec<f32> {
        let d = (delay_ms * 16.0).round() as usize;
        (0..them.len()).map(|i| if i >= d { (gain * f64::from(them[i - d])) as f32 } else { 0.0 }).collect()
    }
    fn feed(d: &mut EchoDetector, me: &[f32], them: &[f32]) {
        for i in (0..me.len().max(them.len())).step_by(1_600) {
            if i < them.len() {
                d.push(Track::Them, i as Ms / 16, &them[i..(i + 1_600).min(them.len())]);
            }
            if i < me.len() {
                d.push(Track::Me, i as Ms / 16, &me[i..(i + 1_600).min(me.len())]);
            }
        }
    }
    fn run(me: &[f32], them: &[f32]) -> EchoDetector {
        let mut d = EchoDetector::new();
        feed(&mut d, me, them);
        d
    }
    /// Speech-like bursts with random lengths and pauses.
    fn speech(sec: f64, seed: i32, amp: f64, floor: f64) -> Vec<f32> {
        let mut rnd = Random(seed);
        let mut out = vec![0.0f32; length(sec)];
        let mut i = 0;
        while i < out.len() {
            let on = ((0.08 + rnd.next() * 0.25) * RATE).round() as usize;
            let pause = if rnd.next() < 0.15 { 0.6 } else { 0.12 };
            let off = ((0.03 + rnd.next() * pause) * RATE).round() as usize;
            let a = amp * (0.3 + rnd.next());
            for k in 0..on {
                if i >= out.len() {
                    break;
                }
                out[i] = (a * (std::f64::consts::PI * k as f64 / on as f64).sin() * (rnd.next() - 0.5) * 2.0) as f32;
                i += 1;
            }
            for _ in 0..off {
                if i >= out.len() {
                    break;
                }
                out[i] = (floor * (rnd.next() - 0.5)) as f32;
                i += 1;
            }
        }
        out
    }
    fn voice(sec: f64, seed: i32, amp: f64) -> Vec<f32> {
        speech(sec, seed, amp, 0.001)
    }
    fn concat(parts: &[&[f32]]) -> Vec<f32> {
        parts.concat()
    }
    fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().enumerate().map(|(i, v)| v + b.get(i).copied().unwrap_or(0.0)).collect()
    }
    fn scaled(x: &[f32], by: f32) -> Vec<f32> {
        x.iter().map(|v| v * by).collect()
    }
    fn all_false() -> Moment {
        Moment::default()
    }
    fn all_true() -> Moment {
        Moment { correlated: true, loud: true, pure: true }
    }

    #[test]
    fn headphones_never_count_as_echo() {
        let them = talk(12.0, 1);
        assert!(!run(&quiet(12.0), &them).present());
        // the person talks at the same time, in their own rhythm
        let own: Vec<f32> = bursts(12.0, 0.3, 7)
            .iter()
            .enumerate()
            .map(|(i, v)| if (i as f64 / RATE) % 0.7 < 0.35 { *v } else { 0.01 * v })
            .collect();
        assert!(!run(&own, &them).present());
    }

    #[test]
    fn their_voice_from_the_speakers_lands_on_the_mic_quieter_and_late() {
        let them = talk(24.0, 1);
        let d = run(&leak(&them, 0.3, 60.0), &them);
        assert!(d.windows() >= 3);
        let mut d = d;
        assert!(d.present());
    }

    #[test]
    fn a_line_half_the_persons_own_and_half_a_copy_is_cut_between_them() {
        for seed in 1..=10 {
            // they talk for 30 s, the person for 3 s, then they for 4 s, then the person for 3 s
            let them = concat(&[&talk(30.0, seed), &quiet(3.0), &talk(4.0, seed + 50), &quiet(3.0)]);
            let own = concat(&[&quiet(30.0), &talk(3.0, seed + 90), &quiet(4.0), &talk(3.0, seed + 70)]);
            let mut d = run(&add(&leak(&them, 0.3, 60.0), &own), &them);
            let near = |cuts: Vec<Ms>, at: &[Ms]| {
                assert_eq!(cuts.len(), at.len(), "seed {seed}: {cuts:?}, not {at:?}");
                // they may begin or end a little quietly
                assert!(
                    cuts.iter().zip(at).all(|(cut, at)| (cut - at).abs() <= 1_000),
                    "seed {seed}: {cuts:?}, not {at:?}"
                );
            };
            near(d.cuts(30_500, 37_000), &[33_000]);
            near(d.cuts(34_000, 40_000), &[37_300]);
            near(d.cuts(30_500, 40_000), &[33_000, 37_300]);
            near(d.cuts(5_000, 12_000), &[]);
            near(d.cuts(31_000, 33_000), &[]);
            // with headphones the mic hears only the person: their lines stay whole
            assert_eq!(run(&own, &them).cuts(30_500, 40_000), [0; 0], "seed {seed}");
        }
    }

    #[test]
    fn two_people_talking_over_each_other_never_count_as_echo_nor_a_quiet_mic() {
        for me_amp in [0.2, 0.002] {
            let flagged = (1..=20)
                .filter(|seed| {
                    run(&voice(180.0, seed * 104_729 + 3, me_amp), &voice(180.0, seed * 7_919, 0.2)).present()
                })
                .count();
            assert_eq!(flagged, 0, "mic amp {me_amp}");
        }
    }

    #[test]
    fn a_real_leak_is_heard_within_a_minute_at_a_steady_lag() {
        let them = voice(60.0, 7_919, 0.2);
        let mut d = run(&leak(&them, 0.3, 60.0), &them);
        assert!(d.present());
        assert!(d.correlated_at(30_000));
    }

    #[test]
    fn a_leak_over_two_paths_is_still_echo() {
        let them = talk(30.0, 1);
        let half = length(15.0);
        let me = concat(&[&leak(&them[..half], 0.3, 60.0), &leak(&them[half..], 0.3, 140.0)]);
        assert!(run(&me, &them).present());
    }

    #[test]
    fn it_needs_ten_active_windows_before_it_turns_on() {
        let them = talk(24.0, 1);
        let mut d = run(&leak(&them, 0.3, 60.0), &them);
        assert!(d.active() >= 10);
        assert!(d.present());
        let short = talk(16.0, 1);
        let mut s = run(&leak(&short, 0.3, 60.0), &short);
        assert!(s.active() < 10);
        assert!(!s.present());
        // only the window holding the moment
        assert!(d.correlated_at(5_000));
        assert!(!d.correlated_at(60_000));
    }

    #[test]
    fn a_line_is_judged_by_its_own_audio() {
        let mut d = run(&quiet(10.0), &talk(10.0, 1));
        assert_eq!(d.over(2_000, 4_000), None, "nothing before the room has shown its lag");
        let them = talk(24.0, 1);
        let mut d = run(&leak(&them, 0.3, 60.0), &them);
        assert!(d.present());
        assert_eq!(d.over(10_000, 12_000), Some(all_true()));
    }

    #[test]
    fn the_persons_own_loud_line_over_a_faint_copy_on_their_track_is_not_like_the_leak() {
        let them = talk(24.0, 1);
        let own = bursts(6.0, 0.3, 7);
        let mut d = run(&concat(&[&leak(&them, 0.3, 60.0), &own]), &concat(&[&them, &scaled(&own, 0.2)]));
        let m = d.over(26_000, 29_000).unwrap();
        assert!(!m.loud);
        assert!(!m.pure);
    }

    #[test]
    fn a_short_faint_burst_is_still_judged_on_its_own_span() {
        let mut faint = quiet(6.0);
        for (i, v) in faint.iter_mut().enumerate().take(length(2.9)).skip(length(2.5)) {
            *v = (0.015 * ((i as f64 / 7.0).sin() * 0.6 + ((i * 7_919) % 1_000) as f64 / 1_000.0 - 0.4)) as f32;
        }
        let them = concat(&[&talk(24.0, 1), &faint]);
        let mut d = run(&leak(&them, 0.3, 60.0), &them);
        assert!(!d.correlated_at(26_700), "the window held too little for the detector");
        assert_eq!(d.over(26_450, 27_000), Some(all_true()));
    }

    #[test]
    fn a_span_where_they_hardly_speak_is_no_echo() {
        let them = talk(24.0, 1);
        let mut d = run(&concat(&[&leak(&them, 0.3, 60.0), &bursts(4.0, 0.3, 7)]), &concat(&[&them, &quiet(4.0)]));
        assert_eq!(d.over(25_000, 27_000), Some(all_false()));
    }

    #[test]
    fn it_remembers_two_hours_and_every_verdict() {
        let them = talk(200.0, 1);
        let mut d = run(&leak(&them, 0.3, 60.0), &them);
        assert_eq!(d.over(10_000, 12_000), Some(all_true()), "three minutes back");
        let late = 2 * 3_600_000 + 30_000;
        d.push(Track::Them, late, &quiet(1.0));
        d.push(Track::Me, late, &quiet(1.0));
        assert_eq!(d.over(10_000, 12_000), Some(all_true()), "asked before: remembered");
        assert_eq!(d.over(12_000, 14_000), None, "never asked, and gone");
    }

    #[test]
    fn the_persons_own_words_in_their_pauses_make_the_mic_loud() {
        let them = talk(24.0, 1);
        let mic: Vec<f32> = leak(&them, 0.3, 60.0)
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let t = (i as f64 / RATE) % 0.5;
                let own = if (0.36..0.48).contains(&t) {
                    0.4 * ((i as f64 / 11.0).sin() * 0.6 + (((i * 7_919) % 1_000) as f64 / 1_000.0 - 0.5) * 0.8)
                } else {
                    0.0
                };
                v + own as f32
            })
            .collect();
        let mut d = run(&mic, &them);
        assert!(d.present());
        assert!(!d.over(10_000, 12_000).unwrap().loud);
    }

    /// Is the person's line hidden by the rules, given their lines?
    fn hidden(them: &[f32], me: &[f32], a: Ms, b: Ms, own: &str, theirs: &[(&str, Ms, Ms)]) -> bool {
        let d = RefCell::new(EchoDetector::new());
        for i in (0..them.len()).step_by(1_600) {
            d.borrow_mut().push(Track::Them, i as Ms / 16, &them[i..(i + 1_600).min(them.len())]);
            d.borrow_mut().push(Track::Me, i as Ms / 16, &me[i..(i + 1_600).min(me.len())]);
        }
        let mut lines = vec![(Track::Me, Seg { start_ms: a, end_ms: b, text: own.into() })];
        lines.extend(
            theirs.iter().map(|(text, s, e)| (Track::Them, Seg { start_ms: *s, end_ms: *e, text: (*text).into() })),
        );
        let at = |ms: Ms| d.borrow_mut().correlated_at(ms);
        let over = |x: Ms, y: Ms| d.borrow_mut().over(x, y);
        let echo = d.borrow_mut().present();
        echo_ids(&lines, &EchoCheck { echo, correlated_at: Some(&at), over: Some(&over), offset_ms: None }).contains(&0)
    }
    fn placed(x: &[f32], start_sec: f64, total: f64) -> Vec<f32> {
        let mut out = quiet(total);
        let from = length(start_sec);
        let n = x.len().min(out.len() - from);
        out[from..from + n].copy_from_slice(&x[..n]);
        out
    }
    fn music(sec: f64, seed: i32) -> Vec<f32> {
        let mut rnd = Random(seed);
        (0..length(sec))
            .map(|i| {
                let t = i as f64 / RATE;
                let swell = 0.6 + 0.4 * (std::f64::consts::TAU * t).sin().abs();
                (0.15 * swell * ((std::f64::consts::TAU * 220.0 * t).sin() * 0.5 + (rnd.next() - 0.5))) as f32
            })
            .collect()
    }
    fn silence(sec: f64) -> Vec<f32> {
        (0..length(sec)).map(|i| (0.0005 * (((i * 7_919) % 1_000) as f64 / 1_000.0 - 0.5)) as f32).collect()
    }
    const WARM: f64 = 30.0;
    const LEAK: f64 = 0.3;
    const SEEDS: i32 = 5;
    const OWN: &str = "Let me check the budget numbers first";

    #[test]
    fn the_person_talking_over_them_quietly_is_kept() {
        for q in [0.25, 0.5, 1.0] {
            for s in 1..=SEEDS {
                let total = WARM + 6.0;
                let them = concat(&[&voice(WARM, s * 7_919, 0.2), &voice(6.0, s * 13 + 1, 0.2)]);
                let own = placed(&voice(3.0, s * 31 + 5, 0.2 * LEAK * q), WARM + 1.5, total);
                let theirs = [("we should look at the marketing plan before we decide", 30_000, 36_000)];
                let mic = add(&leak(&them, LEAK, 60.0), &own);
                assert!(!hidden(&them, &mic, 31_500, 34_500, OWN, &theirs), "own/leak {q} seed {s}");
            }
        }
    }

    #[test]
    fn going_on_talking_as_they_begin_is_kept_on_both_sides_of_the_cut() {
        for q in [0.25, 0.5, 1.0] {
            for s in 1..=SEEDS {
                // they talk for a while and stop; the person talks from 33 to 41 s, and they begin again at 37 s
                let total = WARM + 11.0;
                let them = concat(&[&voice(WARM, s * 7_919, 0.2), &silence(7.0), &voice(4.0, s * 104_729, 0.2)]);
                let own = placed(&voice(8.0, s * 31 + 5, 0.2 * LEAK * q), WARM + 3.0, total);
                let mic = add(&leak(&them, LEAK, 60.0), &own);
                let cuts = run(&mic, &them).cuts(33_000, 41_000);
                assert_eq!(cuts.len(), 1, "own/leak {q} seed {s}: {cuts:?}");
                let theirs = [("so the second thing is the charity page", 37_000, 41_000)];
                for (from, to, text) in [(33_000, cuts[0], OWN), (cuts[0], 41_000, "and then we send it to everyone")] {
                    assert!(!hidden(&them, &mic, from, to, text, &theirs), "own/leak {q} seed {s}: {from} to {to}");
                }
            }
        }
    }

    #[test]
    fn talking_quietly_over_music_is_kept() {
        for q in [0.25, 0.5, 1.0] {
            for s in 1..=SEEDS {
                let total = WARM + 10.0;
                let them = concat(&[&voice(WARM, s * 7_919, 0.2), &music(10.0, s)]);
                let own = placed(&voice(4.0, s * 31 + 5, 0.2 * LEAK * q), WARM + 3.0, total);
                let theirs = [("la la la the night is young", 30_000, 40_000)];
                let mic = add(&leak(&them, LEAK, 60.0), &own);
                assert!(!hidden(&them, &mic, 33_000, 37_000, OWN, &theirs), "own/leak {q} seed {s}");
            }
        }
    }

    #[test]
    fn a_loud_read_back_right_after_their_line_is_kept() {
        for early in [0.5, 1.0, 2.0] {
            for s in 1..=SEEDS {
                let total = WARM + 7.0;
                let them = concat(&[&voice(WARM, s * 7_919, 0.2), &voice(3.0, s * 13 + 1, 0.2), &silence(4.0)]);
                let own = placed(&voice(3.0, s * 31 + 5, 0.2 * LEAK * 4.0), WARM + 3.2, total);
                let mic = add(&leak(&them, LEAK, 60.0), &own);
                let theirs = [("can you send me the report by Friday", 30_000, 33_000)];
                let start = ((WARM + 3.2 - early) * 1_000.0) as Ms;
                let line = "Send you the report by Friday? Sure.";
                assert!(!hidden(&them, &mic, start, 36_200, line, &theirs), "{early} s early seed {s}");
            }
        }
    }

    /// Who talks when: turns of 3 to 12 s, plus random stretches where both talk; then each side's voice in its turns.
    fn scene(seed: i32, gain: f64, paths: &[f64], overlap: usize) -> (bool, bool) {
        const SEC: f64 = 120.0;
        let n = length(SEC);
        let mut rnd = Random(seed * 13 + 1);
        let (mut their_turns, mut my_turns) = (vec![0.0f32; n], vec![0.0f32; n]);
        let (mut i, mut theirs) = (0, true);
        while i < n {
            let len = ((3.0 + rnd.next() * 9.0) * RATE).round() as usize;
            for _ in 0..len.min(n - i) {
                if theirs {
                    their_turns[i] = 1.0
                } else {
                    my_turns[i] = 1.0
                }
                i += 1;
            }
            theirs = !theirs;
        }
        for _ in 0..overlap * 14 {
            let at = (rnd.next() * (SEC - 3.0) * RATE).floor() as usize;
            let len = ((0.5 + rnd.next() * 2.0) * RATE).round() as usize;
            for k in at..(at + len).min(n) {
                their_turns[k] = 1.0;
                my_turns[k] = 1.0;
            }
        }
        // Yogurt adds Math.random() hiss here; a seeded one keeps the test the same every run
        let mut hiss = Random(seed * 31 + 7);
        let mut apply = |s: Vec<f32>, m: &[f32]| -> Vec<f32> {
            s.iter().zip(m).map(|(v, m)| v * m + (0.002 * (hiss.next() - 0.5)) as f32).collect()
        };
        let their_voice = apply(speech(SEC, seed * 7_919, 0.2, 0.002), &their_turns);
        let mut mic = apply(speech(SEC, seed * 104_729 + 3, 0.2, 0.002), &my_turns);
        for &lag in paths {
            mic = add(&mic, &leak(&their_voice, gain, lag * 1_000.0));
        }
        let mut d = EchoDetector::new();
        let mut ever = false;
        for i in (0..n).step_by(1_600) {
            d.push(Track::Them, i as Ms / 16, &their_voice[i..(i + 1_600).min(n)]);
            d.push(Track::Me, i as Ms / 16, &mic[i..(i + 1_600).min(n)]);
            if i % 32_000 == 0 && d.present() {
                ever = true;
            }
        }
        (d.present(), ever)
    }

    #[test]
    fn people_taking_turns_with_headphones_never_count_as_echo() {
        for overlap in [1, 4] {
            for seed in 1..=6 {
                assert!(!scene(seed, 0.0, &[], overlap).1, "overlap {overlap} seed {seed}");
            }
        }
    }

    #[test]
    fn a_leak_at_minus_16_db_with_turns_is_heard_also_over_two_paths() {
        let heard: usize = (1..=6)
            .map(|seed| {
                usize::from(scene(seed, 0.15, &[0.04], 1).0) + usize::from(scene(seed, 0.1, &[0.02, 0.15], 1).0)
            })
            .sum();
        assert!(heard >= 9, "{heard} of 12");
    }

    const MEET: f64 = 90.0;

    #[test]
    fn an_echo_830_ms_behind_is_heard_at_that_lag_and_judged_there() {
        let them = voice(MEET, 7_919, 0.2);
        let mut d = run(&leak(&them, 0.3, 830.0), &them);
        assert!(d.present());
        let offset = d.offset_ms().unwrap();
        assert!((820..=840).contains(&offset), "{offset}");
        assert!(d.correlated_at(40_830));
        let m = d.over(40_830, 43_830).unwrap();
        assert!(m.correlated && m.loud);
    }

    #[test]
    fn the_sweep_hides_the_mic_copy_830_ms_later_and_keeps_the_persons_own_line() {
        let them = voice(MEET, 7_919, 0.2);
        let d = RefCell::new(run(&leak(&them, 0.3, 830.0), &them));
        let line = |track, text: &str, start_ms, end_ms| (track, Seg { start_ms, end_ms, text: text.into() });
        let lines = [
            line(Track::Them, "can you send me the report by friday please", 40_000, 40_900),
            line(Track::Me, "can you send me the report by friday please", 41_500, 42_300),
            line(Track::Me, "let me check the budget numbers first and get back", 60_000, 62_000),
        ];
        let at = |ms: Ms| d.borrow_mut().correlated_at(ms);
        let over = |x: Ms, y: Ms| d.borrow_mut().over(x, y);
        let echo = d.borrow_mut().present();
        let offset_ms = d.borrow_mut().offset_ms();
        let check = EchoCheck { echo, correlated_at: Some(&at), over: Some(&over), offset_ms };
        assert_eq!(echo_ids(&lines, &check), [1]);
    }

    #[test]
    fn a_transcript_loses_the_mics_copies_only_when_echo_was_heard() {
        let them = voice(MEET, 7_919, 0.2);
        let line = |track, text: &str, start_ms| Line {
            track,
            start_ms,
            end_ms: start_ms + 1_500,
            speaker: None,
            text: text.into(),
        };
        let lines = [
            line(Track::Them, "can you send me the report by friday please", 40_000),
            line(Track::Me, "can you send me the report by friday please", 40_100),
            line(Track::Me, "let me check the budget numbers first and get back", 60_000),
        ];
        let (kept, copies) = run(&leak(&them, 0.3, 60.0), &them).split(&lines);
        assert_eq!(kept, [lines[0].clone(), lines[2].clone()]);
        assert_eq!(copies, [lines[1].clone()]);
        let (kept, copies) = run(&quiet(MEET), &them).split(&lines);
        assert_eq!((kept.len(), copies.len()), (3, 0), "headphones: everything stays");
    }

    #[test]
    fn the_rooms_own_lags_still_work_with_no_track_offset() {
        for lag in [60.0, 90.0] {
            let them = voice(MEET, 7_919, 0.2);
            let mut d = run(&leak(&them, 0.3, lag), &them);
            assert!(d.present(), "{lag} ms");
            assert_eq!(d.offset_ms(), None, "{lag} ms");
            assert!(d.correlated_at(40_000), "{lag} ms");
        }
    }

    #[test]
    fn two_people_talking_over_each_other_never_give_an_offset() {
        for me_amp in [0.2, 0.002] {
            for seed in 1..=20 {
                let mut d = run(&voice(MEET, seed * 104_729 + 3, me_amp), &voice(MEET, seed * 7_919, 0.2));
                assert_eq!(d.offset_ms(), None, "amp {me_amp} seed {seed}");
                assert!(!d.present(), "amp {me_amp} seed {seed}");
            }
        }
    }

    #[test]
    fn their_track_carrying_the_persons_own_voice_late_is_not_the_mic_copying_them() {
        for seed in 1..=5 {
            let me = voice(MEET, seed * 104_729 + 3, 0.2);
            let them = add(&voice(MEET, seed * 7_919, 0.05), &leak(&me, 0.5, 600.0));
            assert_eq!(run(&me, &them).offset_ms(), None, "seed {seed}");
        }
    }

    #[test]
    fn a_chance_copy_now_and_then_at_random_lags_is_no_offset() {
        let them = voice(MEET, 7_919, 0.2);
        let mut me = voice(MEET, 104_729 + 3, 0.2);
        for k in 0..6 {
            let at = length(10.0 + k as f64 * 12.0);
            let lag = ((400.0 + k as f64 * 230.0) * 16.0).round() as usize;
            for i in at..(at + length(3.0)).min(me.len()) {
                me[i] += 0.3 * them[i - lag];
            }
        }
        assert_eq!(run(&me, &them).offset_ms(), None);
    }
}
