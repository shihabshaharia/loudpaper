// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-FileCopyrightText: 2026 Frigade
// SPDX-FileCopyrightText: 2026 Christopher Langton
// SPDX-License-Identifier: AGPL-3.0-only AND MIT

//! Who on a call is talking, from what the call app's window shows: the people's tiles, and the mark on the tile of
//! whoever talks. Every rule fails towards naming nobody, so a changed app means "Speaker 1", never a wrong name.

// Google Meet's and Slack's tiles are read as Hex reads them (src/meeting/speakers/{meet,slack}.rs). Copyright (c) 2026
// Christopher Langton, MIT (licenses/hex-MIT.txt). Which line gets which name follows Yogurt (app/src/main/callNames/
// attribute.ts and voices/assign.ts). Copyright (c) 2026 Frigade, MIT (licenses/yogurt-MIT.txt).

use crate::{
    Millis,
    echo::{shared_tokens, token_overlap},
    transcript::{Line, Track},
};
use std::collections::{HashMap, HashSet};

/// One element of a window, as Accessibility gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub classes: Vec<String>,
    pub id: Option<String>,
    /// Its title or description.
    pub label: Option<String>,
    /// What a piece of plain text says.
    pub text: Option<String>,
    pub children: Vec<Node>,
}

impl Node {
    fn has(&self, class: &str) -> bool {
        self.classes.iter().any(|own| own == class)
    }

    /// It and everything below it, in the page's order.
    fn all(&self) -> impl Iterator<Item = &Node> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let node = stack.pop()?;
            stack.extend(node.children.iter().rev());
            Some(node)
        })
    }

    /// The outermost elements below it that are a tile.
    fn tiles(&self, is_tile: fn(&Node) -> bool) -> Vec<&Node> {
        let (mut found, mut stack) = (Vec::new(), vec![self]);
        while let Some(node) = stack.pop() {
            if is_tile(node) {
                found.push(node);
            } else {
                stack.extend(node.children.iter().rev());
            }
        }
        found
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Meet,
    Slack,
}

/// What the call showed at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub at: Millis,
    /// Everyone else in the call that it showed.
    pub others: Vec<String>,
    /// The one other person marked as talking. Nobody when none is, or several, or someone it can't tell.
    pub talking: Option<String>,
    /// Your microphone is off in the call.
    pub muted: bool,
    /// The name on the only tile, when there's just one and it isn't plainly someone else's; empty for your own tile
    /// without one. You, alone there, unless someone else has that name later: Meet draws yours as it does theirs.
    pub lone: Option<String>,
}

/// Google Meet gives its elements no names, only classes its build makes up. Seen in Chrome on 16 December 2026.
mod meet {
    pub const TILE: &str = "dkjMxf";
    /// Your own tile in the corner.
    pub const OWN_TILE: &str = "Gt2yUd";
    /// On a tile and its parts: someone else's, or yours. Alone in a call, yours is drawn as someone else's.
    pub const REMOTE: &str = "iPFm3e";
    pub const LOCAL: &str = "eQJ1qd";
    pub const NAME: &str = "XEazBc";
    pub const TALKING: &str = "kssMZb";
    /// The mark Yogurt saw in October 2026, in case a build still uses it.
    pub const TALKING_BEFORE: &str = "v5h6Xc";
    /// The button while your microphone is off. In another language it isn't found, and you count as not muted.
    pub const MUTED: &str = "Turn on microphone";
}

mod slack {
    pub const TILE: &str = "p-huddle_peer_tile";
    pub const NAME: &str = "p-huddle_peer_tile__name_overlay";
    pub const TALKING: &str = "p-huddle_peer_tile__overlay--active_speaker";
    pub const OWN_ID: &str = "huddle-grid-gridcell-self_";
}

/// Reads one call's windows, keeping who it has seen.
pub struct CallReader {
    page: Page,
    /// Your own names: the Mac's, and what your own tile says.
    mine: Vec<String>,
    /// People plainly shown as someone else before.
    known: HashSet<String>,
}

enum Who {
    Me,
    Other(String),
    Unknown,
}

impl CallReader {
    pub fn new(page: Page, my_name: Option<String>) -> Self {
        Self { page, mine: my_name.as_deref().and_then(clean).into_iter().collect(), known: HashSet::new() }
    }

    /// What a window shows, or `None` when it has no call in it.
    pub fn read(&mut self, at: Millis, window: &Node) -> Option<Look> {
        let tiles = window.tiles(match self.page {
            Page::Meet => |node| node.has(meet::TILE) || node.has(meet::OWN_TILE),
            Page::Slack => |node| node.has(slack::TILE),
        });
        if tiles.is_empty() {
            return None;
        }
        let own_shown = self.page == Page::Meet && tiles.iter().any(|tile| is_own(tile));
        // Two or more other names: a call of three or more, where Meet may show your own tile among the rest without its
        // marks, or not at all (16:35, 21 December: 40 minutes of five people named nobody). As Yogurt reads Meet, a
        // tile holding one name is that person; yours is the one Meet writes "(You)" on, or under your names.
        let crowd = self.page == Page::Meet && {
            let names: HashSet<String> = tiles
                .iter()
                .filter(|tile| !is_own(tile) && !says_you(tile))
                .filter_map(|tile| named(tile, meet::NAME))
                .filter(|name| !self.mine.contains(name))
                .collect();
            names.len() >= 2
        };
        let (mut others, mut talking, mut unsure) = (Vec::new(), Vec::new(), false);
        let mut lone = None;
        let only = tiles.len() == 1;
        for tile in tiles {
            let (marks, who) = match self.page {
                Page::Meet => (&[meet::TALKING, meet::TALKING_BEFORE][..], self.in_meet(tile, own_shown, crowd)),
                // your own name on a tile that isn't marked as yours, as your screen when you share it: still you
                Page::Slack => (
                    &[slack::TALKING][..],
                    match in_slack(tile) {
                        Who::Other(name) if self.mine.contains(&name) => Who::Me,
                        who => who,
                    },
                ),
            };
            let marked = tile.all().any(|node| marks.iter().any(|mark| node.has(mark)));
            match who {
                Who::Me => lone = only.then(String::new),
                Who::Other(name) => {
                    if marked && !talking.contains(&name) {
                        talking.push(name.clone());
                    }
                    if !others.contains(&name) {
                        others.push(name);
                    }
                }
                Who::Unknown => {
                    lone = named(tile, meet::NAME).filter(|_| only && self.page == Page::Meet);
                    unsure |= marked;
                }
            }
        }
        let talking = if unsure || talking.len() > 1 { None } else { talking.pop() };
        let muted = self.page == Page::Meet
            && window.all().any(|node| node.label.as_deref().is_some_and(|label| label.starts_with(meet::MUTED)));
        Some(Look { at, others, talking, muted, lone })
    }

    fn in_meet(&mut self, tile: &Node, own_shown: bool, crowd: bool) -> Who {
        let name = named(tile, meet::NAME);
        if is_own(tile) || says_you(tile) {
            if let Some(name) = name.filter(|name| !self.mine.contains(name)) {
                self.mine.push(name);
            }
            return Who::Me;
        }
        let Some(name) = name else { return Who::Unknown };
        // with your own tile beside it, it's someone else even under your name: you, joined again from a phone. Without
        // it, it may be you, alone in the call
        if tile.has(meet::REMOTE) && own_shown {
            self.known.insert(name.clone());
            return Who::Other(name);
        }
        if crowd && !self.mine.contains(&name) {
            self.known.insert(name.clone());
            return Who::Other(name);
        }
        // the small window Meet shows over other apps marks nobody's tile as someone else's
        if self.known.contains(&name) && (own_shown || !self.mine.contains(&name)) {
            return Who::Other(name);
        }
        Who::Unknown
    }
}

/// How a window's tiles look to the rules, by counts alone, never a name: for the log, so a call that names nobody
/// says why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub tiles: usize,
    /// Your own tile, in the corner or among the rest.
    pub own: usize,
    /// Marked as someone else's, on the tile itself, and only on something inside it.
    pub remote: usize,
    pub remote_inside: usize,
    /// With a name in it.
    pub named: usize,
    /// Marked as talking.
    pub talking: usize,
    /// Named someone else.
    pub others: usize,
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self { tiles, own, remote, remote_inside, named, talking, others } = self;
        write!(
            f,
            "{tiles} tiles: {own} own, {remote} someone else's ({remote_inside} inside), {named} with a name, \
             {talking} talking; {others} named"
        )
    }
}

impl CallReader {
    /// What [`Self::read`] made of a window, counted. Changes nothing it has learned.
    pub fn counts(&self, window: &Node) -> Counts {
        let tiles = window.tiles(match self.page {
            Page::Meet => |node| node.has(meet::TILE) || node.has(meet::OWN_TILE),
            Page::Slack => |node| node.has(slack::TILE),
        });
        let (name, mark) = match self.page {
            Page::Meet => (meet::NAME, meet::TALKING),
            // the October mark too, below
            Page::Slack => (slack::NAME, slack::TALKING),
        };
        let own = |tile: &&&Node| match self.page {
            Page::Meet => is_own(tile),
            Page::Slack => tile.id.as_deref().is_some_and(|id| id.starts_with(slack::OWN_ID)),
        };
        // on the tile itself, as the rules look for it
        let remote = |tile: &&&Node| self.page == Page::Meet && tile.has(meet::REMOTE);
        let inside = |tile: &&&Node| {
            self.page == Page::Meet && !tile.has(meet::REMOTE) && tile.all().any(|n| n.has(meet::REMOTE))
        };
        Counts {
            tiles: tiles.len(),
            own: tiles.iter().filter(own).count(),
            remote: tiles.iter().filter(remote).count(),
            remote_inside: tiles.iter().filter(inside).count(),
            named: tiles.iter().filter(|tile| named(tile, name).is_some()).count(),
            talking: tiles
                .iter()
                .filter(|tile| {
                    tile.all().any(|node| node.has(mark) || (self.page == Page::Meet && node.has(meet::TALKING_BEFORE)))
                })
                .count(),
            others: 0,
        }
    }
}

fn is_own(tile: &Node) -> bool {
    tile.has(meet::OWN_TILE) || tile.has(meet::LOCAL)
}

/// Meet writes "(You)" after your own name.
fn says_you(tile: &Node) -> bool {
    tile.all()
        .filter(|node| node.has(meet::NAME))
        .flat_map(Node::all)
        .filter_map(|node| node.text.as_deref())
        .any(|text| text.trim_end().to_lowercase().ends_with("(you)"))
}

fn in_slack(tile: &Node) -> Who {
    if tile.id.as_deref().is_some_and(|id| id.starts_with(slack::OWN_ID)) {
        return Who::Me;
    }
    let profile = || {
        let label = tile.label.as_deref()?.trim().strip_prefix("View ")?;
        clean(label.strip_suffix("'s profile").or_else(|| label.strip_suffix("\u{2019}s profile"))?)
    };
    named(tile, slack::NAME).or_else(profile).map_or(Who::Unknown, Who::Other)
}

/// The first text in the part of a tile that holds the name.
fn named(tile: &Node, class: &str) -> Option<String> {
    tile.all().filter(|node| node.has(class)).flat_map(Node::all).find_map(|node| clean(node.text.as_deref()?))
}

/// The most characters a name may have.
const LONGEST_NAME: usize = 60;

/// A name as the notes can hold it, or `None`. People choose their own, and it goes into headings and prompts: one
/// line, no marks of formatting, and never one of the words the notes themselves use for who said something.
pub fn clean(name: &str) -> Option<String> {
    let plain: String = name
        .chars()
        .map(|c| if c.is_whitespace() || c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '*' | '`' | '#' | '<' | '>' | '[' | ']' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'))
        .collect();
    let mut name = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    // Meet's own words after a name: (You), (Presenting)
    if let Some((before, after)) = name.rsplit_once(" (")
        && ["you)", "presenting)", "presentation)", "host)"].contains(&after.to_lowercase().as_str())
    {
        name = before.to_string();
    }
    let lower = name.to_lowercase();
    let label = ["you", "them", "audio", "speaker"].contains(&lower.as_str())
        || lower.strip_prefix("speaker ").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
    (!label && name.chars().any(char::is_alphabetic) && name.chars().count() <= LONGEST_NAME).then_some(name)
}

/// The mark comes on about this long after someone starts talking, 0.75 s.
const LAG_MS: Millis = 750;
/// Seen alone in the call this many times in a row, about 3 s, is no slip of the page.
const SURELY_ALONE: usize = 6;
/// A look stands until the next, but no longer than 2 s: a window that stops answering names nobody.
const HOLD_MS: Millis = 2_000;
/// Everyone else seen this near a line, 3 min each way, counts towards how many there are.
const NEAR_MS: Millis = 3 * 60_000;
/// A window out of sight for this long, 30 s, still has the same one other person in it.
const UNSEEN_MS: Millis = 30_000;

/// What's heard in the room and its copy through the call start within this of each other, 1.5 s,
const ROOM_MS: Millis = 1_500;
/// and are the same when this many words,
const SAME_WORDS: usize = 3;
/// and this share of the shorter's, are in both.
const SAME_SHARE: f64 = 0.6;

/// A voice's other lines take a name once this many of its lines have it,
const MIN_NAMED: usize = 3;
/// and it's at least 60% of its named ones, with no other name at 20%: that may be two people taken for one.
const MOST_PERCENT: usize = 60;
const OTHER_PERCENT: usize = 20;

/// A line the other side said.
#[derive(Clone, Copy, Debug)]
pub struct Said {
    pub start_ms: Millis,
    pub end_ms: Millis,
    /// Which voice it sounded like, if they're told apart.
    pub voice: Option<usize>,
}

/// The call as it was seen, on the meeting's time.
#[derive(Debug, Default)]
pub struct Names {
    looks: Vec<Look>,
}

impl Names {
    pub fn add(&mut self, look: Look) {
        self.looks.push(look);
    }

    pub fn looks(&self) -> &[Look] {
        &self.looks
    }

    /// Whether you were plainly seen in the call, and only ever alone there.
    pub fn nobody_came(&self) -> bool {
        self.looks.len() >= SURELY_ALONE && self.looks.iter().all(|look| look.others.is_empty() && look.lone.is_some())
    }

    /// When the call with others in it began and ended, on the meeting's time; None for an end nothing plainly showed.
    /// Before it you were seen there alone. After it you were seen alone until the end, or the call's app had let go of
    /// the microphone (`let_go`, when it last had it) and nobody was seen again.
    pub fn with_others(&self, let_go: Option<Millis>) -> (Option<Millis>, Option<Millis>) {
        let there = |look: &Look| !look.others.is_empty();
        let (Some(first), Some(last)) = (self.looks.iter().position(there), self.looks.iter().rposition(there)) else {
            return (None, None);
        };
        let others: HashSet<&String> = self.looks.iter().flat_map(|look| &look.others).collect();
        let alone = |look: &Look| look.lone.as_ref().is_some_and(|name| !others.contains(name));
        let all_alone = |looks: &[Look]| looks.len() >= SURELY_ALONE && looks.iter().all(alone);
        let from = all_alone(&self.looks[..first]).then(|| self.looks[first].at);
        let left = all_alone(&self.looks[last + 1..]).then(|| self.looks[last + 1].at);
        // looks after it that show neither someone nor you alone say nothing for sure
        let gone = let_go.filter(|at| self.looks[last + 1..].iter().all(|look| alone(look) || look.at <= *at));
        let gone = gone.map(|at| at.max(self.looks[last].at));
        (from, left.into_iter().chain(gone).min())
    }

    /// The looks over a line, each with the part of the line it stands for. The line's moved by how late the mark is.
    fn over(&self, start_ms: Millis, end_ms: Millis) -> (Vec<(&Look, Millis)>, Millis) {
        let (start, end) = (start_ms + LAG_MS, end_ms.max(start_ms + 1) + LAG_MS);
        let first = self.looks.partition_point(|look| look.at + HOLD_MS <= start);
        let looks = self.looks.iter().enumerate().skip(first).take_while(|(_, look)| look.at < end);
        let part = |(i, look): (usize, _)| {
            let look: &Look = look;
            let until = self.looks.get(i + 1).map_or(Millis::MAX, |next| next.at).min(look.at + HOLD_MS).min(end);
            (look, until.saturating_sub(look.at.max(start)))
        };
        (looks.map(part).collect(), end - start)
    }

    /// Who said it, as the call showed it: the one marked as talking for more than half of it.
    pub fn of(&self, said: Said) -> Option<String> {
        let (looks, length) = self.over(said.start_ms, said.end_ms);
        let mut time: HashMap<&str, Millis> = HashMap::new();
        for (look, ms) in looks {
            if let Some(name) = &look.talking {
                *time.entry(name).or_default() += ms;
            }
        }
        let most = time.into_iter().max_by_key(|(_, ms)| *ms).filter(|(_, ms)| ms * 2 > length);
        most.map(|(name, _)| name.to_string())
    }

    /// Whether a line of the microphone's is really the other side, heard in the room: from the speakers, or from
    /// someone on the call sitting near. The call showed another person talking for most of it, they have a line then
    /// too, and either your microphone was off in the call or the words are the same.
    pub fn is_theirs(&self, mine: &Line, lines: &[Line]) -> bool {
        let (looks, length) = self.over(mine.start_ms, mine.end_ms);
        let sum = |which: fn(&Look) -> bool| looks.iter().filter(|(l, _)| which(l)).map(|(_, ms)| ms).sum::<Millis>();
        if sum(|look| look.talking.is_some()) * 2 <= length {
            return false;
        }
        let muted = looks.iter().all(|(look, _)| look.muted);
        lines
            .iter()
            .filter(|l| l.track == Track::Them)
            .filter(|l| l.start_ms <= mine.end_ms + ROOM_MS && l.end_ms + ROOM_MS >= mine.start_ms)
            .any(|l| {
                muted
                    || (shared_tokens(&mine.text, &l.text) >= SAME_WORDS
                        && token_overlap(&mine.text, &l.text) >= SAME_SHARE)
            })
    }

    fn only_other(&self, said: Said) -> Option<String> {
        let last = self.looks.last()?;
        let before = self.looks[0].at > said.end_ms + LAG_MS;
        if before || last.at + UNSEEN_MS < said.start_ms {
            return None;
        }
        let from = self.looks.partition_point(|l| l.at + NEAR_MS < said.start_ms);
        let near = self.looks[from..].iter().take_while(|l| l.at <= said.end_ms + NEAR_MS);
        let mut others = near.flat_map(|l| &l.others);
        let one = others.next()?;
        others.all(|other| other == one).then(|| one.clone())
    }

    /// What to call whoever said each line: a name from the call, else the name most of that voice's lines have, else
    /// "Speaker 1", "Speaker 2"… in the order they're numbered. `None` when there's only one voice and no name: there's
    /// no one to tell it from.
    pub fn speakers(&self, lines: &[Said]) -> Vec<Option<String>> {
        let mut names: Vec<Option<String>> = lines.iter().map(|said| self.of(*said)).collect();
        // the only other person there said the rest; but not when several voices were heard, as the call's window may
        // show only one of many people (pinned, or in the small window)
        let heard: HashSet<usize> = lines.iter().filter_map(|said| said.voice).collect();
        if heard.len() < 2 {
            for (said, name) in lines.iter().zip(&mut names).filter(|(_, name)| name.is_none()) {
                *name = self.only_other(*said);
            }
        }
        let mut voices: HashMap<usize, HashMap<String, usize>> = HashMap::new();
        for (said, name) in lines.iter().zip(&names) {
            if let Some(voice) = said.voice {
                let named = voices.entry(voice).or_default();
                if let Some(name) = name {
                    *named.entry(name.clone()).or_default() += 1;
                }
            }
        }
        let any = names.iter().any(Option::is_some);
        let carried: HashMap<usize, String> =
            voices.iter().filter_map(|(voice, named)| Some((*voice, carried(named)?))).collect();
        // the voices left without a name, numbered afresh when others have one
        let mut left: Vec<usize> = voices.keys().copied().filter(|voice| !carried.contains_key(voice)).collect();
        left.retain(|v| lines.iter().zip(&names).any(|(said, name)| said.voice == Some(*v) && name.is_none()));
        left.sort_unstable();
        if any || voices.len() >= 2 {
            for (said, name) in lines.iter().zip(&mut names).filter(|(_, name)| name.is_none()) {
                let Some(voice) = said.voice else { continue };
                let number = || if any { left.iter().position(|v| *v == voice).unwrap_or(voice) } else { voice };
                *name = Some(carried.get(&voice).cloned().unwrap_or_else(|| format!("Speaker {}", number() + 1)));
            }
        }
        names
    }
}

/// The name a voice's named lines give the rest of it, when they agree.
fn carried(named: &HashMap<String, usize>) -> Option<String> {
    let all: usize = named.values().sum();
    let (name, most) = named.iter().max_by_key(|(_, lines)| **lines)?;
    let second = named.iter().filter(|(other, _)| *other != name).map(|(_, lines)| *lines).max().unwrap_or(0);
    (*most >= MIN_NAMED && most * 100 >= all * MOST_PERCENT && second * 100 < all * OTHER_PERCENT).then(|| name.clone())
}

/// A window written down as text, for tests: `depth|classes|id|label|text` a line.
pub fn from_text(text: &str) -> Node {
    fn children(lines: &mut std::iter::Peekable<std::str::Lines>, depth: usize) -> Vec<Node> {
        let mut found = Vec::new();
        while let Some(line) = lines.peek() {
            let parts: Vec<&str> = line.splitn(5, '|').collect();
            let [at, classes, id, label, said] = parts[..] else { break };
            if at.parse() != Ok(depth) {
                break;
            }
            let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
            let classes = classes.split_whitespace().map(String::from).collect();
            let (id, label, text) = (some(id), some(label), some(said));
            lines.next();
            found.push(Node { classes, id, label, text, children: children(lines, depth + 1) });
        }
        found
    }
    Node { children: children(&mut text.lines().peekable(), 0), ..Node::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real call in Chrome, 16 December 2026, its two people renamed: `@ what` starts each moment.
    const MEET: &str = include_str!("../fixtures/meet.txt");

    fn moment(what: &str) -> Node {
        let part = MEET.split("@ ").find_map(|part| part.strip_prefix(what)?.strip_prefix('\n')).expect("a moment");
        from_text(part)
    }

    fn look(at: Millis, others: &[&str], talking: Option<&str>) -> Look {
        Look {
            at,
            others: others.iter().map(|s| s.to_string()).collect(),
            talking: talking.map(String::from),
            muted: false,
            lone: None,
        }
    }

    fn said(start_ms: Millis, end_ms: Millis, voice: usize) -> Said {
        Said { start_ms, end_ms, voice: Some(voice) }
    }

    #[test]
    fn a_meet_call_shows_who_is_there_and_who_talks() {
        let mut reader = CallReader::new(Page::Meet, Some("Sam at work".into()));
        assert_eq!(
            reader.read(0, &moment("alone")),
            Some(Look { lone: Some("Sam Lee".into()), ..look(0, &[], None) }),
            "your own tile, drawn like another's"
        );
        assert_eq!(reader.read(1, &moment("you talk")), Some(look(1, &["Riley Chen"], None)));
        assert_eq!(
            reader.read(2, &moment("they talk")),
            Some(Look { muted: true, ..look(2, &["Riley Chen"], Some("Riley Chen")) })
        );
        assert_eq!(
            reader.read(3, &moment("small window")),
            Some(Look { muted: true, ..look(3, &["Riley Chen"], None) })
        );
        assert_eq!(reader.read(4, &Node::default()), None);
    }

    #[test]
    fn you_from_a_phone_too_is_someone_else_beside_your_own_tile() {
        let mut reader = CallReader::new(Page::Meet, None);
        let both = from_text(&MEET.split("@ they talk\n").nth(1).unwrap().replace("Riley Chen", "Sam Lee"));
        assert_eq!(reader.read(0, &both).unwrap().talking.as_deref(), Some("Sam Lee"));
        // known from its own tile now, so alone it's not another person
        assert_eq!(reader.read(1, &moment("alone")).unwrap().others, [""; 0]);
    }

    #[test]
    fn meet_with_other_classes_names_nobody() {
        let mut reader = CallReader::new(Page::Meet, None);
        let gone = MEET.replace(meet::TALKING, "new").replace(meet::REMOTE, "newer");
        let window = from_text(gone.split("@ they talk\n").nth(1).unwrap());
        assert_eq!(reader.read(0, &window), Some(Look { muted: true, ..look(0, &[], None) }));
        assert_eq!(reader.read(0, &from_text(&gone.replace(meet::TILE, "x").replace(meet::OWN_TILE, "y"))), None);
    }

    /// Five people in a grid, none of it marked as someone else's and your own tile not apart: names them all the same.
    #[test]
    fn a_call_of_five_names_everyone_without_marks_of_whose_tile_it_is() {
        let mut text = String::from("0||||\n");
        for (n, name) in ["Sam Lee (You)", "Riley Chen", "Ana Ruiz", "Dev Patel", "Kim Park"].into_iter().enumerate() {
            let talking = if n == 2 { " v5h6Xc" } else { "" };
            text += &format!("1|{}{talking}|||\n2|{}|||\n3||||{name}\n", meet::TILE, meet::NAME);
        }
        let mut reader = CallReader::new(Page::Meet, Some("Sam at work".into()));
        let others = ["Riley Chen", "Ana Ruiz", "Dev Patel", "Kim Park"];
        assert_eq!(reader.read(0, &from_text(&text)), Some(look(0, &others, Some("Ana Ruiz"))));
        let counts = reader.counts(&from_text(&text));
        assert_eq!((counts.tiles, counts.own, counts.named, counts.talking), (5, 0, 5, 1));
        // the same names in the small window later, two of them left
        let later = text.replace("Dev Patel", "x").replace("Kim Park", "y");
        assert_eq!(reader.read(1, &from_text(&later)).unwrap().others[..2], others[..2]);
    }

    /// Made from Hex's account of Slack's huddle, not yet seen here.
    fn huddle(talking: &[&str]) -> Node {
        let mut text = String::from("0||||\n");
        for (id, name) in [("self_U1", "Sam"), ("ab12_U2", "Maya"), ("cd34_U3", "Omar")] {
            text += &format!("1|p-huddle_peer_tile|huddle-grid-gridcell-{id}|View {name}'s profile|\n");
            if talking.contains(&name) {
                text += "2|p-huddle_peer_tile__overlay p-huddle_peer_tile__overlay--active_speaker|||\n";
            }
            if name == "Maya" {
                text += "2|p-huddle_peer_tile__name_overlay|||\n3||||Maya K\n";
            }
        }
        from_text(&text)
    }

    #[test]
    fn a_slack_huddle_shows_who_is_there_and_who_talks() {
        let mut reader = CallReader::new(Page::Slack, None);
        let others = ["Maya K", "Omar"];
        assert_eq!(reader.read(0, &huddle(&["Omar", "Sam"])), Some(look(0, &others, Some("Omar"))));
        assert_eq!(reader.read(0, &huddle(&["Sam"])), Some(look(0, &others, None)));
        assert_eq!(reader.read(0, &huddle(&["Maya", "Omar"])), Some(look(0, &others, None)), "both at once");
        let mut mine = CallReader::new(Page::Slack, Some("Omar".into()));
        assert_eq!(mine.read(0, &huddle(&["Omar"])), Some(look(0, &["Maya K"], None)), "your name, not your tile");
    }

    #[test]
    fn names_fit_the_notes() {
        assert_eq!(clean("  Ana\n**Ruiz** (Presenting)"), Some("Ana Ruiz".into()));
        assert_eq!(clean("মনসুর আহমেদ"), Some("মনসুর আহমেদ".into()));
        for bad in ["You", "them", "Speaker 12", "Speaker", "  ", "12:30", &"a".repeat(61)] {
            assert_eq!(clean(bad), None, "{bad}");
        }
        assert_eq!(clean("Speaker Singh"), Some("Speaker Singh".into()));
    }

    /// Maya, then Omar, talk for 10 s each, seen twice a second and marked 0.75 s late.
    fn call() -> Names {
        let mut names = Names::default();
        for at in (0..21_000).step_by(500) {
            let who = if (750..10_750).contains(&at) { "Maya" } else { "Omar" };
            names.add(look(at, &["Maya", "Omar"], (at >= 750).then_some(who)));
        }
        names
    }

    #[test]
    fn a_line_is_whoever_was_marked_for_most_of_it() {
        let names = call();
        assert_eq!(names.of(said(500, 4_000, 0)).as_deref(), Some("Maya"));
        assert_eq!(names.of(said(10_200, 12_000, 0)).as_deref(), Some("Omar"));
        assert_eq!(names.of(said(8_250, 12_250, 0)), None, "half and half");
        assert_eq!(names.of(said(40_000, 42_000, 0)), None, "long after it was last seen");
    }

    #[test]
    fn the_call_is_from_when_someone_came_until_they_left() {
        let only = |name: &str, at| Look { lone: Some(name.into()), ..look(at, &[], None) };
        let alone = |at| only("Sam Lee", at);
        let with = |at| look(at, &["Maya"], None);
        let call = |looks: Vec<Look>| Names { looks };
        let before: Vec<Look> = (0..20).map(|n| alone(n * 500)).collect();
        let there: Vec<Look> = (20..40).map(|n| with(n * 500)).collect();
        let after: Vec<Look> = (40..60).map(|n| alone(n * 500)).collect();
        let all = call([before.clone(), there.clone(), after.clone()].concat());
        assert_eq!(all.with_others(None), (Some(10_000), Some(20_000)));
        assert_eq!(call(there.clone()).with_others(None), (None, None), "there from the first look, and to the last");
        assert_eq!(
            call(there.clone()).with_others(Some(25_000)),
            (None, Some(25_000)),
            "the app let the microphone go"
        );
        assert_eq!(call(there.clone()).with_others(Some(5_000)), (None, Some(19_500)), "seen there after that");
        assert_eq!(call(before.clone()).with_others(Some(9_000)), (None, None), "nobody came");
        assert_eq!(Names::default().with_others(Some(9_000)), (None, None));
        assert!(call(before.clone()).nobody_came());
        assert!(!all.nobody_came() && !Names::default().nobody_came());
        // tiles it couldn't tell: a call of five that names nobody at first, or a screen shown over everyone at the end
        let unsure: Vec<Look> = (0..20).map(|n| look(n * 500, &[], None)).collect();
        assert!(!call(unsure.clone()).nobody_came());
        assert_eq!(call([unsure.clone(), there.clone()].concat()).with_others(None), (None, None));
        let later: Vec<Look> = (40..60).map(|n| look(n * 500, &[], None)).collect();
        assert_eq!(call([there.clone(), later].concat()).with_others(Some(25_000)), (None, None));
        // the only tile was theirs
        let theirs: Vec<Look> = (0..20).map(|n| only("Maya", n * 500)).collect();
        assert_eq!(call([theirs, there.clone()].concat()).with_others(None), (None, None));
        // gone for a moment and back
        assert_eq!(call([there.clone(), after, vec![with(30_000)]].concat()).with_others(None), (None, None));
    }

    #[test]
    fn someone_on_the_call_in_the_same_room_isnt_you() {
        let line =
            |track, start_ms, end_ms, text: &str| Line { track, start_ms, end_ms, speaker: None, text: text.into() };
        let call = |muted| {
            let mut names = Names::default();
            (0..20_000).step_by(500).for_each(|at| {
                let talking = (5_000..15_000).contains(&at).then_some("Maya");
                names.add(Look { muted, ..look(at, &["Maya"], talking) });
            });
            names
        };
        let them = [line(Track::Them, 6_300, 9_000, "I know the multilingual thing will not work.")];
        // the same words, and what the microphone made of them
        let (same, garbled) = ("know the multilingual thing will not work", "are mt la bal note");
        let mine = |start_ms, text| line(Track::Me, start_ms, start_ms + 2_700, text);
        assert!(call(false).is_theirs(&mine(6_000, same), &them));
        assert!(!call(false).is_theirs(&mine(6_000, garbled), &them), "you, talking over them");
        assert!(call(true).is_theirs(&mine(6_000, garbled), &them), "you're muted");
        assert!(!call(true).is_theirs(&mine(16_000, same), &them), "nobody else is talking");
        assert!(!call(true).is_theirs(&mine(11_500, garbled), &them), "nothing of theirs was heard then");
        assert!(!Names::default().is_theirs(&mine(6_000, same), &them), "no call to see");
    }

    #[test]
    fn with_one_other_person_every_line_is_theirs() {
        let mut names = Names::default();
        for at in (10_000..20_000).step_by(500) {
            names.add(look(at, &["Maya"], None));
        }
        let both = |voice| names.speakers(&[said(12_000, 14_000, 0), said(30_000, 31_000, voice)]);
        assert_eq!(both(0), [Some("Maya".to_string()), Some("Maya".to_string())]);
        assert_eq!(both(1)[0].as_deref(), Some("Speaker 1"), "two voices: the window may show only one of them");
        assert_eq!(names.speakers(&[said(2_000, 4_000, 0)]), [None], "before the call was seen");
        names.add(look(20_000, &["Maya", "Omar"], None));
        assert_eq!(names.speakers(&[said(12_000, 14_000, 0)]), [None], "a third person: no telling which");
    }

    #[test]
    fn a_voice_takes_the_name_its_lines_have() {
        let names = call();
        let mut lines: Vec<Said> = (0..4).map(|n| said(1_000 + n * 2_000, 2_500 + n * 2_000, 5)).collect();
        // long after the window went: the same voice, and one never named
        lines.extend([said(90_000, 92_000, 5), said(93_000, 94_000, 7)]);
        let found = names.speakers(&lines);
        assert_eq!(found[4].as_deref(), Some("Maya"));
        assert_eq!(found[5].as_deref(), Some("Speaker 1"));
        // two people taken for one voice: it's neither's
        let mixed: Vec<Said> = [1_000, 3_000, 5_000, 12_000, 14_000, 90_000].map(|at| said(at, at + 1_500, 5)).into();
        assert_eq!(names.speakers(&mixed)[5].as_deref(), Some("Speaker 1"));
    }

    #[test]
    fn without_the_call_voices_are_numbered_as_before() {
        let names = Names::default();
        assert_eq!(names.speakers(&[said(0, 1, 0), said(2, 3, 0)]), [None, None], "one voice is just them");
        let two = names.speakers(&[said(0, 1, 0), said(2, 3, 2)]);
        assert_eq!(two, [Some("Speaker 1".to_string()), Some("Speaker 3".to_string())]);
    }
}
