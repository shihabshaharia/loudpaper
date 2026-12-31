// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The Action items page: what they said they'd do, what they were asked to, and what they wait for from others, by
//! person, each with the words it was said in, to hear again where the sound was kept. At the top, a box to say or type
//! another in, and what's open with whoever they meet next. Each has a box to say or type a reply in: what's said is
//! written up as a message they change and send themselves. What's on it is kept in [`super::to_do`].

use super::{
    MeetingsWindow, Page,
    notes::{Meeting, When},
    pages::column,
    parts::{focus_on, quiet, still, tip, title},
    say::{MicBox, joined, voice_bars},
    tick::{self, struck, ticked},
    to_do::{Item, Show, asked, boxed, came_up, stem, whose},
};
use crate::{
    hear,
    look::{
        CLAY, EDGE, FAINT, FIELD, INK, INK_BODY, INK_QUIET, Icon, LINE, PAGE, Press, SOFTER, TITLE_FONT, VOICE, button,
        icon, rgb, rgba,
    },
    reply,
};
use gpui::{
    AnyElement, ClipboardItem, Context, Div, Focusable, FontWeight, KeyDownEvent, MouseButton, SharedString, Window,
    div, prelude::*, px,
};
use std::time::{Duration, Instant};
use voice_core::{Millis, calendar::Event, transcript::Track};
use voice_notes::{
    day,
    to_do::{DAYS, OWN, Step},
    yours::{Kind, origin},
};

/// How long before a meeting, an hour, the page says what's still owed to who's in it.
const SOON: i64 = 60;
/// How many days back "this week" goes.
const WEEK: i64 = 7;
/// Narrower than this, what's beside a promise goes under it.
const NARROW: f32 = 640.;
/// What's on the colour of the voice, light or dark.
const ON_VOICE: u32 = 0x141413;
/// The room before a promise's words, which its circle is in.
const CIRCLE: f32 = 40.;
/// How high the line of a done one is.
const DONE_HIGH: f32 = 38.;
/// How high the voice's bars are.
const BARS_HIGH: f32 = 26.;

/// The reply being written: to which of them, and since when what was said for it is being written up.
pub(super) struct Reply {
    to: Step,
    writing: Option<Instant>,
}

/// Its meeting, or that it's their own, and what it is.
fn step(item: &Item) -> Step {
    (item.meeting.clone().unwrap_or_else(|| OWN.into()), item.text.clone())
}

/// "Riley" of "Riley Chen".
fn first(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// Whether two names are one person's: the same, or the first name alone in one of them.
fn same_person(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    a == b || (first(&a) == first(&b) && (first(&a) == a || first(&b) == b))
}

fn number(many: usize) -> String {
    const NAMES: [&str; 10] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    NAMES.get(many).map_or_else(|| many.to_string(), |name| name.to_string())
}

/// "send the deck, fix the form and call Dev", at most three of them.
fn listed(all: &[&str]) -> String {
    let small = |what: &&str| {
        let mut letters = what.chars();
        let first: String = letters.next().map(|c| c.to_lowercase().collect()).unwrap_or_default();
        first + letters.as_str()
    };
    let mut shown: Vec<String> = all.iter().take(3).map(small).collect();
    if all.len() > 3 {
        shown.push(format!("{} more", number(all.len() - 3)));
    }
    match shown.pop() {
        Some(last) if shown.is_empty() => last,
        Some(last) => format!("{} and {last}", shown.join(", ")),
        None => String::new(),
    }
}

/// Those owed to one person, or to nobody it can say, by their places in the list. In the order of the list, those
/// without a person after, and their own last.
#[derive(Debug, PartialEq, Eq)]
struct Group {
    /// None for a meeting's whose person isn't known.
    to: Option<String>,
    own: bool,
    items: Vec<usize>,
}

fn groups(items: &[Item]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (n, item) in items.iter().enumerate() {
        // one of their own that's for somebody goes with them
        let own = item.meeting.is_none() && item.to.is_none();
        let same = |group: &&mut Group| {
            group.own == own
                && match (&group.to, &item.to) {
                    (Some(a), Some(b)) => same_person(a, b),
                    (None, None) => true,
                    _ => false,
                }
        };
        match groups.iter_mut().find(same) {
            Some(group) => {
                // the whole name, if one has it
                if item.to.as_ref().map(String::len) > group.to.as_ref().map(String::len) {
                    group.to.clone_from(&item.to);
                }
                group.items.push(n);
            }
            None => groups.push(Group { to: item.to.clone(), own, items: vec![n] }),
        }
    }
    groups.sort_by_key(|group| (group.own, group.to.is_none()));
    groups
}

/// The next meeting with this person.
fn meets<'a>(events: &'a [Event], who: &str) -> Option<&'a Event> {
    events.iter().find(|event| event.people.iter().any(|name| same_person(name, who)))
}

fn said_words(said: &str) -> Div {
    div()
        .font_family(TITLE_FONT)
        .text_size(px(15.))
        .line_height(px(21.))
        .text_color(rgb(INK_BODY))
        .child(SharedString::from(format!("“{said}”")))
}

impl MeetingsWindow {
    /// The page: who's next, whether something is done, what's owed to whom, meetings that still ask, and what was kept.
    pub(super) fn action_items_page(&self, wide: f32, cx: &mut Context<Self>) -> Div {
        let items = &self.to_do.items;
        let next = self.coming_up.next();
        let events = next.as_ref().map_or(&[][..], |(events, _)| events);
        let mut groups = groups(items);
        // whom they meet first is first
        groups.sort_by_key(|group| {
            let meets = group.to.as_ref().and_then(|who| meets(events, who)).map_or(i64::MAX, |event| event.start);
            (group.own, group.to.is_none(), meets)
        });
        let show = self.to_do.show;
        for group in &mut groups {
            group.items.retain(|&n| show.has(&items[n]));
        }
        let lists: Vec<Div> = groups
            .iter()
            .filter(|group| !group.items.is_empty())
            .map(|group| self.group(group, next.as_ref().map(|(events, _)| events.as_slice()), wide, cx))
            .collect();
        let clear = self.nothing_left(wide).filter(|_| show != Show::Waiting);
        // together at the top, closer to each other than to the lists
        let top: Vec<Div> = [self.add_box(cx)]
            .into_iter()
            .chain(self.next_person(next.as_ref()))
            .chain(self.is_it_done(wide, cx))
            .chain(clear)
            .collect();
        let pick = self.pick(cx);
        let undo = self.to_do.undo.is_some().then(|| {
            still(quiet("Undo").id("undo-kept"))
                .text_size(px(13.))
                .press()
                .hover(|style| style.text_color(rgb(CLAY)))
                .on_click(cx.listener(|this, _, _, cx| {
                    let kept = this.to_do.put_back();
                    this.list_kept(kept, cx);
                }))
        });
        let words = div().flex().flex_wrap().items_center().gap_x(px(18.)).child(title("Action items", 30.));
        let words = words.children(self.tally());
        let head = div().px(px(8.)).flex().items_center().justify_between().child(words);
        let body = column()
            .gap(px(28.))
            .child(head.children(undo))
            .child(div().flex().flex_col().gap(px(10.)).children(top))
            .children(self.ticked_by_ai(cx))
            .children(self.problem_line(false).map(|why| why.px(px(8.))))
            .children(pick)
            .children(lists)
            .children(self.still_asks(cx))
            .children(self.kept_this_week(cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top(Vec::new(), cx))
            .child(self.scrolls("action-items-page", body))
    }

    /// Whether something on the page moves by itself.
    pub(super) fn action_items_move(&self) -> bool {
        self.page == Page::ActionItems && (self.is_writing_up() || hear::is_on())
    }

    /// The box to say or type another in, always there. Several said at once are each put on the list.
    pub(super) fn add_box(&self, cx: &mut Context<Self>) -> Div {
        let listens = self.listens_in(MicBox::ToDo);
        let adding = self.to_do.adding.is_some();
        let empty = self.new_to_do.read(cx).text().trim().is_empty();
        let words = match () {
            () if listens => self.hearing("Return stops. Look it over, then Return adds it.", cx),
            () if adding => {
                div().flex().items_center().gap(px(12.)).child(voice_bars(self.made, 0., 30.)).child(quiet("Adding…"))
            }
            () => div().flex().child(self.new_to_do.clone()),
        };
        let add = (!empty && !listens && !adding).then(|| {
            button("add-to-do", "Add", true).on_click(cx.listener(|this, _, window, cx| this.add_to_do(window, cx)))
        });
        let mic = (!adding).then(|| self.mic_in(MicBox::ToDo, cx));
        let field = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(52.))
            .pl(px(18.))
            .pr(px(9.))
            .rounded(px(16.))
            .bg(rgb(FIELD))
            .border_1()
            .border_color(if listens { rgb(VOICE) } else { rgb(EDGE) })
            .cursor_text()
            .on_mouse_down(MouseButton::Left, focus_on(&self.new_to_do, cx))
            .child(words.flex_1().min_w_0())
            .child(mic_and(mic, add))
            .on_key_down(cx.listener(|this, event, window, cx| this.adding_key(event, window, cx)));
        let added = &self.to_do.just_added;
        let says = match added.len() {
            0 => None,
            1 => Some(format!("Added “{}”", added[0])),
            many => Some(format!("Added {} things", number(many))),
        };
        let says = says.map(|says| {
            let undo = still(quiet("Undo").id("undo-added"))
                .flex_none()
                .press()
                .text_color(rgb(INK_BODY))
                .hover(|style| style.text_color(rgb(CLAY)))
                .on_click(cx.listener(|this, _, _, cx| {
                    let added = std::mem::take(&mut this.to_do.just_added);
                    let kept = this.to_do.take_back(&added, &this.meetings);
                    this.list_kept(kept, cx);
                }));
            let words = quiet(says).min_w_0().truncate();
            div().flex().gap(px(10.)).px(px(18.)).pt(px(7.)).text_size(px(13.)).child(words).child(undo)
        });
        div().flex().flex_col().child(field).children(says)
    }

    /// Everything, for them, or what they wait for; only once there's some of both.
    fn pick(&self, cx: &mut Context<Self>) -> Option<Div> {
        let left = || self.to_do.items.iter().filter(|item| item.done.is_none());
        let waiting = left().filter(|item| item.waits()).count();
        let all = left().count();
        let show = self.to_do.show;
        if show == Show::All && (waiting == 0 || waiting == all) {
            return None;
        }
        let one = |id: &'static str, label: &str, many: usize, to: Show| {
            let on = show == to;
            still(div().id(id))
                .press()
                .flex_none()
                .px(px(12.))
                .py(px(5.))
                .rounded_full()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .when(on, |d| d.bg(rgb(INK)).text_color(rgb(PAGE)))
                .when(!on, |d| d.bg(rgba(SOFTER)).text_color(rgb(INK_BODY)).hover(|style| style.bg(rgba(LINE))))
                .child(SharedString::from(format!("{label} {many}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.to_do.show = to;
                    cx.notify();
                }))
        };
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .px(px(8.))
                .child(one("show-all", "Everything", all, Show::All))
                .child(one("show-yours", "For you", all - waiting, Show::Yours))
                .child(one("show-waiting", "Waiting on others", waiting, Show::Waiting)),
        )
    }

    fn group_head(&self, name: String, beside: Option<String>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(12.))
            .px(px(8.))
            .pb(px(9.))
            .border_b_1()
            .border_color(rgba(LINE))
            .child(title(name, 19.))
            .children(beside.map(|says| quiet(says).text_size(px(13.))))
    }

    /// "Riley Chen, in 20 minutes", and what's open between them; once all of it is done, that too.
    fn next_person(&self, next: Option<&(Vec<Event>, i64)>) -> Option<Div> {
        let (events, now) = next?;
        let items: Vec<&Item> = self.to_do.items.iter().filter(|item| item.done.is_none()).collect();
        let with = |name: &str, waits: bool| -> Vec<&str> {
            let theirs =
                |item: &&&Item| item.waits() == waits && item.to.as_ref().is_some_and(|to| same_person(to, name));
            items.iter().filter(theirs).map(|item| item.text.as_str()).collect()
        };
        let near = || events.iter().filter(|event| event.start - now <= SOON);
        let everyone = || near().flat_map(|event| event.people.iter().map(move |name| (event, name)));
        let kept = || self.done_this_week().filter_map(|((of, what), _)| self.whose_was(of, what));
        let (event, name) = everyone()
            .find(|(_, name)| !with(name, false).is_empty() || !with(name, true).is_empty())
            .or_else(|| everyone().find(|(_, name)| kept().any(|who| same_person(&who, name))))?;
        let when = match event.start - now {
            ..=0 => "now".to_string(),
            1 => "in 1 minute".into(),
            minutes => format!("in {minutes} minutes"),
        };
        let (left, waits) = (with(name, false), with(name, true));
        let who = first(name);
        let yours = (!left.is_empty()).then(|| format!("For {who}: {}.", listed(&left)));
        let theirs = (!waits.is_empty()).then(|| format!("You’re waiting for {who} to {}.", listed(&waits)));
        let says: Vec<String> = yours.into_iter().chain(theirs).collect();
        let says = match says.is_empty() {
            true => "Nothing left open between you. Go in with a clear head.".to_string(),
            false => says.join(" "),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .px(px(20.))
                .py(px(17.))
                .rounded(px(16.))
                .bg(rgb(VOICE))
                .text_color(rgb(ON_VOICE))
                .child(title(format!("{name}, {when}"), 21.))
                .child(div().line_height(px(21.)).child(says)),
        )
    }

    /// One at a time: something they said since sounds like having done one of these.
    fn is_it_done(&self, wide: f32, cx: &mut Context<Self>) -> Option<Div> {
        let there = |step: &Step| {
            let is = |item: &Item| item.meeting.as_ref() == Some(&step.0) && item.text == step.1;
            self.to_do.items.iter().position(|item| is(item) && item.done.is_none())
        };
        let (step, said, n) =
            self.to_do.list.maybe.iter().find_map(|(step, said)| there(step).map(|n| (step.clone(), said, n)))?;
        let yes =
            button("is-done", "Yes, done", true).on_click(cx.listener(move |this, _, _, cx| this.tick_off(n, cx)));
        let what = step.1.clone();
        let no = button("not-yet", "Not yet", false).h(px(32.)).on_click(cx.listener(move |this, _, _, cx| {
            let kept = this.to_do.change(|list| list.not_yet(&step.0, &step.1));
            this.list_kept(kept, cx);
        }));
        let item = &self.to_do.items[n];
        let who = match (item.waits(), item.to.as_deref()) {
            (false, _) => "you",
            (true, Some(name)) => first(name),
            (true, None) => "somebody",
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(quiet(format!("In a call since, {who} said")).text_size(px(13.)))
            .child(said_words(said))
            .child(div().pt(px(2.)).child(SharedString::from(format!("Is this one done? {what}"))));
        let buttons = div().flex().flex_none().gap(px(6.)).child(no).child(yes);
        let card = boxed().p(px(0.)).px(px(18.)).py(px(14.)).gap(px(12.));
        Some(if wide < NARROW {
            card.child(words).child(buttons)
        } else {
            card.child(div().flex().items_center().gap(px(16.)).child(words).child(buttons))
        })
    }

    /// What's open with one person, and when they next meet; or their own list.
    fn group(&self, group: &Group, events: Option<&[Event]>, wide: f32, cx: &mut Context<Self>) -> Div {
        let head = match &group.to {
            Some(who) => {
                let meets = events.map(|events| match meets(events, who) {
                    Some(event) if event.start <= self.coming_up_now() => "You’re meeting now".to_string(),
                    Some(event) => {
                        let start = When::from_minutes(event.start);
                        let day = match start.short_day(self.today).as_str() {
                            "Today" => "today".to_string(),
                            "Tomorrow" => "tomorrow".into(),
                            day => format!("on {day}"),
                        };
                        format!("Meets you {day} at {}", start.clock())
                    }
                    None => "No meeting in the next 7 days".into(),
                });
                self.group_head(who.clone(), meets)
            }
            None if group.own => self.group_head("On your own list".into(), None),
            None => self.group_head("From your meetings".into(), None),
        };
        let rows: Vec<_> = group.items.iter().map(|&n| self.promise(n, wide, cx)).collect();
        // goes with the last of them
        let there = group.items.iter().map(|&n| self.to_do.items[n].there()).fold(0., f32::max);
        let head = head.when(there < 1., |d| d.max_h(px(50. * there)).overflow_hidden().opacity(there));
        div().flex().flex_col().child(head).children(rows)
    }

    fn coming_up_now(&self) -> i64 {
        self.coming_up.next().map_or(i64::MAX, |(_, now)| now)
    }

    /// One of them: a circle to tick, what it is, how it came up and was said, and a box to reply in.
    fn promise(&self, n: usize, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let item = &self.to_do.items[n];
        let done = item.done.is_some();
        let narrow = wide < NARROW;
        let circle = div().flex().flex_none().items_center().justify_center().size(px(20.)).rounded_full();
        let circle = match item.done {
            Some(at) => circle.child(ticked(at, 20.)),
            None => circle
                .border_1()
                .when(item.waits(), |d| d.border_dashed())
                .border_color(rgb(INK_QUIET))
                .group_hover("tick", |s| s.border_color(rgb(CLAY))),
        };
        // easier to hit than it looks
        let tick = still(div().id(("keep", n)))
            .group("tick")
            .flex_none()
            .w(px(CIRCLE))
            .pl(px(8.))
            .pt(px(3.))
            .pb(px(12.))
            .press()
            .when(!done, |d| d.tooltip(tip("Done")))
            .child(circle)
            .on_click(cx.listener(move |this, _, _, cx| this.tick_off(n, cx)));
        let what = div().text_size(px(16.)).line_height(px(23.)).font_weight(FontWeight::MEDIUM);
        let what = match item.done {
            Some(at) => what.child(struck(&item.text, at)),
            None => what.child(SharedString::from(item.text.clone())),
        };
        let from = item.meeting.as_ref().and_then(|of| self.meetings.iter().find(|meeting| stem(meeting) == *of));
        let said = item.said.as_ref().map(|(at, said)| {
            let voice = from.and_then(|meeting| self.voice(n, meeting, *at, said, cx));
            let words = said_words(said).flex_1().min_w_0();
            let row = div().flex().gap(px(12.)).pt(px(6.));
            match voice {
                Some(voice) if narrow => row.flex_col().gap(px(6.)).child(voice).child(words.flex_none()),
                Some(voice) => row.items_center().child(voice).child(words),
                None => row.child(words),
            }
        });
        let came = came_up(item.kind, item.to.as_deref())
            .map(|came| quiet(came).pt(px(2.)).text_size(px(13.)).when(item.waits(), |d| d.text_color(rgb(CLAY))));
        let from = from.map(|meeting| {
            let path = meeting.path.clone();
            let day = meeting.at().short_day(self.today);
            let into = match item.said.as_ref().map(|(at, _)| at / 60_000) {
                Some(0) => format!("{day}, at the start of {}", meeting.title()),
                Some(minutes) => format!("{day}, {minutes} min into {}", meeting.title()),
                None => format!("{day}, {}", meeting.title()),
            };
            still(quiet(into).id(("promise-from", n)))
                .pt(px(5.))
                .truncate()
                .text_size(px(13.))
                .press()
                .hover(|style| style.text_color(rgb(CLAY)))
                .on_click(cx.listener(move |this, _, window, cx| this.show(&path, window, cx)))
        });
        let answering = self.reply.as_ref().filter(|reply| reply.to == step(item));
        let ask = self.asks_first().filter(|_| !done).map(|(app, sign)| {
            still(div().id(("ask-promise", n)))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(8.))
                .press()
                .opacity(0.55)
                .hover(|style| style.bg(rgba(SOFTER)).opacity(1.))
                .tooltip(tip(app))
                .child(sign)
                .on_click(cx.listener(move |this, _, _, cx| this.ask_about_to_do(n, cx)))
        });
        // there's nobody to tell about one that's only their own; a ticked one keeps its height until it folds
        let has_somebody = item.meeting.is_some() || item.to.is_some();
        let reply = has_somebody.then(|| match answering {
            Some(reply) => self.reply_box(reply, cx),
            None => self.reply_line(n, item, cx),
        });
        let what = what.flex_1().min_w_0().pt(px(2.));
        let head = div().flex().items_start().gap(px(8.)).child(what).children(ask);
        let body = div().flex_1().min_w_0().flex().flex_col().child(head).children(came);
        let rest = div().flex().flex_col().children(said).children(from).children(self.slack_line(n, item, cx));
        let rest = rest.children(reply).when(done, |d| d.opacity(0.45));
        let row = div().flex().flex_none().py(px(15.)).border_b_1().border_color(rgba(LINE));
        item.folds(div().flex().flex_col().flex_none().child(row.child(tick).child(body.child(rest))))
            .into_any_element()
    }

    /// The way to hear it again, with the shape of how it was said; nothing where its sound wasn't kept.
    fn voice(&self, n: usize, meeting: &Meeting, at: Millis, said: &str, cx: &mut Context<Self>) -> Option<Div> {
        if !crate::kept_audio::has_sound(&meeting.path) {
            return None;
        }
        let until = meeting.notes.turns.iter().map(|turn| turn.at).find(|turn| *turn > at);
        // its own number, beside those of the meeting's turns: two may be said in one turn
        let mark = said.bytes().fold(at as usize, |mark, byte| mark.wrapping_mul(31) + usize::from(byte)) | 1 << 40;
        let far = hear::how_far(&meeting.path, mark);
        let track =
            if self.to_do.items[n].kind.is_none_or(|kind| kind == Kind::Said) { Track::Me } else { Track::Them };
        let shape = hear::shape(&meeting.path, track, at, until, said).unwrap_or([0.; hear::BARS]);
        let played = far.map_or(0., |far| far * hear::BARS as f32);
        let bars = shape.iter().enumerate().map(|(n, loud)| {
            let mut quieter = rgb(INK_QUIET);
            quieter.a = 0.55;
            let colour = if (n as f32) < played { rgb(VOICE) } else { quieter };
            div().w(px(2.5)).h(px(3. + (BARS_HIGH - 3.) * loud)).rounded_full().bg(colour)
        });
        let (path, said) = (meeting.path.clone(), said.to_string());
        let play = div()
            .id(("hear-promise", n))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .border_1()
            .border_color(rgba(LINE))
            .press()
            .hover(|style| style.bg(rgba(SOFTER)))
            .tooltip(tip(if far.is_some() { "Stop" } else { "Hear it said" }))
            .child(icon(if far.is_some() { Icon::Stop } else { Icon::Play }, 12., CLAY))
            .on_click(cx.listener(move |this, _, _, cx| {
                let playing = hear::is_playing(&path, mark);
                match playing {
                    true => hear::stop(),
                    false => hear::play_words(path.clone(), mark, track, at, until, Some(said.clone())),
                }
                this.hearing = (!playing).then(Instant::now);
                cx.notify();
            }));
        let bars = div().flex().flex_none().items_center().gap(px(2.)).h(px(BARS_HIGH)).children(bars);
        Some(div().flex().flex_none().items_center().gap(px(10.)).child(play).child(bars))
    }

    /// Opens the box to reply about the `n`th in, to type or, with `say`, to say it.
    fn open_reply(&mut self, n: usize, say: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.to_do.items.get(n) else { return };
        let to = step(item);
        self.drop_reply();
        self.reply = Some(Reply { to, writing: None });
        self.problem = None;
        self.message.update(cx, |field, cx| {
            field.set_placeholder("Type it, or click the microphone and say it");
            field.clear(window, cx);
        });
        window.focus(&self.message.read(cx).focus_handle(cx), cx);
        if say {
            hear::stop();
            self.start_mic(MicBox::Reply, window, cx);
        }
        cx.notify();
    }

    /// Lets go of a reply, and stops listening for it.
    pub(super) fn drop_reply(&mut self) {
        if self.listens_in(MicBox::Reply) {
            self.drop_mic();
        }
        self.reply = None;
    }

    fn is_writing_up(&self) -> bool {
        self.to_do.adding.is_some() || self.reply.as_ref().is_some_and(|reply| reply.writing.is_some())
    }

    /// A message is there to type in.
    pub(super) fn has_message(&self) -> bool {
        self.reply.as_ref().is_some_and(|reply| reply.writing.is_none())
    }

    /// What was said for a reply: written up as a message when it's all there is, else put after what's there.
    pub(super) fn said_for_reply(&mut self, said: String, window: &mut Window, cx: &mut Context<Self>) {
        let there = self.message.read(cx).text().trim().to_string();
        let Some(answer) = &mut self.reply else { return };
        if !there.is_empty() {
            self.message.update(cx, |field, cx| field.put(&joined(&there, &said), window, cx));
            return cx.notify();
        }
        answer.writing = Some(Instant::now());
        let to = answer.to.clone();
        let item = self.to_do.items.iter().find(|item| step(item) == to);
        let (whom, waits) = item.map_or((None, false), |item| (item.to.clone(), item.waits()));
        let what = to.1.clone();
        let writing = cx
            .background_executor()
            .spawn(async move { reply::write(whom.as_deref().map(first), &what, waits, &said) });
        cx.spawn_in(window, async move |this, cx| {
            let message = writing.await;
            // the window may have closed meanwhile
            let _ = this.update_in(cx, |this, window, cx| {
                let waits = |reply: &&mut Reply| reply.to == to && reply.writing.is_some();
                let Some(reply) = this.reply.as_mut().filter(waits) else { return };
                reply.writing = None;
                this.message.update(cx, |field, cx| field.set_text(&message, window, cx));
                window.focus(&this.message.read(cx).focus_handle(cx), cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Where a reply goes, before it's clicked: it looks like the box it becomes.
    fn reply_line(&self, n: usize, item: &Item, cx: &mut Context<Self>) -> Div {
        let says = match (item.to.as_deref().map(first), item.waits()) {
            (Some(who), false) => format!("Reply to {who}…"),
            (Some(who), true) => format!("Remind {who}…"),
            (None, false) => "Write a reply…".into(),
            (None, true) => "Write a reminder…".into(),
        };
        let words = quiet(says)
            .id(("reply-to", n))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .h_full()
            .pl(px(14.))
            .text_size(px(14.))
            .press()
            .cursor_text()
            .on_click(cx.listener(move |this, _, window, cx| this.open_reply(n, false, window, cx)));
        // a meeting going on would hear it
        let can = self.going.is_none();
        let mic = still(div().id(("say", n)))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded_full()
            .when(!can, |d| d.opacity(0.35).tooltip(tip("Not while a meeting is recording")))
            .when(can, |d| {
                d.press()
                    .aria_label("Say it")
                    .hover(|style| style.bg(rgba(SOFTER)))
                    .tooltip(tip("Say it"))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_reply(n, true, window, cx)))
            })
            .child(icon(Icon::Mic, 14., CLAY));
        div()
            .flex()
            .items_center()
            .h(px(36.))
            .mt(px(11.))
            .pr(px(4.))
            .rounded(px(12.))
            .bg(rgba(FAINT))
            .border_1()
            .border_color(rgba(LINE))
            .child(words)
            .child(mic)
    }

    /// The box a reply is typed or said in, with the message there to change and copy.
    fn reply_box(&self, reply: &Reply, cx: &mut Context<Self>) -> Div {
        let listens = self.listens_in(MicBox::Reply);
        let card = div().flex().flex_col().mt(px(11.)).px(px(14.)).py(px(11.)).gap(px(10.)).rounded(px(12.));
        let card = card.on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if this.mic_key(&event.keystroke.key, cx) {
                return cx.stop_propagation();
            }
            if event.keystroke.key == "escape" {
                this.drop_reply();
                cx.stop_propagation();
                cx.notify();
            }
        }));
        let card = card.bg(rgb(FIELD)).border_1().border_color(if listens { rgb(VOICE) } else { rgb(EDGE) });
        let label = if reply.writing.is_some() { "Cancel" } else { "Discard" };
        let away = button("drop-reply", label, false).h(px(32.)).on_click(cx.listener(|this, _, _, cx| {
            this.drop_reply();
            cx.notify();
        }));
        if let Some(since) = reply.writing {
            let slow = since.elapsed() > Duration::from_secs(6);
            let says = if slow { "Still writing it up…" } else { "Writing it up…" };
            let row = div().flex().items_center().gap(px(12.)).child(voice_bars(self.made, 0., 30.));
            return card.child(row.child(quiet(says).flex_1()).child(away));
        }
        let card = card.cursor_text().on_mouse_down(MouseButton::Left, focus_on(&self.message, cx));
        let written = self.message.read(cx).text().trim().to_string();
        let words = (!listens)
            .then(|| div().text_size(px(15.)).line_height(px(23.)).text_color(rgb(INK)).child(self.message.clone()));
        let hearing = listens.then(|| {
            self.hearing(
                match written.is_empty() {
                    true => "Say what you want to tell them. It’s written up as a message.",
                    false => "What you say goes after what’s there.",
                },
                cx,
            )
        });
        let copied = self.has_copied("reply");
        let copy = (!written.is_empty() && !listens).then(|| {
            button("copy-reply", if copied { "Copied" } else { "Copy message" }, true).on_click(cx.listener(
                |this, _, _, cx| {
                    let message = this.message.read(cx).text().trim().to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(message));
                    this.copied = Some(("reply".into(), Instant::now()));
                    cx.notify();
                },
            ))
        });
        let sends = copy.is_some().then(|| quiet("You send it yourself.").text_size(px(13.)));
        let left = div().flex().flex_1().min_w_0().flex_wrap().items_center().gap(px(8.));
        let left = left.children(copy).child(away).children(sends);
        let foot = div().flex().items_center().gap(px(8.)).child(left).child(self.mic_in(MicBox::Reply, cx));
        card.children(words).children(hearing).child(foot)
    }

    /// Meetings whose summaries still ask what to keep.
    fn still_asks(&self, cx: &mut Context<Self>) -> Option<Div> {
        let now = When::now().map_or(i64::MAX, When::minutes);
        let recent = self.meetings.iter().filter(|meeting| now - meeting.at().minutes() <= DAYS * 24 * 60);
        let waiting: Vec<_> = recent
            .filter_map(|meeting| Some((meeting, asked(&self.to_do.list, meeting).len())).filter(|(_, many)| *many > 0))
            .enumerate()
            .map(|(n, (meeting, many))| {
                let path = meeting.path.clone();
                still(div().id(("to-choose", n)))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(8.))
                    .py(px(11.))
                    .rounded(px(10.))
                    .press()
                    .hover(|style| style.bg(rgba(SOFTER)))
                    .child(icon(Icon::Doc, 15., INK_QUIET))
                    .child(div().flex_1().min_w_0().truncate().child(meeting.title()))
                    .child(quiet(format!("{many} to choose")).flex_none().text_size(px(13.)))
                    .on_click(cx.listener(move |this, _, window, cx| this.show(&path, window, cx)))
            })
            .collect();
        let head = || self.group_head("Not yet kept".into(), None);
        (!waiting.is_empty()).then(|| div().flex().flex_col().child(head()).children(waiting))
    }

    /// What was done in the last week, the latest first, and on which day.
    fn done_this_week(&self) -> impl Iterator<Item = (&Step, day::Day)> {
        let list = &self.to_do.list;
        let from = self.today.map(|today| today.minutes().div_euclid(24 * 60) - WEEK);
        let done = list.done.iter().rev().filter_map(|step| Some((step, *list.done_on.get(step)?)));
        done.filter(move |(_, day)| from.is_none_or(|from| day.0 > from))
    }

    /// Who one of the done ones was for, or was done by.
    fn whose_was(&self, of: &str, what: &str) -> Option<String> {
        let meeting = self.meetings.iter().find(|meeting| stem(meeting) == of)?;
        whose(meeting, what, origin(meeting.summary_read(), what).as_ref())
    }

    /// How much of a done one is under "Done this week": the rest of it is still folding away above.
    fn has_come_down(&self, done: &Step) -> f32 {
        let above = self.to_do.items.iter().find(|item| item.done.is_some() && step(item) == *done);
        1. - above.map_or(0., Item::there)
    }

    /// The face once nothing is theirs to do, with the last days' bars; and what comes here, before there's anything.
    fn nothing_left(&self, wide: f32) -> Option<Div> {
        if !self.to_do.is_clear() {
            return None;
        }
        let done: Vec<day::Day> = self.done_this_week().map(|(_, day)| day).collect();
        let (Some(today), false) = (self.today, done.is_empty()) else {
            if !self.to_do.items.is_empty() {
                return None;
            }
            let says = "After a meeting, Loudpaper asks which of its action items to keep. They come here.";
            return Some(tick::all_done("Nothing to do yet", says.into(), None, false, None));
        };
        let today = today.minutes().div_euclid(24 * 60);
        let days: Vec<(&str, usize, usize)> = (today - WEEK + 1..=today)
            .map(|day| {
                let on = day::Day(day);
                const LETTERS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
                (LETTERS[on.weekday()], on.weekday(), done.iter().filter(|done| **done == on).count())
            })
            .collect();
        let says = match self.done_today() {
            0 => tick::finished(done.len(), "this week"),
            many => tick::finished(many, "today"),
        };
        let week = (wide >= NARROW).then(|| tick::week(&days));
        Some(tick::all_done("All done", says, self.to_do.cleared, false, week))
    }

    fn kept_this_week(&self, cx: &mut Context<Self>) -> Option<Div> {
        let mut days: Vec<(day::Day, f32, Vec<Div>)> = Vec::new();
        // one just ticked comes here as it folds away above
        let done = self.done_this_week().map(|(done, day)| (done, day, self.has_come_down(done)));
        for (n, (done, day, here)) in done.filter(|(.., here)| *here > 0.).enumerate() {
            let line = {
                let (of, what) = done.clone();
                let whom = self.whose_was(&of, &what).map(|who| {
                    let by = if self.to_do.list.is_waiting(&of, &what) { "from" } else { "for" };
                    quiet(format!("{by} {}", first(&who))).flex_none().max_w(px(140.)).truncate().text_size(px(13.))
                });
                let back = still(quiet("Put back").id(("undo-done", n)))
                    .flex_none()
                    .text_size(px(13.))
                    .press()
                    .opacity(0.)
                    .group_hover(format!("kept {n}"), |style| style.opacity(1.))
                    .hover(|style| style.text_color(rgb(CLAY)))
                    .on_click(cx.listener({
                        let what = what.clone();
                        move |this, _, _, cx| {
                            let of = (of != OWN).then_some(of.as_str());
                            let kept = this.to_do.change(|list| list.put_back(of, &what, 0));
                            (this.to_do.undo, this.to_do.looked) = (None, Instant::now());
                            this.to_do.fill(&this.meetings);
                            this.list_kept(kept, cx);
                        }
                    }));
                div()
                    .group(format!("kept {n}"))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .h(px(DONE_HIGH * here))
                    .rounded(px(10.))
                    .hover(|style| style.bg(rgba(FAINT)))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(20.))
                            .rounded_full()
                            .bg(tick::colour(day.weekday()))
                            .child(icon(Icon::Check, 12., tick::CHECK)),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_color(rgb(INK_BODY)).child(what))
                    .children(whom)
                    .child(back)
                    .when(here < 1., |d| d.overflow_hidden().opacity(here))
            };
            match days.last_mut() {
                Some((last, most, lines)) if *last == day => {
                    *most = most.max(here);
                    lines.push(line);
                }
                _ => days.push((day, here, vec![line])),
            }
        }
        // a heading comes in with the first under it
        let comes = |head: Div, high: f32, here: f32| {
            head.when(here < 1., |d| d.max_h(px(high * here)).overflow_hidden().opacity(here))
        };
        let here = days.iter().map(|(_, here, _)| *here).fold(0., f32::max);
        if days.is_empty() {
            return None;
        }
        let days = days.into_iter().map(|(day, here, lines)| {
            let name = When::from_minutes(day.0 * 24 * 60).day_name(self.today);
            let name =
                quiet(name).px(px(14.)).pt(px(12.)).pb(px(4.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM);
            div().flex().flex_col().child(comes(name, 36., here)).children(lines)
        });
        let head = comes(self.group_head("Done this week".into(), None).border_b_0().pb(px(4.)), 50., here);
        Some(div().flex().flex_col().child(head).child(boxed().pt(px(0.)).pb(px(8.)).children(days)))
    }
}

/// The microphone at the right end of a box, with what's beside it.
fn mic_and(mic: Option<impl IntoElement>, add: Option<impl IntoElement>) -> Div {
    div().flex().flex_none().items_center().gap(px(6.)).children(mic).children(add)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str, meeting: Option<&str>, to: Option<&str>) -> Item {
        let some = |text: Option<&str>| text.map(String::from);
        Item {
            text: text.into(),
            meeting: some(meeting),
            said: None,
            to: some(to),
            kind: None,
            done: None,
            high: Default::default(),
        }
    }

    #[test]
    fn they_are_grouped_by_person_and_their_own_come_last() {
        let items = [
            item("Book the room", None, None),
            item("Send the deck", Some("m"), Some("Riley")),
            item("Look into it", Some("m"), None),
            item("Send the numbers", Some("m"), Some("Dev Patel")),
            item("Fix the form", Some("n"), Some("Riley Chen")),
        ];
        let groups = groups(&items);
        let shown: Vec<_> = groups.iter().map(|group| (group.to.as_deref(), group.own, group.items.clone())).collect();
        assert_eq!(
            shown,
            [
                (Some("Riley Chen"), false, vec![1, 4]),
                (Some("Dev Patel"), false, vec![3]),
                (None, false, vec![2]),
                (None, true, vec![0]),
            ]
        );
    }

    #[test]
    fn two_people_with_one_first_name_arent_mixed_up() {
        assert!(same_person("Riley", "riley chen") && same_person("Riley Chen", "Riley Chen"));
        assert!(!same_person("Sam Lee", "Sam Park") && !same_person("Kim", "Sam"));
        let event = |start, people: &[&str]| Event {
            title: "Call".into(),
            start,
            end: start + 30,
            link: None,
            people: people.iter().map(|name| name.to_string()).collect(),
        };
        let events = [event(10, &["Dev Patel"]), event(60, &["Kim Park", "Riley Chen"])];
        assert_eq!(meets(&events, "Riley").map(|event| event.start), Some(60));
        assert_eq!(meets(&events, "Omar"), None);
    }

    #[test]
    fn what_is_owed_reads_as_a_sentence() {
        assert_eq!(listed(&["Send the deck"]), "send the deck");
        assert_eq!(listed(&["Send the deck", "Fix the form"]), "send the deck and fix the form");
        assert_eq!(listed(&["A", "B", "C", "D", "E"]), "a, b, c and two more");
        assert_eq!((number(2), number(12)), ("two".into(), "12".into()));
    }
}
