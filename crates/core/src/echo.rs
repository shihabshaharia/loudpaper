// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

// Ported from Yogurt, app/src/main/asr/echo.ts. Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).
// Its tests are ported from app/test/echo.test.ts.

//! Without headphones the microphone hears the other side's voice from the speakers, so the same words land on both
//! tracks. The Mac's own sound is clean, so the copy on the microphone's track is the one dropped.

use crate::{roman::romanize, transcript::Track};
use std::collections::HashMap;

/// Meeting time in milliseconds; signed, as their lines are moved by the tracks' offset.
pub type Ms = i64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub start_ms: Ms,
    pub end_ms: Ms,
    pub text: String,
}

const WINDOW_MS: Ms = 1_500;
/// A long line (8+ words) is an echo at this share of its words found in theirs; shorter lines need more.
const THRESHOLD: f64 = 0.6;
const LONG_TOKENS: usize = 8;
/// 6 or 7 words: a few shared words come easily ("Sounds good, I can send it" against "yes I can send it so you have it").
const MID_THRESHOLD: f64 = 0.8;
const MID_TOKENS: usize = 6;
/// Under 6 words: nearly whole, and only while the mic really echoed at that moment.
const SHORT_THRESHOLD: f64 = 0.95;
/// Against several of their lines at once, more of the words must be there: common words add up over a longer stretch.
const JOINED_THRESHOLD: f64 = 0.75;
/// A one or two word reply ("okay", "yes") is too short to compare by words.
const MIN_TOKENS: usize = 3;
/// The speakers' tail: a mic line that starts later than this after their line ended is the person's own (a read-back).
const TAIL_MS: Ms = 500;
/// A line the audio calls pure still needs this many of its words in their line at that moment.
const PURE_SHARED: usize = 3;
const VERBATIM_TOKENS: usize = 5;
const VERBATIM: f64 = 0.8;

/// What a mic line's own audio says ([`EchoDetector::over`](crate::echo_detect::EchoDetector::over)): the mic followed
/// their track over it (correlated); it was no louder than the leak usually is (loud: little on it beyond their voice);
/// it was nothing but their voice from the speakers (pure).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    pub correlated: bool,
    pub loud: bool,
    pub pure: bool,
}

/// Echo in this meeting: heard in the audio; whether the mic echoed in the 2 s window holding a moment; what a line's
/// own span says (None before the room's lag is known); and how far the mic track sits behind theirs.
#[derive(Clone, Copy, Default)]
pub struct EchoCheck<'a> {
    pub echo: bool,
    pub correlated_at: Option<&'a dyn Fn(Ms) -> bool>,
    pub over: Option<&'a dyn Fn(Ms, Ms) -> Option<Moment>>,
    pub offset_ms: Option<Ms>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confidence {
    High,
    /// A weak match by the words: worth showing as hidden, so it can be looked at.
    Uncertain,
}

/// Their lines on the mic's time: where their copy lands on it.
fn on_mic_time(them: &[Seg], o: &EchoCheck) -> Vec<Seg> {
    let shift = o.offset_ms.unwrap_or(0);
    them.iter().map(|s| Seg { start_ms: s.start_ms + shift, end_ms: s.end_ms + shift, text: s.text.clone() }).collect()
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F | 0x20000..=0x2A6DF)
}

/// Words, lowercased and without punctuation. Text without spaces (Japanese, Chinese) is compared by character. Unlike
/// Yogurt's, a Bangla vowel sign stays inside its word.
pub fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        if word.chars().any(is_cjk) {
            out.extend(word.chars().map(String::from));
        } else {
            out.push(word.to_string());
        }
    }
    out
}

/// How many of a's words b has too, each counted as often as it appears in both.
fn shared(a: &[String], b: &[String]) -> usize {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for w in b {
        *left.entry(w).or_default() += 1;
    }
    a.iter()
        .filter(|w| match left.get_mut(w.as_str()) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        })
        .count()
}

/// Share of the shorter text's words that the other has too.
pub fn token_overlap(a: &str, b: &str) -> f64 {
    let (ta, tb) = (tokens(a), tokens(b));
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    shared(&ta, &tb) as f64 / ta.len().min(tb.len()) as f64
}

pub fn shared_tokens(a: &str, b: &str) -> usize {
    shared(&tokens(a), &tokens(b))
}

/// Sounds that are not words: a mic line of only these says nothing worth keeping.
fn is_filler(w: &str) -> bool {
    let run = |first: char, rest: char| {
        let mut cs = w.chars();
        cs.next() == Some(first) && w.len() > 1 && cs.all(|c| c == rest)
    };
    run('u', 'm')
        || run('u', 'h')
        || run('h', 'm')
        || run('m', 'm')
        || ["mhm", "erm", "ah", "oh", "eh", "huh"].contains(&w)
}

/// The person's own short replies: never hidden, however their words fit in theirs.
const ACK: [&str; 38] = [
    "yeah",
    "yes",
    "yep",
    "yup",
    "no",
    "nope",
    "right",
    "okay",
    "ok",
    "sure",
    "exactly",
    "true",
    "agreed",
    "fine",
    "great",
    "good",
    "thanks",
    "thank",
    "you",
    "please",
    "sorry",
    "absolutely",
    "definitely",
    "indeed",
    "correct",
    "cool",
    "perfect",
    "hi",
    "hello",
    "bye",
    "alright",
    "well",
    "so",
    "and",
    "but",
    "i",
    "me",
    "too",
];

fn is_ack(w: &str) -> bool {
    ACK.contains(&w) || w == "also"
}

/// Is this mic line a copy of what they said around the same time? A long line (8+ words) at 60% of its words, a 6 or
/// 7 word line at 80%, a shorter one only nearly whole and only while the mic really echoed then (the person's own "I
/// can do that" shares words with theirs too easily). A long line is also judged against their lines together: the
/// two tracks are cut at different pauses, so the echo of one sentence can straddle two lines.
fn echo_match(
    m: &Seg,
    them: &[Seg],
    at: &dyn Fn(Ms) -> bool,
    over: Option<&dyn Fn(Ms, Ms) -> Option<Moment>>,
) -> Option<Confidence> {
    // an echo is their voice on the mic while the line was said: a copy said a second later (a read-back) is the
    // person's own. The line's own audio decides where it can, and never when the mic was far louder than the leak.
    let span = over.and_then(|over| over(m.start_ms, m.end_ms));
    let in_window = at(m.start_ms) || at((m.start_ms + m.end_ms) / 2) || at(m.end_ms);
    let not_here = match span {
        Some(span) => !(span.correlated || in_window) || !span.loud,
        None => !in_window,
    };
    if not_here {
        return None;
    }
    let mine = tokens(&m.text);
    let all_ack = mine.iter().all(|w| is_ack(w));
    // nothing on the mic but their voice, and their line at that moment has most of its words: an echo at a lower word
    // bar. Never on the audio alone: a person who speaks as quietly as the leak sounds much the same.
    if span.is_some_and(|span| span.pure)
        && mine.len() >= MIN_TOKENS
        && !all_ack
        && them.iter().any(|o| {
            o.start_ms < m.end_ms
                && o.end_ms > m.start_ms
                && shared_tokens(&m.text, &o.text) >= PURE_SHARED
                && token_overlap(&m.text, &o.text) >= THRESHOLD
        })
    {
        return Some(Confidence::High);
    }
    // their lines this one could be a copy of: overlapping in time, and begun before their line (and the tail) ended
    let near: Vec<&Seg> = them
        .iter()
        .filter(|o| {
            m.start_ms <= o.end_ms + WINDOW_MS && m.end_ms >= o.start_ms - WINDOW_MS && m.start_ms < o.end_ms + TAIL_MS
        })
        .collect();
    if mine.len() < MIN_TOKENS {
        // too short to compare by words: only filler, or a scrap of a line of theirs said at the same moment ("role is"
        // while they said "my role is to design"); a short reply of the person's own ("yeah", "right") stays
        if !mine.is_empty() && mine.iter().all(|w| is_filler(w)) {
            return (!near.is_empty()).then_some(Confidence::Uncertain);
        }
        if mine.is_empty() || all_ack {
            return None;
        }
        let scrap = them.iter().filter(|o| m.start_ms < o.end_ms + 300 && m.end_ms > o.start_ms - 300).any(|o| {
            let theirs = tokens(&o.text);
            mine.iter().all(|w| theirs.contains(w))
        });
        return scrap.then_some(Confidence::Uncertain);
    }
    let long_enough = |o: &&&Seg| tokens(&o.text).len() >= MIN_TOKENS;
    if mine.len() < MID_TOKENS {
        let whole = near.iter().filter(long_enough).any(|o| token_overlap(&m.text, &o.text) >= SHORT_THRESHOLD);
        return whole.then_some(Confidence::High);
    }
    let needed = if mine.len() < LONG_TOKENS { MID_THRESHOLD } else { THRESHOLD };
    let overlap = near.iter().filter(long_enough).map(|o| token_overlap(&m.text, &o.text)).fold(0.0, f64::max);
    if overlap >= needed {
        return Some(if overlap >= MID_THRESHOLD { Confidence::High } else { Confidence::Uncertain });
    }
    let joined = token_overlap(&m.text, &near.iter().map(|o| o.text.as_str()).collect::<Vec<_>>().join(" "));
    (mine.len() >= LONG_TOKENS && near.len() > 1 && joined >= JOINED_THRESHOLD)
        .then_some(if joined >= SHORT_THRESHOLD { Confidence::High } else { Confidence::Uncertain })
}

/// A long line of theirs on the mic almost word for word at the same moment (kept for the record; the audio decides
/// whether echo is present).
pub fn is_verbatim_copy(m: &Seg, them: &[Seg]) -> bool {
    tokens(&m.text).len() >= VERBATIM_TOKENS
        && them.iter().any(|o| {
            m.start_ms <= o.end_ms + WINDOW_MS
                && m.end_ms >= o.start_ms - WINDOW_MS
                && tokens(&o.text).len() >= VERBATIM_TOKENS
                && token_overlap(&m.text, &o.text) >= VERBATIM
        })
}

fn always(_: Ms) -> bool {
    true
}

/// How sure it is that a mic line is an echo, if it is one.
pub fn echo_confidence(m: &Seg, them: &[Seg], o: &EchoCheck) -> Option<Confidence> {
    if !o.echo {
        return None;
    }
    echo_match(m, &on_mic_time(them, o), o.correlated_at.unwrap_or(&always), o.over)
}

/// The mic lines that are not a copy of something they said within 1.5 s of it. Without echo heard in the meeting,
/// nothing is dropped: with headphones a short reply that repeats their words is the person's own.
pub fn drop_echo<'s>(me: &'s [Seg], them: &[Seg], o: &EchoCheck) -> Vec<&'s Seg> {
    if !o.echo {
        return me.iter().collect();
    }
    let theirs = on_mic_time(them, o);
    me.iter().filter(|m| echo_match(m, &theirs, o.correlated_at.unwrap_or(&always), o.over).is_none()).collect()
}

/// Over a whole transcript: which lines, by place, are mic lines that echo their lines. Only with echo heard in the
/// audio; the lines found are hidden, never deleted.
pub fn echo_ids(segs: &[(Track, Seg)], o: &EchoCheck) -> Vec<usize> {
    let them: Vec<Seg> = segs.iter().filter(|(track, _)| *track == Track::Them).map(|(_, s)| s.clone()).collect();
    if them.is_empty() || !o.echo {
        return Vec::new();
    }
    let them = on_mic_time(&them, o);
    let at = o.correlated_at.unwrap_or(&always);
    segs.iter()
        .enumerate()
        .filter(|(_, (track, s))| *track == Track::Me && echo_match(s, &them, at, o.over).is_some())
        .map(|(i, _)| i)
        .collect()
}

/// By the words alone, a mic line of this many letters is a copy with this share of them in what they said at that
/// moment, in runs of at least PLAIN_RUN. By letters, as the two are often spelled apart ("ye to deploment", "ye to
/// deploymat"). On a real 47-minute call this found 28 copies, and none with their lines moved by 1 to 20 minutes, over
/// 1,820 comparisons; whole words found 15.
const PLAIN_LETTERS: usize = 12;
const PLAIN_SHARE: f64 = 0.6;
const PLAIN_RUN: usize = 3;
/// A longer stretch than this with nothing of theirs in it is the person's own: the whole line stays.
const PLAIN_OWN: usize = 12;
/// This many such copies show the mic hears them, whatever the audio says: nobody says the same five words at the same
/// moment as someone else, time after time. In a 47-minute call on built-in speakers the mic followed their track in
/// only 73 of 413 windows, so the audio said no echo, and 50 of their 141 turns were written twice.
const PLAIN_LEAST: usize = 5;

/// Copies told by the words alone, for a meeting whose audio doesn't show echo (Loudpaper's own, not Yogurt's): which lines,
/// by place, are mic lines that say what they were saying at that moment. None without enough of them. Nor when the mic's
/// mostly began first: the copies are then on their track, as a phone in the same room on the call too sends them the
/// person's own voice. Compared in English letters, as a copy may have been read in another language than theirs.
pub fn plain_copies(segs: &[(Track, Seg)]) -> Vec<usize> {
    let letters = |s: &Seg| -> Vec<char> {
        romanize(&s.text, true, true).to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
    };
    let them: Vec<&Seg> = segs.iter().filter(|(track, _)| *track == Track::Them).map(|(_, s)| s).collect();
    let (mut copies, mut late) = (Vec::new(), Vec::new());
    for (i, (_, mine)) in segs.iter().enumerate().filter(|(_, (track, _))| *track == Track::Me) {
        let near: Vec<&&Seg> = them.iter().filter(|o| mine.start_ms < o.end_ms && mine.end_ms > o.start_ms).collect();
        let Some(after) = near.iter().map(|o| mine.start_ms - o.start_ms).min_by_key(|ms| ms.abs()) else { continue };
        let said = letters(mine);
        let theirs: Vec<char> = near.iter().flat_map(|o| letters(o)).collect();
        if said.len() < PLAIN_LETTERS || !is_plain_copy(&said, &theirs) {
            continue;
        }
        copies.push(i);
        late.push(after);
    }
    late.sort_unstable();
    let mostly_first = late.get(late.len() / 2).is_some_and(|ms| *ms < 0);
    if copies.len() < PLAIN_LEAST || mostly_first { Vec::new() } else { copies }
}

fn is_plain_copy(said: &[char], theirs: &[char]) -> bool {
    let mut runs = Vec::new();
    runs_in_both(said, theirs, 0, &mut runs);
    let found: usize = runs.iter().map(|(_, long)| long).sum();
    let (mut at, mut own) = (0, 0);
    for (start, long) in runs {
        own = own.max(start - at);
        at = start + long;
    }
    found as f64 >= PLAIN_SHARE * said.len() as f64 && own.max(said.len() - at) <= PLAIN_OWN
}

/// The runs of `a` that `b` has too, in the same order in both: the longest, then those on each side of it. Each by
/// where it starts in `a` (which starts `from` into the line) and how long it is.
fn runs_in_both(a: &[char], b: &[char], from: usize, runs: &mut Vec<(usize, usize)>) {
    let (mut long, mut a_end, mut b_end) = (0, 0, 0);
    // how long the run ending at each place of b is, for the letter of a before and this one
    let mut ending = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        for j in (0..b.len()).rev() {
            ending[j + 1] = if b[j] == *x { ending[j] + 1 } else { 0 };
            if ending[j + 1] > long {
                (long, a_end, b_end) = (ending[j + 1], i + 1, j + 1);
            }
        }
    }
    if long < PLAIN_RUN {
        return;
    }
    runs_in_both(&a[..a_end - long], &b[..b_end - long], from, runs);
    runs.push((from + a_end - long, long));
    runs_in_both(&a[a_end..], &b[b_end..], from + a_end, runs);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(text: &str, start_ms: Ms) -> Seg {
        span(text, start_ms, start_ms + 2_000)
    }
    fn span(text: &str, start_ms: Ms, end_ms: Ms) -> Seg {
        Seg { start_ms, end_ms, text: text.into() }
    }
    const ECHO: EchoCheck = EchoCheck { echo: true, correlated_at: None, over: None, offset_ms: None };
    fn never(_: Ms) -> bool {
        false
    }
    fn kept(me: Seg, them: &[Seg], o: &EchoCheck) -> bool {
        drop_echo(&[me], them, o).len() == 1
    }
    fn me(text: &str, start_ms: Ms, end_ms: Ms) -> (Track, Seg) {
        (Track::Me, span(text, start_ms, end_ms))
    }
    fn them(text: &str, start_ms: Ms, end_ms: Ms) -> (Track, Seg) {
        (Track::Them, span(text, start_ms, end_ms))
    }

    #[test]
    fn drops_the_same_words_on_the_mic_a_moment_later() {
        assert!(!kept(seg("we should move the launch", 10_200), &[seg("we should move the launch", 10_000)], &ECHO));
    }

    #[test]
    fn keeps_different_words_at_the_same_time() {
        assert!(kept(seg("I can send the notes tonight", 10_200), &[seg("we should move the launch", 10_000)], &ECHO));
    }

    #[test]
    fn keeps_the_same_words_said_far_away_in_time() {
        assert!(kept(seg("we should move the launch", 60_000), &[seg("we should move the launch", 10_000)], &ECHO));
    }

    #[test]
    fn ignores_case_punctuation_and_a_few_missing_words() {
        let theirs = [seg("Okay, we should move the launch to Friday.", 9_500)];
        assert!(!kept(seg("We should move... the launch!", 10_000), &theirs, &ECHO));
    }

    #[test]
    fn a_copy_must_begin_before_their_line_and_the_speakers_tail_end() {
        let theirs = [span("we should move the launch", 10_000, 12_000)];
        assert!(!kept(span("we should move the launch", 12_400, 14_000), &theirs, &ECHO));
        assert!(kept(span("we should move the launch", 12_600, 14_000), &theirs, &ECHO));
    }

    #[test]
    fn keeps_a_short_okay_they_also_said() {
        assert!(kept(seg("okay", 10_000), &[seg("okay", 10_000)], &ECHO));
    }

    #[test]
    fn works_for_japanese_which_has_no_spaces() {
        assert!(!kept(seg("明日の会議は十時からです", 5_000), &[seg("明日の会議は十時からです", 4_800)], &ECHO));
    }

    #[test]
    fn bangla_words_keep_their_vowel_signs() {
        assert_eq!(tokens("আমি কাল আসব।"), ["আমি", "কাল", "আসব"]);
    }

    #[test]
    fn overlap_is_the_share_of_the_shorter_text_found_in_the_other() {
        assert_eq!(token_overlap("a b c d", "a b c d e f"), 1.0);
        assert_eq!(token_overlap("a b c d", "a b x y"), 0.5);
        assert_eq!(token_overlap("", "a"), 0.0);
    }

    #[test]
    fn a_line_spread_over_two_of_theirs_is_an_echo() {
        let theirs = [
            span("okay so I think we will probably move the", 9_000, 11_000),
            span("launch to next friday if that works for everyone", 11_000, 13_500),
        ];
        assert!(!kept(span("I think we should move the launch to next friday", 10_100, 12_600), &theirs, &ECHO));
        assert!(kept(span("I think we should wait for more data first", 10_100, 12_600), &theirs, &ECHO));
    }

    #[test]
    fn the_sweep_finds_copies_whenever_their_line_arrived() {
        let lines = [
            them("we should move the launch to friday", 10_000, 12_000),
            me("we should move the launch to friday", 10_300, 12_300),
            me("fine by me, I will tell the team", 14_000, 16_000),
            me("okay", 16_000, 18_000),
            them("okay great", 16_100, 18_100),
        ];
        assert_eq!(echo_ids(&lines, &ECHO), [1]);
        assert!(echo_ids(&[me("hello there everyone", 0, 2_000)], &EchoCheck::default()).is_empty());
    }

    #[test]
    fn scraps_of_their_sentence_on_the_mic() {
        let theirs =
            [span("the main responsibility is user interface and my role is to design a remote", 28_000, 32_000)];
        assert!(!kept(span("role is", 29_000, 29_600), &theirs, &ECHO));
        assert!(!kept(span("design a", 30_400, 30_900), &theirs, &ECHO));
        // the person's own, at another moment or not in their line
        assert!(kept(span("role is", 40_000, 40_600), &theirs, &ECHO));
        assert!(kept(span("okay sure", 29_000, 29_600), &theirs, &ECHO));
        // filler while they talk is nothing; on its own it stays
        let brief = [span("so that is kind of our brief", 9_000, 12_000)];
        assert!(!kept(span("Um...", 10_000, 10_500), &brief, &ECHO));
        assert!(kept(span("Um...", 50_000, 50_500), &brief, &ECHO));
    }

    fn theirs_a() -> Vec<Seg> {
        vec![span("yeah I think we can ship it on Friday if design is right", 10_000, 16_000)]
    }
    fn theirs_b() -> Vec<Seg> {
        vec![
            span("so I think we should do that now", 9_000, 11_000),
            span("and yes I can send it so you have it", 11_200, 14_000),
        ]
    }

    #[test]
    fn nothing_is_dropped_without_echo_heard() {
        let none = EchoCheck::default();
        for m in ["Yeah.", "Right.", "Friday?", "Mm-hmm.", "Okay.", "Ship it."] {
            assert!(kept(span(m, 12_000, 12_500), &theirs_a(), &none), "{m}");
        }
        for m in ["Yes, I think so.", "I can do that.", "Sounds good, I can send it."] {
            assert!(kept(span(m, 11_000, 12_500), &theirs_b(), &none), "{m}");
        }
        assert!(kept(seg("we should move the launch", 10_200), &[seg("we should move the launch", 10_000)], &none));
        let copy = [
            them("we should move the launch to friday", 10_000, 12_000),
            me("we should move the launch to friday", 10_300, 12_300),
        ];
        assert!(echo_ids(&copy, &none).is_empty(), "not even a long line copied word for word");
    }

    #[test]
    fn with_echo_heard_copies_scraps_and_filler_go_and_replies_stay() {
        assert!(!kept(seg("we should move the launch", 10_200), &[seg("we should move the launch", 10_000)], &ECHO));
        assert!(!kept(span("Friday?", 12_000, 12_500), &theirs_a(), &ECHO));
        assert!(!kept(span("Mm-hmm.", 12_000, 12_500), &theirs_a(), &ECHO));
        assert!(kept(span("I can do that.", 11_000, 12_500), &theirs_b(), &ECHO));
        assert!(kept(span("Okay.", 12_000, 12_500), &theirs_a(), &ECHO));
    }

    #[test]
    fn a_long_verbatim_copy_is_told_apart_from_a_reply() {
        assert!(is_verbatim_copy(&span("yeah I think we can ship it on Friday", 10_100, 13_000), &theirs_a()));
        assert!(!is_verbatim_copy(&span("Yes, I think so.", 11_000, 12_500), &theirs_b()));
        assert!(!is_verbatim_copy(&span("Sounds good, I can send it.", 11_000, 12_500), &theirs_b()));
    }

    #[test]
    fn short_replies_survive_unless_nearly_whole_and_the_mic_echoed_then() {
        let both: Vec<Seg> = [theirs_a(), theirs_b()].concat();
        let o = EchoCheck { correlated_at: Some(&always), ..ECHO };
        for m in ["Yeah.", "Right.", "Okay."] {
            assert!(kept(span(m, 12_000, 12_500), &theirs_a(), &o), "{m}");
        }
        for m in ["Yes, I think so.", "I can do that.", "Sounds good, I can send it."] {
            assert!(kept(span(m, 11_000, 12_500), &theirs_b(), &o), "{m}");
        }
        for m in [
            "I think we can ship it on Friday",
            "ship it on Friday",
            "and yes I can send it so you have it",
            "we should do that now",
        ] {
            assert!(!kept(span(m, 11_000, 14_000), &both, &o), "{m}");
        }
        let quiet = EchoCheck { correlated_at: Some(&never), ..ECHO };
        for m in ["ship it on Friday", "we should do that now"] {
            assert!(kept(span(m, 11_000, 14_000), &both, &quiet), "{m}");
        }
    }

    #[test]
    fn a_read_back_is_never_hidden() {
        let lines = [
            them("Can you send me the report by Friday?", 10_000, 12_500),
            me("Send you the report by Friday? Sure.", 13_000, 15_000),
            me("Yeah.", 15_500, 16_000),
        ];
        assert!(echo_ids(&lines, &EchoCheck::default()).is_empty());
        let lines = [
            them("so the deadline is next Friday the 14th", 10_000, 12_500),
            them("can you make that work", 12_600, 13_500),
            me("The deadline is next Friday the 14th, okay.", 13_600, 15_500),
            me("I can make that work.", 15_600, 16_500),
        ];
        assert!(echo_ids(&lines, &EchoCheck::default()).is_empty());
        assert!(echo_ids(&lines, &EchoCheck { correlated_at: Some(&never), ..ECHO }).is_empty());
    }

    fn moment(correlated: bool, loud: bool, pure: bool) -> Moment {
        Moment { correlated, loud, pure }
    }

    #[test]
    fn a_line_of_nothing_but_their_voice_goes_at_a_lower_bar() {
        let pure = |_: Ms, _: Ms| Some(moment(true, true, true));
        let o = EchoCheck { correlated_at: Some(&never), over: Some(&pure), ..ECHO };
        assert!(!kept(span("My name is Eileen.", 40_940, 42_220), &[span("My name is Aileen.", 41_200, 41_900)], &o));
        let theirs = [span("so first of all just to kind of make sure that we all know", 20_400, 23_940)];
        assert!(!kept(span("that we all know each other.", 23_580, 24_920), &theirs, &o));
    }

    #[test]
    fn but_never_on_the_audio_alone() {
        let pure = |_: Ms, _: Ms| Some(moment(true, true, true));
        let o = EchoCheck { correlated_at: Some(&never), over: Some(&pure), ..ECHO };
        let remote = [span("so we are designing a new remote control and I have to", 41_300, 49_000)];
        assert!(kept(span("- I agree it, okay.", 41_400, 44_100), &remote, &o));
        assert!(kept(span("with the person.", 87_100, 87_600), &[span("Mm-hmm.", 87_100, 87_700)], &o));
        let song = [span("la la la the night is young", 8_000, 18_000)];
        assert!(kept(span("Let me check the budget numbers first", 10_000, 13_000), &song, &o));
        // the matching line must overlap the mic line in time, not merely be near it
        assert!(kept(span("My name is Eileen.", 40_940, 42_220), &[span("My name is Aileen.", 39_500, 40_900)], &o));
        assert_eq!(shared_tokens("My name is Eileen", "my name is Aileen and I work in marketing"), 3);
        for m in ["Okay.", "Yeah, right.", "Yes, thanks, great.", "with the"] {
            assert!(kept(span(m, 42_000, 42_600), &remote, &o), "{m}");
        }
    }

    #[test]
    fn the_persons_own_words_copied_onto_their_track_stay() {
        let line = "so why don't we look at the presentation";
        let own = |_: Ms, _: Ms| Some(moment(true, false, false));
        let o = EchoCheck { correlated_at: Some(&always), over: Some(&own), ..ECHO };
        assert!(kept(span(line, 65_200, 68_900), &[span(line, 65_300, 68_900)], &o));
    }

    #[test]
    fn talking_over_them_the_window_still_counts_with_the_level_check() {
        let theirs = [span("and I am a marketing person I want to figure out how to sell them", 35_400, 39_800)];
        let m = || span("I want to figure out how to sell them.", 37_460, 40_040);
        let loud = |_: Ms, _: Ms| Some(moment(false, true, false));
        let not_loud = |_: Ms, _: Ms| Some(moment(false, false, false));
        assert!(!kept(m(), &theirs, &EchoCheck { correlated_at: Some(&always), over: Some(&loud), ..ECHO }));
        assert!(kept(m(), &theirs, &EchoCheck { correlated_at: Some(&never), over: Some(&loud), ..ECHO }));
        assert!(kept(m(), &theirs, &EchoCheck { correlated_at: Some(&always), over: Some(&not_loud), ..ECHO }));
        let unknown = |_: Ms, _: Ms| None;
        let launch = [span("we should move the launch", 10_000, 12_000)];
        let copy = || span("we should move the launch", 10_200, 12_000);
        assert!(!kept(copy(), &launch, &EchoCheck { correlated_at: Some(&always), over: Some(&unknown), ..ECHO }));
        assert!(kept(copy(), &launch, &EchoCheck { correlated_at: Some(&never), over: Some(&unknown), ..ECHO }));
    }

    #[test]
    fn a_one_word_scrap_of_a_one_word_line_is_an_echo() {
        let o = EchoCheck { correlated_at: Some(&always), ..ECHO };
        assert!(!kept(span("minutes.", 18_540, 20_700), &[span("minutes.", 18_440, 18_760)], &o));
        assert!(!kept(span("Experts.", 37_900, 38_700), &[span("Experts.", 38_000, 38_700)], &o));
        assert!(kept(seg("okay", 10_000), &[seg("okay", 10_000)], &o));
    }

    #[test]
    fn a_read_back_a_moment_after_their_line_is_never_an_echo() {
        // the mic followed their track in the 2 s windows while they talked
        let at = |ms: Ms| [5, 6, 10, 11].contains(&(ms / 2_000));
        let o = EchoCheck { correlated_at: Some(&at), ..ECHO };
        let theirs = [
            span("Can you send me the report by Friday?", 10_000, 12_500),
            span("so the deadline is next Friday the 14th", 20_000, 22_500),
        ];
        for m in [
            span("Send you the report by Friday? Sure.", 13_000, 15_000),
            span("Send you the report by Friday? Sure.", 15_000, 17_000),
            span("The deadline is next Friday the 14th, okay.", 23_000, 25_000),
        ] {
            assert!(kept(m.clone(), &theirs, &o), "{m:?}");
        }
        assert!(!kept(span("can you send me the report by Friday", 10_100, 12_400), &theirs, &o));
        // just after their line ended, within half a second: still the speakers' tail
        assert!(!kept(span("send me the report by Friday", 12_800, 14_000), &theirs, &o));
    }

    #[test]
    fn confidence_silences_strong_copies_and_keeps_weak_ones_reviewable() {
        let theirs = [seg("we should move the launch to friday morning", 10_000)];
        let strong = seg("we should move the launch to friday morning", 10_100);
        let weak = seg("we should move the launch beyond monday evening", 10_100);
        assert_eq!(echo_confidence(&strong, &theirs, &ECHO), Some(Confidence::High));
        assert_eq!(echo_confidence(&weak, &theirs, &ECHO), Some(Confidence::Uncertain));
        let pure = |_: Ms, _: Ms| Some(moment(true, true, true));
        assert_eq!(echo_confidence(&weak, &theirs, &EchoCheck { over: Some(&pure), ..ECHO }), Some(Confidence::High));
        assert_eq!(echo_confidence(&seg("okay", 10_100), &theirs, &ECHO), None);
        assert_eq!(echo_confidence(&strong, &theirs, &EchoCheck::default()), None);
        let own = |_: Ms, _: Ms| Some(moment(true, false, true));
        assert_eq!(echo_confidence(&strong, &theirs, &EchoCheck { over: Some(&own), ..ECHO }), None);
    }

    /// Five things they said, 20 s apart, each on the mic too, `late` after it.
    fn said_twice(late: Ms) -> Vec<(Track, Seg)> {
        let lines = [
            "could you print the menu for lunch",
            "she will paint the door and you clean the windows",
            "the chairs and the tables have not arrived yet",
            "kal subah garden mein paani dena",
            "we should move the shelf to another room",
        ];
        (0..)
            .step_by(20_000)
            .zip(lines)
            .flat_map(|(at, l)| [them(l, at + 1_000, at + 4_000), me(l, at + 1_000 + late, at + 4_000 + late)])
            .collect()
    }

    #[test]
    fn repeating_their_words_back_once_theyve_stopped_is_the_persons_own() {
        // with headphones: they ask, then the person says it back, starting after they've finished
        let lines: Vec<(Track, Seg)> = (0..)
            .step_by(20_000)
            .take(6)
            .flat_map(|at| {
                [
                    them("can you send it by friday", at, at + 2_000),
                    me("send it by friday sure", at + 2_300, at + 4_000),
                ]
            })
            .collect();
        assert!(plain_copies(&lines).is_empty());
    }

    #[test]
    fn copies_time_after_time_are_echo_whatever_the_audio_says() {
        let mut lines = said_twice(120);
        assert_eq!(plain_copies(&lines), [1, 3, 5, 7, 9]);
        // their words with the person's own after them, a reply, and the same words at another time all stay
        lines.push(them("the kettle is not working today", 120_000, 123_000));
        lines.push(me(
            "the kettle is not working today okay wait I will check the kitchen and tell you",
            120_100,
            128_000,
        ));
        lines.push(me("yes it is", 124_000, 125_000));
        lines.push(me("could you print the menu for lunch", 140_000, 143_000));
        assert_eq!(plain_copies(&lines), [1, 3, 5, 7, 9]);
        // read in another language's letters, it's still the same words
        lines.push(them("kal subah garden mein paani dena", 160_000, 163_000));
        lines.push(me("कल सुबह garden में पानी देना", 160_100, 163_000));
        assert_eq!(plain_copies(&lines), [1, 3, 5, 7, 9, 15]);
    }

    #[test]
    fn a_few_alike_lines_are_not_echo_nor_is_the_persons_own_voice_on_their_track() {
        assert!(plain_copies(&said_twice(120)[..8]).is_empty(), "four could be chance");
        assert!(plain_copies(&said_twice(-100)).is_empty(), "theirs is the copy: a phone in the room is on the call");
    }

    #[test]
    fn a_mic_track_behind_theirs_is_judged_at_its_offset() {
        let line = "can you send me the report by friday please";
        let copy = [them(line, 10_000, 10_900), me(line, 11_500, 12_300)];
        assert!(echo_ids(&copy, &ECHO).is_empty());
        assert_eq!(echo_ids(&copy, &EchoCheck { offset_ms: Some(830), ..ECHO }), [1]);
        let read_back = [them(line, 10_000, 10_900), me(line, 12_600, 13_400)];
        assert!(echo_ids(&read_back, &EchoCheck { offset_ms: Some(830), ..ECHO }).is_empty());
    }
}
