// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Reading a dictation while it's still being said. Once enough has been said, what came before a quiet spot is cut off
//! and read; when the dictation ends only the last piece is left, so the wait no longer grows with its length.

use crate::{
    Language,
    common_words::zipf,
    session::{ReadError, SAMPLE_RATE, TakeId},
};

/// A piece is at least this long, and cut at the first pause after it. Pieces of 4 to 7, 5 to 8 and 6 to 9 s did worse
/// on the speaker's own dictations than this with [`MOST`]: shorter ones have less to go by, and later cuts missed
/// where the language changed.
const LEAST: usize = SAMPLE_RATE * 4;
/// Nobody paused for this long: cut at the quietest spot...
const MOST: usize = SAMPLE_RATE * 9;
/// ...in this much before it.
const LATE: usize = SAMPLE_RATE * 3;
/// This much has been said after a cut before it's made, so the last piece is never just a word: too little to tell
/// its language from.
const AFTER: usize = SAMPLE_RATE * 3 / 2;
/// Quiet this long, 0.3 s, is a pause.
const PAUSE: usize = 15;
/// What's quiet: this share of how loud the piece is where it's loud.
const QUIET: f32 = 0.1;
const FRAME: usize = SAMPLE_RATE / 50;
/// How much more has to be said before looking for a cut again.
const LOOK_EVERY: usize = SAMPLE_RATE / 4;

/// Lengths to cut at, in samples. Only the replays that chose them use others than the default.
#[derive(Clone, Copy, Debug)]
pub struct Lengths {
    pub least: usize,
    pub most: usize,
}

impl Default for Lengths {
    fn default() -> Self {
        Self { least: LEAST, most: MOST }
    }
}

/// Where to cut what's been said since the last cut, if it's time to: how many samples go in the piece, and whether the
/// speaker paused there.
pub fn cut(said: &[f32], lengths: Lengths) -> Option<(usize, bool)> {
    let from = lengths.least / FRAME;
    let to = said.len().checked_sub(AFTER)?.min(lengths.most) / FRAME;
    if to <= from {
        return None;
    }
    let loud: Vec<f32> = said[..to * FRAME]
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|frame| (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt())
        .collect();
    let mut sorted = loud.clone();
    sorted.sort_by(f32::total_cmp);
    let quiet = sorted[sorted.len() * 9 / 10] * QUIET;
    // the first pause: the rest of the dictation may have none
    let mut run = 0;
    for (at, level) in loud.iter().enumerate().skip(from) {
        run = if *level <= quiet { run + 1 } else { 0 };
        if run == PAUSE {
            return Some(((at + 1 - PAUSE / 2) * FRAME, true));
        }
    }
    if said.len() < lengths.most + AFTER {
        return None;
    }
    // the quietest 0.2 s
    const SPOT: usize = 10;
    let from = from.max((lengths.most - LATE) / FRAME);
    let (at, _) = loud[from..]
        .windows(SPOT)
        .map(|spot| spot.iter().map(|l| l * l).sum::<f32>())
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some(((from + at + SPOT / 2) * FRAME, false))
}

/// The pieces' texts as one, each with whether the speaker paused after it. Each was read as if it were all there was,
/// so one cut mid-sentence got a full stop and the next a capital: those go.
pub fn join<'a>(pieces: impl IntoIterator<Item = (&'a str, bool)>) -> String {
    let mut whole = String::new();
    let mut paused = true;
    for (text, pause_after) in pieces {
        let text = text.trim();
        if text.is_empty() {
            paused |= pause_after;
            continue;
        }
        // the model knows it goes on
        paused &= !text.starts_with(|c: char| c.is_ascii_lowercase());
        if whole.is_empty() {
            whole.push_str(text);
        } else if paused {
            whole.push(' ');
            whole.push_str(text);
        } else {
            // the full stop the model put where it was cut, in Bangla and Hindi too
            if whole.ends_with(['.', ',', '।']) && !whole.ends_with("..") {
                whole.pop();
            }
            whole.push(' ');
            whole.push_str(&uncapitalized(text));
        }
        paused = pause_after;
    }
    whole
}

/// `text` without its first capital, if that's an everyday word and not "I".
fn uncapitalized(text: &str) -> String {
    let word = text.split(|c: char| !c.is_alphabetic() && c != '\'').next().unwrap_or_default();
    let mut letters = word.chars();
    let first = letters.next().filter(|c| c.is_ascii_uppercase());
    let everyday = word != "I"
        && !word.starts_with("I'")
        && letters.all(|c| !c.is_uppercase())
        && zipf(word, Language::English) >= 4.5;
    match first {
        Some(first) if everyday => format!("{}{}", first.to_ascii_lowercase(), &text[1..]),
        _ => text.to_string(),
    }
}

type Answer = Result<String, ReadError>;

/// A piece to read, and what to call it.
#[derive(Debug, PartialEq)]
pub struct Piece {
    pub take: TakeId,
    pub samples: Vec<f32>,
    /// It follows another piece.
    pub going_on: bool,
}

/// What to do once a dictation is over, or one of its pieces has been read.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// More pieces are still being read.
    Wait,
    /// All read: the dictation `take` is this.
    Done { take: TakeId, text: Answer, language: Language },
    /// A piece couldn't be read: read it whole.
    Whole { take: TakeId, samples: Vec<f32> },
}

#[derive(Debug, Default)]
struct Parts {
    /// The dictation's own id and the whole of it, once it's over.
    over: Option<(TakeId, Vec<f32>)>,
    pieces: Vec<Part>,
    /// How much of it the pieces cover.
    cut_to: usize,
}

#[derive(Debug)]
struct Part {
    take: TakeId,
    samples: usize,
    paused: bool,
    read: Option<(Answer, Language)>,
}

/// The dictations being read in pieces.
#[derive(Debug)]
pub struct Ahead {
    now: Parts,
    /// Over, with pieces still being read: the next dictation may have started.
    finishing: Vec<Parts>,
    next_take: TakeId,
    looked_at: usize,
}

/// Pieces' take ids, far from the dictations' and everything else's.
const FIRST_TAKE: TakeId = 1 << 52;

impl Default for Ahead {
    fn default() -> Self {
        Self { now: Parts::default(), finishing: Vec::new(), next_take: FIRST_TAKE, looked_at: 0 }
    }
}

impl Ahead {
    /// All of the dictation said so far: a piece of it to read now, if it's time.
    pub fn said(&mut self, samples: &[f32]) -> Option<Piece> {
        if samples.len() < self.looked_at + LOOK_EVERY {
            return None;
        }
        self.looked_at = samples.len();
        let rest = samples.get(self.now.cut_to..)?;
        let (len, paused) = cut(rest, Lengths::default())?;
        Some(self.piece(rest[..len].to_vec(), paused))
    }

    /// The dictation is over, all of it in `samples`: its last piece, or the whole if it was never cut.
    pub fn over(&mut self, take: TakeId, samples: Vec<f32>) -> Piece {
        self.looked_at = 0;
        if self.now.pieces.is_empty() {
            return Piece { take, samples, going_on: false };
        }
        let last = self.piece(samples[self.now.cut_to.min(samples.len())..].to_vec(), true);
        let mut parts = std::mem::take(&mut self.now);
        parts.over = Some((take, samples));
        self.finishing.push(parts);
        last
    }

    /// The dictation was thrown away. If any of it was sent to be read, its first piece: it and any after needn't be.
    pub fn cancel(&mut self) -> Option<TakeId> {
        self.looked_at = 0;
        std::mem::take(&mut self.now).pieces.first().map(|part| part.take)
    }

    /// Whether `take` is a piece, of a dictation thrown away or not.
    pub fn owns(&self, take: TakeId) -> bool {
        take >= FIRST_TAKE
    }

    /// A piece has been read.
    pub fn read(&mut self, take: TakeId, text: Answer, language: Language) -> Next {
        let all = self.finishing.iter_mut().chain([&mut self.now]);
        let Some(part) = all.flat_map(|parts| &mut parts.pieces).find(|part| part.take == take) else {
            return Next::Wait; // thrown away
        };
        part.read = Some((text, language));
        let done = self.finishing.iter().position(|parts| parts.pieces.iter().all(|part| part.read.is_some()));
        let Some(parts) = done.map(|at| self.finishing.remove(at)) else { return Next::Wait };
        let Some((take, samples)) = parts.over else { return Next::Wait };
        let read: Option<Vec<(&str, bool)>> =
            parts.pieces.iter().map(|part| Some((part.read.as_ref()?.0.as_deref().ok()?, part.paused))).collect();
        let Some(read) = read else { return Next::Whole { take, samples } };
        let text = join(read);
        // the one most of it is in
        let said_in = |language: Language| -> usize {
            let in_it = |part: &&Part| {
                part.read
                    .as_ref()
                    .is_some_and(|(text, l)| *l == language && text.as_ref().is_ok_and(|t| !t.trim().is_empty()))
            };
            parts.pieces.iter().filter(in_it).map(|part| part.samples).sum()
        };
        let language = Language::ALL.into_iter().rev().max_by_key(|l| said_in(*l)).unwrap_or(Language::English);
        Next::Done { take, text: Ok(text), language }
    }

    fn piece(&mut self, samples: Vec<f32>, paused: bool) -> Piece {
        let take = self.next_take;
        self.next_take += 1;
        self.now.cut_to += samples.len();
        self.now.pieces.push(Part { take, samples: samples.len(), paused, read: None });
        Piece { take, samples, going_on: self.now.pieces.len() > 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bangla_full_stop_where_it_was_cut_goes() {
        assert_eq!(join([("আমি বাজারে যাচ্ছি।", false), ("আর দুধ আনব।", true)]), "আমি বাজারে যাচ্ছি আর দুধ আনব।");
        assert_eq!(join([("আমি যাচ্ছি।", true), ("কাল আসব।", true)]), "আমি যাচ্ছি। কাল আসব।", "paused: it stays");
    }

    /// Speech (a loud hum) with silence at the given times, in tenths of a second.
    fn sound(tenths: usize, quiet: &[(usize, usize)]) -> Vec<f32> {
        let tenth = SAMPLE_RATE / 10;
        (0..tenths * tenth)
            .map(|i| {
                if quiet.iter().any(|q| (q.0..q.1).contains(&(i / tenth))) { 0. } else { 0.2 * (i as f32 * 0.1).sin() }
            })
            .collect()
    }

    #[test]
    fn cuts_at_the_first_pause_once_enough_was_said() {
        let lengths = Lengths::default();
        assert_eq!(cut(&sound(54, &[]), lengths), None);
        // a pause at 2 s is too early, one at 5 s it is
        let said = sound(70, &[(20, 25), (50, 54)]);
        let (at, paused) = cut(&said, lengths).unwrap();
        assert!(paused && (50..54).contains(&(at * 10 / SAMPLE_RATE)), "{at}");
        // not yet: too little said after it
        assert_eq!(cut(&said[..SAMPLE_RATE * 6], lengths), None);
    }

    #[test]
    fn without_a_pause_cuts_at_the_quietest_spot() {
        let said = sound(106, &[(80, 82)]);
        let (at, paused) = cut(&said, Lengths::default()).unwrap();
        assert!(!paused && (79..83).contains(&(at * 10 / SAMPLE_RATE)), "{at}");
        assert_eq!(cut(&said[..SAMPLE_RATE * 10], Lengths::default()), None, "there may still be a pause");
    }

    #[test]
    fn a_cut_in_a_sentence_leaves_no_full_stop_or_capital() {
        assert_eq!(
            join([("It shows the error.", false), ("So instead of that", true)]),
            "It shows the error so instead of that"
        );
        assert_eq!(
            join([("It shows the error.", true), ("So instead of that", true)]),
            "It shows the error. So instead of that"
        );
        assert_eq!(
            join([("Long enough so.", true), ("the model gets it.", true)]),
            "Long enough so the model gets it."
        );
        assert_eq!(join([("And then.", false), ("I'm done.", true)]), "And then I'm done.");
        assert_eq!(join([("Ask.", false), ("Shihab about it.", true)]), "Ask Shihab about it.");
        assert_eq!(join([("", false), ("Hello.", false), (" ", true)]), "Hello.");
        assert_eq!(join([("এখন আমি", false), ("বাংলায় বলছি", true)]), "এখন আমি বাংলায় বলছি");
    }

    fn say(ahead: &mut Ahead, samples: &[f32]) -> Vec<Piece> {
        (1..=samples.len() / 1600).filter_map(|n| ahead.said(&samples[..n * 1600])).collect()
    }

    #[test]
    fn a_short_dictation_is_read_whole_under_its_own_id() {
        let mut ahead = Ahead::default();
        let said = sound(50, &[]);
        assert!(say(&mut ahead, &said).is_empty());
        assert_eq!(ahead.over(7, said.clone()), Piece { take: 7, samples: said, going_on: false });
    }

    #[test]
    fn a_long_one_is_read_in_pieces_that_cover_all_of_it() {
        let mut ahead = Ahead::default();
        let said = sound(130, &[(50, 55), (100, 105)]);
        let mut pieces = say(&mut ahead, &said);
        assert_eq!(pieces.len(), 2);
        assert_eq!(ahead.read(pieces[0].take, Ok("One.".into()), Language::Bangla), Next::Wait);
        pieces.push(ahead.over(3, said.clone()));
        assert_eq!(pieces.iter().flat_map(|p| p.samples.clone()).collect::<Vec<_>>(), said);
        assert_eq!(pieces.iter().map(|p| p.going_on).collect::<Vec<_>>(), [false, true, true]);
        // the next dictation may start, and be thrown away, meanwhile
        assert_eq!(ahead.cancel(), None);
        assert_eq!(ahead.read(pieces[2].take, Ok("Three.".into()), Language::English), Next::Wait);
        let done = ahead.read(pieces[1].take, Ok("Two.".into()), Language::English);
        assert_eq!(done, Next::Done { take: 3, text: Ok("One. Two. Three.".into()), language: Language::English });
    }

    #[test]
    fn thrown_away_its_pieces_are_nobodys() {
        let mut ahead = Ahead::default();
        let pieces = say(&mut ahead, &sound(100, &[(50, 55)]));
        assert_eq!(ahead.cancel(), Some(pieces[0].take));
        assert!(ahead.owns(pieces[0].take));
        assert_eq!(ahead.read(pieces[0].take, Ok("Gone.".into()), Language::English), Next::Wait);
        let said = sound(20, &[]);
        assert_eq!(ahead.over(9, said.clone()), Piece { take: 9, samples: said, going_on: false });
    }

    #[test]
    fn if_a_piece_fails_the_whole_is_read() {
        let mut ahead = Ahead::default();
        let said = sound(100, &[(50, 55)]);
        let first = say(&mut ahead, &said).remove(0);
        let last = ahead.over(4, said.clone());
        assert_eq!(ahead.read(first.take, Err(ReadError::Failed), Language::English), Next::Wait);
        let next = ahead.read(last.take, Ok("Fine.".into()), Language::English);
        assert_eq!(next, Next::Whole { take: 4, samples: said });
    }
}
