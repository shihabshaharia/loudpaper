// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What's to do: what they kept of what came up in meetings, theirs and what they wait for from others, and what they add
//! themselves. Home shows the
//! first three, and [`super::action_items`] all of them. A meeting's are asked about at the top of its summary, and go on the list only then.
//! The list is a small text file beside the settings, only on this Mac, that a connected AI app can read and tick off
//! in ([`voice_notes::to_do`]).

use super::{
    MeetingsWindow, Page,
    notes::{Meeting, When},
    parts::{plain_button, quiet, still, tip},
    tick::{self, STAYS, struck, ticked},
};
use crate::{
    look::{CARD, CLAY, INK_BODY, INK_QUIET, Icon, LINE, Press, SOFTER, button, icon, rgb, rgba},
    motion, settings,
    sounds::{self, Sound},
};
use gpui::{AnyElement, Context, Div, Focusable, FontWeight, SharedString, Window, canvas, div, prelude::*, px};
use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};
use voice_core::Millis;
use voice_notes::{
    day::Day,
    to_do::{DAYS, FILE, List, State, Step, items},
    yours::{Kind, Origin, origin},
};

/// How many show on Home.
const SHOWN: usize = 3;
/// How often the file is looked at, for what an AI app ticked.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// A ticked one stays for a moment, [`STAYS`], then folds away in this many milliseconds.
const FOLDS: u64 = 320;
/// How long it can be put back.
const UNDO_FOR: Duration = Duration::from_secs(6);
/// About how high a line is, of one row of text and of two, and how many letters go in one.
const LINE_HIGH: [f32; 2] = [35., 56.];
const ONE_ROW: usize = 62;
pub(super) const LONGEST: usize = 200;

#[derive(Clone, Debug)]
pub(super) struct Item {
    pub text: String,
    /// The meeting it's from: its file's name, which stays when it's renamed or moved. None for their own.
    pub meeting: Option<String>,
    /// When in the meeting they said it, and how. Not known of those from before 30 December 2026.
    pub said: Option<(Millis, String)>,
    /// Who it's for, asked for it, or is to do it, if that's known.
    pub to: Option<String>,
    /// How it came up in the meeting. None for their own, and for those the summary has no words of.
    pub kind: Option<Kind>,
    /// Ticked a moment ago.
    pub done: Option<Instant>,
    /// How high its line was drawn, for it to fold from there.
    pub high: Rc<Cell<f32>>,
}

impl Item {
    fn new(text: String, meeting: Option<String>) -> Self {
        Self { text, meeting, said: None, to: None, kind: None, done: None, high: Rc::default() }
    }

    fn is(&self, other: &Item) -> bool {
        self.text == other.text && self.meeting == other.meeting
    }

    /// Somebody else is to do it.
    pub fn waits(&self) -> bool {
        self.kind == Some(Kind::Waiting)
    }

    /// 1 while it's there, down to 0 as it folds away.
    pub fn there(&self) -> f32 {
        1. - self.done.map_or(0., |at| motion::fold(at, STAYS.as_millis() as u64, FOLDS))
    }

    /// Its line, folding with it: as high as it was, times how much is there.
    pub fn folds(&self, line: Div) -> Div {
        let there = self.there();
        if there < 1. {
            return line.h(px(self.high.get() * there)).overflow_hidden().opacity(there);
        }
        let high = self.high.clone();
        let look = canvas(move |bounds, _, _| high.set(bounds.size.height.into()), |_, _, _, _| {});
        line.relative().child(look.absolute().inset_0())
    }
}

/// Which of them the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Show {
    #[default]
    All,
    Yours,
    Waiting,
}

impl Show {
    pub fn has(self, item: &Item) -> bool {
        self == Self::All || (self == Self::Waiting) == item.waits()
    }
}

pub(super) struct ToDo {
    pub(super) show: Show,
    /// Since when what was said is being put on the list.
    pub(super) adding: Option<Instant>,
    /// Those put there a moment ago, to take back.
    pub(super) just_added: Vec<String>,
    /// What's in the box was said, and may be several things.
    pub(super) was_said: bool,
    file: Option<PathBuf>,
    /// What's in the file, as last read or changed.
    pub(super) list: List,
    changed: Option<SystemTime>,
    pub(super) looked: Instant,
    /// Those to do, and those just ticked.
    pub(super) items: Vec<Item>,
    /// The last one ticked, to put back.
    pub(super) undo: Option<(Item, usize, Instant)>,
    /// When the last of what was theirs to do was done.
    pub(super) cleared: Option<Instant>,
    /// Of what a meeting's notes ask about, those they don't want, by the meeting; of an answer's, those they changed.
    pub(super) off: Vec<Step>,
    /// How many of a meeting's were put on the list, a moment ago.
    added: Option<(String, usize, Instant)>,
}

pub(super) fn stem(meeting: &Meeting) -> String {
    meeting.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// What's on the list, with what was said in the last days' meetings.
fn on_the_list(list: &List, meetings: &[Meeting], now: i64) -> Vec<Item> {
    let recent = meetings.iter().filter(|meeting| now - meeting.at().minutes() <= DAYS * 24 * 60);
    let recent: Vec<_> = recent.map(|meeting| (stem(meeting), meeting.summary_read())).collect();
    let open = list.open(recent.iter().map(|(meeting, summary)| (&**meeting, *summary)));
    open.into_iter()
        .map(|(of, text)| {
            let mut item = Item::new(text, of);
            if let Some(meeting) = item.meeting.as_ref().and_then(|of| meetings.iter().find(|m| stem(m) == *of)) {
                let origin = origin(meeting.summary_read(), &item.text);
                item.to = whose(meeting, &item.text, origin.as_ref());
                item.kind = origin.as_ref().map(|from| from.kind);
                item.said = origin.map(|from| (from.at_ms, from.said));
            } else if item.meeting.is_none() {
                item.to = named_in(&item.text, meetings);
            }
            // the summary may have been written again since, and the meeting deleted
            if item.meeting.as_ref().is_some_and(|of| list.is_waiting(of, &item.text)) {
                item.kind = Some(Kind::Waiting);
            }
            item
        })
        .collect()
}

/// Whether a speaker has a name, and not only a label.
fn is_named(who: &str) -> bool {
    who != "Them" && !who.strip_prefix("Speaker ").is_some_and(|n| n.parse::<u32>().is_ok())
}

/// Who one of a meeting's has to do with: who asked for it or is to do it, or who it's owed to.
pub(super) fn whose(meeting: &Meeting, what: &str, origin: Option<&Origin>) -> Option<String> {
    match origin {
        Some(from) if from.kind != Kind::Said => match is_named(&from.who) {
            true => Some(from.who.clone()),
            // the only other one there
            false => match (meeting.notes.others(), meeting.notes.invited.as_slice()) {
                ((named, 1), [one]) if named.is_empty() => Some(one.clone()),
                _ => None,
            },
        },
        _ => owed_to(meeting, what, origin.map(|from| from.at_ms)),
    }
}

/// Someone from their meetings whose name is in one of their own: "Book the room for Kim".
fn named_in(what: &str, meetings: &[Meeting]) -> Option<String> {
    // a name has a capital: "will" and "mark" are words too
    let words: Vec<&str> = what.split(|c: char| !c.is_alphanumeric()).skip(1).collect();
    let everyone = meetings.iter().flat_map(|meeting| {
        let (named, _) = meeting.notes.others();
        named.into_iter().chain(meeting.notes.invited.iter().map(String::as_str))
    });
    let mut found: Vec<&str> = everyone
        .filter(|name| {
            let first = name.split_whitespace().next().unwrap_or_default();
            first.chars().next().is_some_and(char::is_uppercase) && words.contains(&first)
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    // two people with one first name: it can't say which
    let firsts = |name: &str| name.split_whitespace().next().map(str::to_string);
    let longest = found.iter().copied().max_by_key(|name| name.len())?;
    let one = found.iter().all(|name| firsts(name) == firsts(longest) && (longest.starts_with(name)));
    one.then(|| longest.to_string())
}

/// Who something said at `at` in this meeting is owed to: whoever is named in it, or the one who spoke before it, or
/// the only one invited. None when that would be a guess.
pub(super) fn owed_to(meeting: &Meeting, what: &str, at: Option<Millis>) -> Option<String> {
    let notes = &meeting.notes;
    let (named, unnamed) = notes.others();
    let first = |name: &str| name.split_whitespace().next().unwrap_or(name).to_lowercase();
    let words: Vec<String> =
        what.split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 1).map(str::to_lowercase).collect();
    let mut everyone = named.iter().copied().chain(notes.invited.iter().map(String::as_str));
    if let Some(name) = everyone.find(|name| words.contains(&first(name))) {
        return Some(name.to_string());
    }
    match (named.as_slice(), unnamed, notes.invited.as_slice()) {
        ([one], 0, _) => return Some(one.to_string()),
        ([], 0 | 1, [one]) => return Some(one.clone()),
        _ => {}
    }
    let before = notes.turns.iter().take_while(|turn| at.is_some_and(|at| turn.at <= at));
    let before = before.filter(|turn| !turn.is_you()).last()?;
    named.contains(&before.speaker.as_str()).then(|| before.speaker.clone())
}

/// Asks about what's on the list if something said in the meeting in `file` sounds like having done it since: said by them,
/// or by others of what they wait for. By the words alone, on this Mac.
pub fn listen_for_done(file: &Path) {
    let (Some(at), Ok(meeting)) = (settings::beside(FILE), voice_notes::meeting::Meeting::read(file)) else { return };
    let Ok(list) = List::read(&at) else { return };
    let this = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let Some(root) = super::folder() else { return };
    // promised before this meeting; its name starts with the time it began
    let earlier: Vec<&Step> = list.kept.iter().filter(|(of, _)| *of < this).collect();
    if earlier.is_empty() {
        return;
    }
    let all = super::notes::list(&root);
    let open: Vec<(String, String)> = earlier
        .iter()
        .map(|(of, what)| {
            let from = all.iter().find(|meeting| stem(meeting) == *of);
            let said = from.and_then(|meeting| origin(meeting.summary_read(), what));
            (what.clone(), said.map(|from| from.said).unwrap_or_default())
        })
        .collect();
    let waits = |n: &usize| list.is_waiting(&earlier[*n].0, &earlier[*n].1);
    let mut found = voice_notes::yours::kept(&meeting, &open, false);
    found.retain(|(n, _)| !waits(n));
    found.extend(voice_notes::yours::kept(&meeting, &open, true).into_iter().filter(|(n, _)| waits(n)));
    if found.is_empty() {
        return;
    }
    let ask = |list: &mut List| {
        for (n, said) in &found {
            list.heard_done(&earlier[*n].0, &earlier[*n].1, said);
        }
    };
    if let Err(error) = List::change(&at, ask) {
        eprintln!("to do: {error}");
    }
}

/// What's in a meeting's summary to put on the list and not answered yet.
pub(super) fn asked(list: &List, meeting: &Meeting) -> Vec<String> {
    let of = stem(meeting);
    let mut asked: Vec<String> = Vec::new();
    for what in items(meeting.summary_read()) {
        if list.state(&of, &what) == State::Asked && !asked.contains(&what) {
            asked.push(what);
        }
    }
    asked
}

/// From the first time this runs on, a meeting's to-dos are asked about. Those of earlier ones stay on the list.
pub fn ask_about_to_dos() {
    let (Some(file), Some(now)) = (settings::beside(FILE), When::now()) else { return };
    if List::read(&file).is_ok_and(|list| list.asks_from.is_some()) {
        return;
    }
    let from = now.file_minute();
    if let Err(error) = List::change(&file, |list| list.asks_from.get_or_insert(from).len()) {
        eprintln!("to do: {error}");
    }
}

/// The title of the meeting in `file`, and how many to-dos its summary has to ask about, if any.
pub fn to_dos_in(file: &Path) -> Option<(String, usize)> {
    let list = List::read(&settings::beside(FILE)?).ok()?;
    let meeting = Meeting::read(file, None);
    let many = asked(&list, &meeting).len();
    (many > 0).then(|| (meeting.title(), many))
}

impl ToDo {
    pub fn new() -> Self {
        Self::of(settings::beside(FILE))
    }

    fn of(file: Option<PathBuf>) -> Self {
        Self {
            show: Show::default(),
            adding: None,
            just_added: Vec::new(),
            was_said: false,
            file,
            list: List::default(),
            changed: None,
            looked: Instant::now(),
            items: Vec::new(),
            undo: None,
            cleared: None,
            off: Vec::new(),
            added: None,
        }
    }

    fn changed_at(&self) -> Option<SystemTime> {
        self.file.as_ref().and_then(|file| fs::metadata(file).ok()?.modified().ok())
    }

    pub fn read(&mut self, meetings: &[Meeting]) {
        self.changed = self.changed_at();
        if let Some(file) = &self.file {
            self.list = List::read(file).unwrap_or_default();
        }
        self.fill(meetings);
    }

    pub fn fill(&mut self, meetings: &[Meeting]) {
        let now = When::now().map_or(i64::MAX, When::minutes);
        self.items = on_the_list(&self.list, meetings, now);
    }

    /// Called often: reads it again when an AI app has changed it. Whether it did.
    pub fn look(&mut self, meetings: &[Meeting]) -> bool {
        // one folding away finishes first
        if self.looked.elapsed() < LOOK_EVERY || self.items.iter().any(|item| item.done.is_some()) {
            return false;
        }
        self.looked = Instant::now();
        let changed = self.changed_at() != self.changed;
        if changed {
            self.read(meetings);
        }
        changed
    }

    pub fn change(&mut self, change: impl FnOnce(&mut List)) -> io::Result<()> {
        let file = self.file.as_ref().ok_or_else(|| io::Error::other("no folder for it"))?;
        self.list = List::change(file, change)?.0;
        self.changed = self.changed_at();
        Ok(())
    }

    /// Puts these on their own list, the first of them first. Which are new.
    pub fn add_all(&mut self, all: &[String], meetings: &[Meeting]) -> io::Result<Vec<String>> {
        let mut new: Vec<String> = Vec::new();
        for text in all.iter().rev() {
            if self.add(text)? {
                new.insert(0, self.list.own[0].clone());
            }
        }
        self.fill(meetings);
        Ok(new)
    }

    /// Takes back what was only just added.
    pub fn take_back(&mut self, added: &[String], meetings: &[Meeting]) -> io::Result<()> {
        self.change(|list| list.own.retain(|own| !added.contains(own)))?;
        self.fill(meetings);
        Ok(())
    }

    fn add(&mut self, text: &str) -> io::Result<bool> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || self.list.own.contains(&text) {
            return Ok(false);
        }
        self.change(|list| list.own.insert(0, text.clone()))?;
        self.items.insert(0, Item::new(text, None));
        self.undo = None;
        Ok(true)
    }

    pub fn tick(&mut self, n: usize) -> io::Result<()> {
        let Some(item) = self.items.get(n).filter(|item| item.done.is_none()).cloned() else { return Ok(()) };
        let place = match &item.meeting {
            Some(of) => self.list.kept.iter().position(|(meeting, what)| meeting == of && *what == item.text),
            None => self.list.own.iter().position(|what| *what == item.text),
        };
        self.change(|list| list.finish(item.meeting.as_deref(), &item.text, false))?;
        self.items[n].done = Some(Instant::now());
        self.undo = Some((item, place.unwrap_or_default(), Instant::now()));
        Ok(())
    }

    pub fn put_back(&mut self) -> io::Result<()> {
        let Some((item, place, _)) = self.undo.take() else { return Ok(()) };
        self.change(|list| list.put_back(item.meeting.as_deref(), &item.text, place))?;
        match self.items.iter_mut().find(|other| other.is(&item)) {
            Some(there) => there.done = None,
            None => self.items.insert(place.min(self.items.len()), item),
        }
        Ok(())
    }

    fn wants(&self, of: &str, what: &str) -> bool {
        !self.off.iter().any(|(meeting, off)| meeting == of && off == what)
    }

    /// Answers what a meeting's notes ask: those still ticked go on the list, or none of them.
    fn answer(&mut self, meeting: &Meeting, any: bool) -> io::Result<()> {
        let of = stem(meeting);
        let (wanted, unwanted): (Vec<_>, Vec<_>) =
            asked(&self.list, meeting).into_iter().partition(|what| any && self.wants(&of, what));
        let waits =
            |what: &&String| origin(meeting.summary_read(), what).is_some_and(|from| from.kind == Kind::Waiting);
        let waits: Vec<Step> = wanted.iter().filter(waits).map(|what| (of.clone(), what.clone())).collect();
        self.change(|list| {
            list.answer(&of, &wanted, &unwanted);
            list.waits.extend(waits);
        })?;
        self.off.retain(|(meeting, _)| *meeting != of);
        self.added = (!wanted.is_empty()).then(|| (of, wanted.len(), Instant::now()));
        Ok(())
    }

    /// Lets go of those that have folded away, and of what can't be put back any more. Whether anything did.
    pub fn sweep(&mut self) -> bool {
        let before = self.items.len();
        // the last of theirs doesn't fold away: the face takes its place
        let mut theirs = self.items.iter().filter(|item| !item.waits()).peekable();
        let last = theirs.peek().is_some() && theirs.all(|item| item.there() < 1.);
        self.items.retain(|item| if last && !item.waits() { false } else { item.there() > 0. });
        if last {
            self.cleared = Some(Instant::now());
        }
        let late = self.undo.take_if(|(_, _, at)| at.elapsed() >= UNDO_FOR).is_some();
        let said = self.added.take_if(|(_, _, at)| at.elapsed() >= UNDO_FOR).is_some();
        late || said || self.items.len() != before
    }

    pub fn moves(&self) -> bool {
        self.items.iter().any(|item| item.done.is_some()) || self.cleared.is_some_and(tick::cheers)
    }

    /// Nothing is theirs to do, or still being drawn as ticked.
    pub fn is_clear(&self) -> bool {
        self.items.iter().all(Item::waits)
    }

    /// How many were done on this day.
    pub fn done_on(&self, today: Day) -> usize {
        self.list.done.iter().filter(|step| self.list.done_on.get(*step) == Some(&today)).count()
    }
}

/// "Riley asked you", in a few words.
pub(super) fn came_up(kind: Option<Kind>, whom: Option<&str>) -> Option<String> {
    let first = whom.and_then(|name| name.split_whitespace().next());
    Some(match (kind?, first) {
        (Kind::Said, _) => "You said you’d do it".into(),
        (Kind::Asked, Some(who)) => format!("{who} asked you"),
        (Kind::Asked, None) => "You were asked".into(),
        (Kind::Waiting, Some(who)) => format!("{who} said they’d do it"),
        (Kind::Waiting, None) => "Someone else said they’d do it".into(),
    })
}

/// What a list on these pages is in.
pub(super) fn boxed() -> Div {
    div().flex().flex_col().p(px(5.)).bg(rgb(CARD)).border_1().border_color(rgba(LINE)).rounded(px(16.))
}

impl MeetingsWindow {
    /// Says so if the list couldn't be changed.
    pub(super) fn list_kept(&mut self, kept: io::Result<()>, cx: &mut Context<Self>) {
        self.problem = kept.err().map(|error| format!("Couldn’t save it: {error}"));
        cx.notify();
    }

    /// What's typed or said in the box, put on the list; the cursor stays for another. What was said may be several, which
    /// the model on this Mac tells apart.
    pub(super) fn add_to_do(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.new_to_do.read(cx).text().trim().to_string();
        if typed.is_empty() || self.to_do.adding.is_some() {
            return;
        }
        self.new_to_do.update(cx, |field, cx| field.clear(window, cx));
        if !std::mem::take(&mut self.to_do.was_said) {
            return self.put_on_the_list(&[typed], cx);
        }
        self.to_do.adding = Some(Instant::now());
        let telling = cx.background_executor().spawn(async move { crate::reply::things_to_do(&typed) });
        cx.spawn(async move |this, cx| {
            let all = telling.await;
            // the window may have closed meanwhile
            let _ = this.update(cx, |this, cx| {
                this.to_do.adding = None;
                this.put_on_the_list(&all, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn put_on_the_list(&mut self, all: &[String], cx: &mut Context<Self>) {
        let added = self.to_do.add_all(all, &self.meetings);
        let kept = added.map(|added| self.to_do.just_added = added);
        self.list_kept(kept, cx);
    }

    /// What was said for the box, after what's there; with `now`, put on the list.
    pub(super) fn said_to_do(&mut self, said: &str, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let there = self.new_to_do.read(cx).text().trim().to_string();
        let all = super::say::joined(&there, said);
        self.new_to_do.update(cx, |field, cx| field.put(&all, window, cx));
        self.to_do.was_said = true;
        match now {
            true => self.add_to_do(window, cx),
            false => window.focus(&self.new_to_do.read(cx).focus_handle(cx), cx),
        }
        cx.notify();
    }

    /// Ticks one off, or takes that back with a second click before it has folded away.
    pub(super) fn tick_off(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(item) = self.to_do.items.get(n) else { return };
        if item.done.is_some() {
            // only the last can be put back
            if self.to_do.undo.as_ref().is_some_and(|(last, ..)| last.is(item)) {
                let kept = self.to_do.put_back();
                self.list_kept(kept, cx);
            }
            return;
        }
        let theirs = !item.waits();
        let kept = self.to_do.tick(n);
        if kept.is_ok() {
            let last = theirs && self.to_dos_left() == 0;
            sounds::play(if last { Sound::AllDone } else { Sound::Done });
        }
        self.list_kept(kept, cx);
    }

    pub(super) fn done_today(&self) -> usize {
        self.today.map_or(0, |today| self.to_do.done_on(Day(today.minutes().div_euclid(24 * 60))))
    }

    /// "3 done today", with its dots.
    pub(super) fn tally(&self) -> Option<Div> {
        tick::tally(self.done_today(), self.to_do.undo.as_ref().map(|(.., at)| *at))
    }

    /// On Home, the face, once all that was theirs to do is done and some of it today.
    fn all_done(&self) -> Option<Div> {
        let many = self.done_today();
        (many > 0 && self.to_do.is_clear())
            .then(|| tick::all_done("All done", tick::finished(many, "today"), self.to_do.cleared, true, None))
    }

    /// How many are theirs to do, for the side.
    pub(super) fn to_dos_left(&self) -> usize {
        self.to_do.items.iter().filter(|item| item.done.is_none() && !item.waits()).count()
    }

    /// The first few, on Home, with the way to all of them.
    pub(super) fn to_dos(&self, cx: &mut Context<Self>) -> Div {
        let to_do = &self.to_do;
        let many = to_do.items.iter().filter(|item| !item.waits()).count();
        let undoes = to_do.undo.is_some();
        let says = match () {
            () if undoes => Some("Undo".to_string()),
            () if many > SHOWN => Some(format!("See all {many}")),
            () => (many > 0).then(|| "See all".to_string()),
        };
        let says = says.map(|says| {
            still(div().id("more-to-do"))
                .press()
                .text_color(rgb(INK_QUIET))
                .hover(|style| style.text_color(rgb(CLAY)))
                .child(says)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if undoes {
                        let kept = this.to_do.put_back();
                        return this.list_kept(kept, cx);
                    }
                    this.go(Page::ActionItems, window, cx);
                }))
        });
        let head = div()
            .flex()
            .justify_between()
            .px(px(10.))
            .pb(px(6.))
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(INK_BODY)).child("Action items"))
                    .children(self.tally()),
            )
            .children(says);
        // as one folds away, the next comes in under the others, into the room it leaves
        let mut room = SHOWN as f32;
        let mut lines: Vec<AnyElement> = Vec::new();
        for (n, item) in to_do.items.iter().enumerate().filter(|(_, item)| !item.waits()) {
            if room <= 0.01 {
                break;
            }
            lines.push(self.to_do_line(n, item, room.min(1.), cx));
            room -= item.there();
        }
        let listed =
            self.ticked_by_ai(cx).into_iter().map(IntoElement::into_any_element).chain(lines).collect::<Vec<_>>();
        let card = (!listed.is_empty()).then(|| boxed().mt(px(8.)).children(listed));
        let clear = self.all_done().map(|clear| div().mt(px(8.)).child(clear));
        div().flex().flex_col().child(head).child(self.add_box(cx)).children(card).children(clear)
    }

    /// A to-do's words, and the title and file of the meeting it's from.
    pub(super) fn to_do_at(&self, n: usize) -> Option<(String, Option<&Meeting>)> {
        let item = self.to_do.items.get(n)?;
        let from = item.meeting.as_ref().and_then(|of| self.meetings.iter().find(|meeting| stem(meeting) == *of));
        Some((item.text.clone(), from))
    }

    /// What an AI app ticked off, until they've seen it: each can be put back.
    pub(super) fn ticked_by_ai(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ticked = &self.to_do.list.ticked;
        if ticked.is_empty() {
            return None;
        }
        let seen =
            plain_button("ai-ticked-seen", Icon::Check, "OK").mr(px(-12.)).on_click(cx.listener(|this, _, _, cx| {
                let kept = this.to_do.change(List::seen);
                this.list_kept(kept, cx);
            }));
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(quiet("Ticked off by your AI app").text_size(px(13.)))
            .child(seen);
        let lines = ticked.iter().enumerate().map(|(n, (_, what))| {
            let back = still(quiet("Put back").id(("put-back", n)))
                .flex_none()
                .text_size(px(13.))
                .press()
                .hover(|style| style.text_color(rgb(CLAY)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some((of, what)) = this.to_do.list.ticked.get(n).cloned() else { return };
                    let kept = this.to_do.change(|list| list.put_back(of.as_deref(), &what, 0));
                    this.to_do.fill(&this.meetings);
                    this.list_kept(kept, cx);
                }));
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(icon(Icon::Check, 12., CLAY))
                .child(quiet(what.clone()).flex_1().min_w_0().truncate().line_through())
                .child(back)
        });
        let card = div().flex().flex_col().gap(px(6.)).px(px(12.)).py(px(8.)).mb(px(4.)).rounded(px(11.));
        Some(card.bg(rgba(SOFTER)).child(head).children(lines))
    }

    /// At the top of a summary: what they said they'd do in the meeting, to put on the list or not.
    pub(super) fn asked_to_do(&self, meeting: &Meeting, cx: &mut Context<Self>) -> Option<Div> {
        let of = stem(meeting);
        if let Some((_, many, _)) = self.to_do.added.as_ref().filter(|(added, ..)| *added == of) {
            let says = if *many == 1 { "It’s in Action items." } else { "They’re in Action items." };
            let see = still(div().id("see-to-dos"))
                .press()
                .text_color(rgb(INK_BODY))
                .hover(|style| style.text_color(rgb(CLAY)))
                .child("See")
                .on_click(cx.listener(|this, _, window, cx| this.go(Page::ActionItems, window, cx)));
            let row = div().flex().items_center().gap(px(8.)).child(icon(Icon::Check, 14., CLAY));
            return Some(row.child(quiet(says)).child(see));
        }
        let asked = asked(&self.to_do.list, meeting);
        if asked.is_empty() {
            return None;
        }
        let wanted = asked.iter().filter(|what| self.to_do.wants(&of, what)).count();
        let head = match asked.len() {
            1 => "One thing came up to do".to_string(),
            many => format!("{many} things came up to do"),
        };
        let lines: Vec<_> = asked
            .iter()
            .enumerate()
            .map(|(n, what)| {
                let on = self.to_do.wants(&of, what);
                let tick = div().flex().flex_none().items_center().justify_center().size(px(18.)).rounded(px(5.));
                let tick = match on {
                    true => tick.bg(rgb(CLAY)).child(icon(Icon::Check, 11., CARD)),
                    false => tick.border_1().border_color(rgb(INK_QUIET)),
                };
                let step: Step = (of.clone(), what.clone());
                let from = origin(meeting.summary_read(), what);
                let whom = whose(meeting, what, from.as_ref());
                let came = from.and_then(|from| came_up(Some(from.kind), whom.as_deref()));
                still(div().id(("asked", n)))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(10.))
                    .press()
                    .hover(|style| style.bg(rgba(SOFTER)))
                    .child(tick)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(!on, |d| d.text_color(rgb(INK_QUIET)))
                            .child(SharedString::from(what.clone()))
                            .children(came.map(|came| quiet(came).text_size(px(13.)))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let off = &mut this.to_do.off;
                        match off.iter().position(|other| *other == step) {
                            Some(at) => drop(off.remove(at)),
                            None => off.push(step.clone()),
                        }
                        cx.notify();
                    }))
            })
            .collect();
        let answer = |any: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                let Page::Meeting(path) = &this.page else { return };
                let Some(meeting) = this.meetings.iter().find(|meeting| meeting.path == *path) else { return };
                let kept = this.to_do.answer(meeting, any);
                this.to_do.fill(&this.meetings);
                this.list_kept(kept, cx);
            })
        };
        let none = button("no-to-dos", "No thanks", false).h(px(32.)).on_click(answer(false));
        let label = if wanted == asked.len() { "Keep" } else { "Keep the ticked" };
        let add = (wanted > 0).then(|| button("add-to-dos", label, true).on_click(answer(true)));
        let keep = match asked.len() {
            1 => "Keep it in Action items, to tick off once it’s done?",
            _ => "Keep them in Action items, to tick off once they’re done?",
        };
        let words = div()
            .flex()
            .flex_col()
            .child(div().font_weight(FontWeight::MEDIUM).child(head))
            .child(quiet(keep).text_size(px(13.)));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(16.))
                .bg(rgb(CARD))
                .border_1()
                .border_color(rgba(LINE))
                .child(words.px(px(10.)).pt(px(4.)))
                .child(div().flex().flex_col().children(lines))
                .child(div().flex().justify_end().gap(px(6.)).child(none).children(add)),
        )
    }

    /// `shown`: how much of it has come in, for one that takes another's place.
    fn to_do_line(&self, n: usize, item: &Item, shown: f32, cx: &mut Context<Self>) -> AnyElement {
        let done = item.done.is_some();
        let circle = div().flex().flex_none().items_center().justify_center().size(px(18.)).rounded_full();
        let circle = match item.done {
            Some(at) => circle.child(ticked(at, 18.)),
            None => circle
                .border_1()
                .border_color(rgb(INK_QUIET))
                .group_hover(format!("to-do {n}"), |s| s.border_color(rgb(CLAY))),
        };
        let from = item.meeting.as_ref().and_then(|of| self.meetings.iter().find(|meeting| stem(meeting) == *of));
        let from = from.map(|meeting| {
            let path: PathBuf = meeting.path.clone();
            still(quiet(meeting.title()).id(("to-do-from", n)))
                .flex_none()
                .max_w(px(170.))
                .truncate()
                .text_size(px(13.))
                .press()
                .hover(|style| style.text_color(rgb(CLAY)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // else it would be ticked too
                    cx.stop_propagation();
                    this.show(&path, window, cx);
                }))
        });
        let ask = self.asks_first().filter(|_| !done).map(|(app, sign)| {
            still(div().id(("ask-to-do", n)))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(26.))
                .rounded(px(8.))
                .press()
                .opacity(0.45)
                .group_hover(format!("to-do {n}"), |style| style.opacity(1.))
                .hover(|style| style.bg(rgba(LINE)))
                .tooltip(tip(app))
                .child(sign)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.ask_about_to_do(n, cx);
                }))
        });
        let text = div().flex_1().min_w_0().line_clamp(2);
        let text = match item.done {
            Some(at) => text.child(struck(&item.text, at)),
            None => text.child(SharedString::from(item.text.clone())),
        };
        let high = LINE_HIGH[usize::from(item.text.chars().count() > ONE_ROW)];
        let line = still(div().id(("to-do", n)))
            .group(format!("to-do {n}"))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(11.))
            .press()
            .hover(|style| style.bg(rgba(SOFTER)))
            .child(circle)
            .child(text)
            .children(from)
            .children(ask)
            .on_click(cx.listener(move |this, _, _, cx| this.tick_off(n, cx)));
        let line = item.folds(div().flex().flex_col().flex_none().child(line));
        line.when(shown < 1., |d| d.max_h(px(high * shown)).overflow_hidden().opacity(shown)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEPS: &str =
        "## Price\n- Up\n## Next steps\n- **You:** send the deck\n- **Ana:** new photos\n- **You:** call Dev";

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("loudpaper-to-do-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn held(dir: &Path, day: u32) -> Meeting {
        let path = dir.join(format!("Meeting 2026-12-{day:02} 10.00.md"));
        fs::write(&path, "**You** · 0:03\nHi.\n").unwrap();
        fs::write(voice_notes::meeting::summary_path(&path), STEPS).unwrap();
        Meeting::read(&path, None)
    }

    fn texts(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.text.as_str()).collect()
    }

    #[test]
    fn what_was_there_before_it_asked_stays_until_ticked() {
        let dir = folder("before");
        let meetings = [held(&dir, 20), held(&dir, 1)];
        let now = When::from_name("Meeting 2026-12-22 09.00").unwrap().minutes();
        let mut to_do = ToDo::of(Some(dir.join(FILE)));
        to_do.change(|list| list.asks_from = Some("2026-12-21 00.00".into())).unwrap();
        to_do.items = on_the_list(&to_do.list, &meetings, now);
        // not Ana's, nor those of three weeks ago
        assert_eq!(texts(&to_do.items), ["Send the deck", "Call Dev"]);
        assert!(asked(&to_do.list, &meetings[0]).is_empty(), "nor asked about");

        for typed in ["  Book   the room ", "Book the room", " "] {
            to_do.add(typed).unwrap();
        }
        assert_eq!(texts(&to_do.items), ["Book the room", "Send the deck", "Call Dev"]);
        to_do.tick(1).unwrap();
        assert_eq!(texts(&on_the_list(&to_do.list, &meetings, now)), ["Book the room", "Call Dev"]);
        to_do.put_back().unwrap();
        assert_eq!(on_the_list(&to_do.list, &meetings, now).len(), 3);
        assert!(to_do.items.iter().all(|item| item.done.is_none()));
        // their own go from the file once done
        to_do.tick(0).unwrap();
        assert!(to_do.list.own.is_empty());
        to_do.tick(0).unwrap();
        to_do.put_back().unwrap();
        assert_eq!(to_do.list.own, ["Book the room"], "ticked twice, it's put back once");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn once_the_last_of_theirs_is_ticked_and_seen_the_list_is_clear() {
        let dir = folder("clear");
        let mut to_do = ToDo::of(Some(dir.join(FILE)));
        to_do.add_all(&["Call Dev".into(), "Book the room".into()], &[]).unwrap();
        let mut theirs = Item::new("New photos".into(), None);
        theirs.kind = Some(Kind::Waiting);
        to_do.items.push(theirs);
        assert!(!to_do.is_clear() && !to_do.moves());
        let ago = || Instant::now().checked_sub(STAYS + Duration::from_secs(1));
        to_do.tick(0).unwrap();
        assert!(!to_do.sweep() && to_do.items.len() == 3 && to_do.moves(), "still seen");
        to_do.items[0].done = ago();
        assert!(to_do.sweep() && to_do.cleared.is_none(), "one is left");
        to_do.tick(0).unwrap();
        to_do.items[0].done = ago();
        assert!(to_do.sweep() && to_do.cleared.is_some() && to_do.is_clear());
        assert_eq!(texts(&to_do.items), ["New photos"], "what others do isn't theirs");
        assert_eq!(to_do.list.done_on.values().map(|day| to_do.done_on(*day)).max(), Some(2));
        to_do.put_back().unwrap();
        assert!(!to_do.is_clear());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_meetings_go_on_the_list_when_they_say_so_and_what_an_ai_app_ticks_is_seen() {
        let dir = folder("asked");
        let meetings = [held(&dir, 20)];
        let now = When::from_name("Meeting 2026-12-22 09.00").unwrap().minutes();
        let file = dir.join(FILE);
        let mut to_do = ToDo::of(Some(file.clone()));
        to_do.change(|list| list.asks_from = Some("2026-12-19 00.00".into())).unwrap();
        assert!(on_the_list(&to_do.list, &meetings, now).is_empty());
        assert_eq!(asked(&to_do.list, &meetings[0]), ["Send the deck", "Call Dev"]);
        to_do.off.push((stem(&meetings[0]), "Call Dev".into()));
        to_do.answer(&meetings[0], true).unwrap();
        assert!(asked(&to_do.list, &meetings[0]).is_empty());
        assert_eq!(texts(&on_the_list(&to_do.list, &meetings, now)), ["Send the deck"]);

        // by the server an AI app talks to
        List::change(&file, |list| list.finish(Some("Meeting 2026-12-20 10.00"), "Send the deck", true)).unwrap();
        to_do.read(&meetings);
        assert_eq!(to_do.list.ticked.len(), 1);
        assert!(on_the_list(&to_do.list, &meetings, now).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn whose_it_is_and_who_waits() {
        let dir = folder("whose");
        let path = dir.join("Meeting 2026-12-20 10.00.md");
        fs::write(&path, "**Riley Chen** · 0:03\nI'll send the prices.\n\n**You** · 0:10\nOkay.\n\n**Speaker 2** · 0:20\nCan you check the form?\n").unwrap();
        let steps = "## Next steps\n- **You:** Check the form\n  - 0:20 Speaker 2: “Can you check the form?”\n- **Riley Chen:** Send the prices\n  - 0:03 “I'll send the prices.”";
        fs::write(voice_notes::meeting::summary_path(&path), steps).unwrap();
        let meetings = [Meeting::read(&path, None)];
        let mut to_do = ToDo::of(Some(dir.join(FILE)));
        to_do.change(|list| list.asks_from = Some("2026-12-19 00.00".into())).unwrap();
        to_do.answer(&meetings[0], true).unwrap();
        to_do.fill(&meetings);
        let shown: Vec<_> = to_do.items.iter().map(|i| (i.text.as_str(), i.kind, i.to.as_deref(), i.waits())).collect();
        assert_eq!(
            shown,
            [
                ("Check the form", Some(Kind::Asked), None, false),
                ("Send the prices", Some(Kind::Waiting), Some("Riley Chen"), true),
            ]
        );
        // still theirs once the meeting is gone
        to_do.fill(&[]);
        assert!(to_do.items[1].waits() && !to_do.items[0].waits());

        let added = to_do.add_all(&["Book a room for Riley".into(), "Call the bank".into()], &meetings).unwrap();
        assert_eq!(added.len(), 2);
        let own: Vec<_> = to_do.items[..2].iter().map(|i| (i.text.as_str(), i.to.as_deref())).collect();
        assert_eq!(own, [("Book a room for Riley", Some("Riley Chen")), ("Call the bank", None)]);
        to_do.take_back(&added, &meetings).unwrap();
        assert_eq!(to_do.items.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn who_its_owed_to_is_known_or_left_out() {
        let dir = folder("owed");
        let path = dir.join("Meeting 2026-12-20 10.00.md");
        let said = |notes: &str| {
            fs::write(&path, notes).unwrap();
            Meeting::read(&path, None)
        };
        let three = "**Riley Chen** · 0:03\nHi.\n\n**You** · 0:10\nI'll do it.\n\n**Dev Patel** · 0:20\nAnd the numbers?\n\n**You** · 0:30\nSure.\n";
        let call = said(three);
        assert_eq!(owed_to(&call, "Send the deck", Some(10_000)).as_deref(), Some("Riley Chen"), "spoke before it");
        assert_eq!(owed_to(&call, "Send the numbers", Some(30_000)).as_deref(), Some("Dev Patel"));
        assert_eq!(owed_to(&call, "Send Riley the numbers", Some(30_000)).as_deref(), Some("Riley Chen"), "named");
        assert_eq!(owed_to(&call, "Send the deck", None), None);
        let two = said(
            "**Speaker 1** · 0:03\nHi.\n\n**Kim** · 0:05\nHi.\n\n**Speaker 1** · 0:08\nSo.\n\n**You** · 0:10\nI'll do it.\n",
        );
        assert_eq!(owed_to(&two, "Do it", Some(10_000)), None, "nobody knows who Speaker 1 is");
        let one = said("**Kim** · 0:05\nHi.\n\n**You** · 0:10\nI'll do it.\n");
        assert_eq!(owed_to(&one, "Do it", None).as_deref(), Some("Kim"));
        fs::remove_dir_all(dir).unwrap();
    }
}
