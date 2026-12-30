// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! What's next in the person's calendar, at the top of Home: the offer to connect it, then the coming week's meetings.

use super::{
    MeetingsWindow, Page, folders,
    notes::When,
    pages::TIMES,
    parts::{icon_button, quiet, still},
};
use crate::{
    calendar::{self, Event},
    look::{CARD, CLAY, INK_QUIET, Icon, LINE, SOFTER, button, icon, rgb, rgba},
    motion::{Ease, Glide},
    onboarding::open_settings,
    settings,
};
use gpui::{AnyElement, Context, Div, FontWeight, Stateful, Transformation, div, prelude::*, px, radians};
use std::time::{Duration, Instant};
use voice_core::onboarding::Permission;

/// The most shown.
const SHOWN: usize = 5;
/// How often it looks at whether it may read the calendar: soon after "Connect" was clicked, and otherwise now and then,
/// as a look can take a frame or more. The window coming forward looks at once.
const LOOK_EVERY: Duration = Duration::from_secs(2);
const LOOK_SELDOM: Duration = Duration::from_secs(30);
/// How long one takes to fold out or in, in milliseconds.
const FOLDS: u64 = 220;
/// How often it reads it.
const READ_EVERY: Duration = Duration::from_secs(5 * 60);

pub(super) struct ComingUp {
    /// Wanted on Home, and `settings::saved()` as of when that was read.
    wanted: bool,
    read_settings: Option<u64>,
    permission: Permission,
    looked: Option<Instant>,
    /// "Connect" was clicked here: a no is answered with where to change it.
    asked: bool,
    /// None until it has been read.
    events: Option<Vec<Event>>,
    /// When it was last read; None to read it now.
    read: Option<Instant>,
    reading: bool,
    /// Minutes since 1970, by the clock: what's over goes, and "in 5 min" counts down.
    now: i64,
    /// Those folded out, or on their way out or in, by when they start and their title.
    folds: Vec<((i64, String), Glide)>,
}

impl ComingUp {
    pub fn new() -> Self {
        Self {
            wanted: false,
            read_settings: None,
            permission: Permission::NotAsked,
            looked: None,
            asked: false,
            events: None,
            read: None,
            reading: false,
            now: calendar::now(),
            folds: Vec::new(),
        }
    }

    /// Whether there's one of this name, in small letters, in the coming week.
    pub fn has(&self, name: &str) -> bool {
        self.events.iter().flatten().any(|event| event.title.trim().to_lowercase() == name)
    }

    /// The coming week's, soonest first, and the minute it is; None while the calendar isn't read here.
    pub fn next(&self) -> Option<(Vec<Event>, i64)> {
        let events = self.events.as_ref().filter(|_| self.wanted && self.permission == Permission::Allowed)?;
        Some((calendar::coming_up(events.clone(), self.now, usize::MAX), self.now))
    }

    /// Whether the next frame looks different.
    pub fn moves(&self) -> bool {
        self.folds.iter().any(|(_, fold)| fold.moves())
    }

    /// Folds this one out and any other in; or in, if it's out.
    fn fold(&mut self, which: (i64, String)) {
        self.folds.retain(|(_, fold)| fold.to() > 0. || fold.moves());
        if !self.folds.iter().any(|(other, _)| *other == which) {
            self.folds.push((which.clone(), Glide::at(0.)));
        }
        for (other, fold) in &mut self.folds {
            let to = if *other == which && fold.to() == 0. { 1. } else { 0. };
            fold.go(to, FOLDS, Ease::InOut);
        }
    }

    /// How far out it is, 0 to 1.
    fn out(&self, event: &Event) -> f32 {
        let this = |(start, title): &(i64, String)| *start == event.start && *title == event.title;
        self.folds.iter().find(|(which, _)| this(which)).map_or(0., |(_, fold)| fold.now())
    }

    /// The window came forward: something may have been changed in the calendar meanwhile.
    pub fn read_soon(&mut self) {
        self.read = None;
        self.looked = None;
    }
}

impl MeetingsWindow {
    /// Called often: looks at the clock, at what's allowed, and at the calendar itself when that's due. Only while a
    /// page that says what's next is shown.
    pub(super) fn look_at_calendar(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.page, Page::Home | Page::ActionItems) {
            return;
        }
        let coming = &mut self.coming_up;
        if coming.read_settings != Some(settings::saved()) {
            coming.read_settings = Some(settings::saved());
            let wanted = settings::load().show_calendar;
            if wanted != coming.wanted {
                coming.wanted = wanted;
                coming.looked = None;
                cx.notify();
            }
        }
        if !coming.wanted {
            return;
        }
        let now = calendar::now();
        if now != coming.now {
            coming.now = now;
            // past midnight "Today" is another day
            self.today = Some(When::from_minutes(now));
            cx.notify();
        }
        let waiting = coming.asked && coming.permission != Permission::Allowed;
        let every = if waiting { LOOK_EVERY } else { LOOK_SELDOM };
        if coming.looked.is_none_or(|at| at.elapsed() >= every) {
            coming.looked = Some(Instant::now());
            let permission = calendar::permission();
            if permission != coming.permission {
                coming.permission = permission;
                coming.events = None;
                coming.read = None;
                cx.notify();
            }
        }
        let due = coming.read.is_none_or(|at| at.elapsed() >= READ_EVERY);
        if coming.permission != Permission::Allowed || coming.reading || !due {
            return;
        }
        coming.reading = true;
        coming.read = Some(Instant::now());
        let reading = cx.background_executor().spawn(async { calendar::read() });
        cx.spawn(async move |this, cx| {
            let events = reading.await;
            // the window may have closed meanwhile
            let _ = this.update(cx, |this, cx| {
                this.coming_up.reading = false;
                // and the calendar may have been turned off
                if this.coming_up.permission == Permission::Allowed {
                    this.coming_up.events = Some(events);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn turn_calendar_down(&mut self, cx: &mut Context<Self>) {
        let mut saved = settings::load();
        saved.show_calendar = false;
        self.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
        self.look_at_calendar(cx);
        cx.notify();
    }

    fn join_call(&mut self, link: &str, cx: &mut Context<Self>) {
        self.problem = calendar::join(link).err().map(|error| format!("Couldn’t open it: {error}"));
        cx.notify();
    }

    /// Whether Home offers to connect the calendar.
    pub(super) fn offers_calendar(&self) -> bool {
        self.coming_up.wanted && self.coming_up.permission == Permission::NotAsked
    }

    /// Nothing while it's turned off here or in System Settings, or not yet read.
    pub(super) fn coming_up(&self, cx: &mut Context<Self>) -> Option<Div> {
        let coming = &self.coming_up;
        if !coming.wanted {
            return None;
        }
        let card = |row| card().p(px(5.)).child(row);
        let shown = match (coming.permission, &coming.events) {
            (Permission::NotAsked, _) => card(self.calendar_offer(cx)),
            (Permission::Allowed, Some(events)) => {
                let next = calendar::coming_up(events.clone(), coming.now, SHOWN);
                match next.split_first() {
                    None => card(nothing_coming()),
                    Some((first, rest)) => {
                        let rest =
                            rest.iter().enumerate().map(|(n, event)| self.later(n, event, cx)).collect::<Vec<_>>();
                        div().flex().flex_col().gap(px(4.)).child(self.next_event(first, cx)).children(rest)
                    }
                }
            }
            (Permission::Blocked, _) if coming.asked => card(turned_off()),
            _ => return None,
        };
        let problem = self.problem_line(false).map(|why| why.px(px(8.)));
        Some(div().flex().flex_col().gap(px(12.)).child(shown).children(problem))
    }

    fn calendar_offer(&self, cx: &mut Context<Self>) -> AnyElement {
        let later = button("calendar-later", "Not now", false)
            .h(px(32.))
            .on_click(cx.listener(|this, _, _, cx| this.turn_calendar_down(cx)));
        let connect = button("calendar-connect", "Connect", true).on_click(cx.listener(|this, _, _, _| {
            this.coming_up.asked = true;
            calendar::ask();
        }));
        let stays = match crate::local_notes::goes_to().is_some() {
            true => "Loudpaper only reads your calendar, and never changes it",
            false => "Loudpaper only reads your calendar. It stays on this Mac",
        };
        line("See your next meetings here", stays)
            .child(div().flex().flex_none().items_center().gap(px(6.)).child(later).child(connect))
            .into_any_element()
    }

    /// The next one, first of all: when, and once it's near, the way into it.
    fn next_event(&self, event: &Event, cx: &mut Context<Self>) -> Div {
        let now = self.coming_up.now;
        let (start, end) = (When::from_minutes(event.start), When::from_minutes(event.end));
        let when = match event.start - now {
            ..=0 => "Now".to_string(),
            1 => "In 1 minute".into(),
            minutes @ ..60 => format!("In {minutes} minutes"),
            _ => match start.short_day(self.today).as_str() {
                "Today" => "Later today".into(),
                day => day.to_string(),
            },
        };
        let mut about = start.clock_until(end);
        if let Some(people) = invited(&event.people) {
            about += &format!(" · {people}");
        }
        let into = self.way_in(event, cx).map(|button| button.h(px(36.)).px(px(14.)));
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(CLAY)).child(when))
            .child(
                div()
                    .truncate()
                    .text_size(px(17.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(event.title.clone()),
            )
            .child(quiet(about).truncate().text_size(px(13.)));
        let row = div().flex().items_center().gap(px(14.)).px(px(18.)).py(px(15.)).child(words).children(into);
        card().child(row).children(self.last_time(event, cx))
    }

    /// What was left from the last meeting like it, in a line: what someone else said they'd do, or what came of it. A
    /// click opens that one.
    fn last_time(&self, event: &Event, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let last = folders::last_like(&self.meetings, &event.title, &event.people)?;
        let theirs = last.next_steps().into_iter().find(|(who, _)| !voice_notes::to_do::is_you(who));
        let left = theirs.map(|(who, what)| format!("{who}: {what}")).or_else(|| last.gist())?;
        let path = last.path.clone();
        let line = still(div().id("last-time"))
            .flex()
            .gap(px(6.))
            .mx(px(18.))
            .py(px(11.))
            .border_t_1()
            .border_color(rgba(LINE))
            .text_size(px(13.))
            .cursor_pointer()
            .hover(|style| style.text_color(rgb(CLAY)))
            .on_click(cx.listener(move |this, _, window, cx| this.show(&path, window, cx)))
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child("Last time"))
            .child(div().flex_1().min_w_0().truncate().child(left));
        Some(line)
    }

    /// Into its call at any time. Near its time, notes of it start too; before that they'd be of an empty room, and are
    /// offered once the call is on.
    fn way_in(&self, event: &Event, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let near = event.is_near(self.coming_up.now);
        let taking = self.going.is_some() || self.starting.is_some();
        let label = match (&event.link, near, taking) {
            (Some(_), true, false) => "Join and take notes",
            (Some(_), ..) => "Join",
            (None, true, false) => "Take notes",
            (None, ..) => return None,
        };
        let event = event.clone();
        Some(button("join", label, near).on_click(cx.listener(move |this, _, _, cx| {
            // else the row it's in would fold in
            cx.stop_propagation();
            if let Some(link) = &event.link {
                this.join_call(link, cx);
            }
            if near {
                this.take_notes_of(event.clone(), cx);
            }
        })))
    }

    /// What a line folds out to, and how high that is: the day and time, where, who, and the way in.
    fn about(&self, event: &Event, cx: &mut Context<Self>) -> (Div, f32) {
        let (start, end) = (When::from_minutes(event.start), When::from_minutes(event.end));
        let mut when = format!("{}, {}", start.short_day(self.today), start.clock_until(end));
        if let Some(place) = event.place() {
            when += &format!(" · {place}");
        }
        let text = |text: String| quiet(text).h(px(18.)).truncate().text_size(px(13.));
        let people = (!event.people.is_empty()).then(|| text(event.people.join(", ")));
        let join = self.way_in(event, cx);
        let copy = event.link.clone().map(|link| {
            let label = if self.has_copied(&link) { "Copied" } else { "Copy link" };
            button("copy-call", label, false).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.copy(&link, link.clone(), cx);
            }))
        });
        let buttons = (join.is_some() || copy.is_some())
            .then(|| div().flex().items_center().gap(px(6.)).h(px(34.)).mt(px(8.)).children(join).children(copy));
        let high = 18. + 12. + if people.is_some() { 21. } else { 0. } + if buttons.is_some() { 42. } else { 0. };
        let about = div()
            .flex()
            .flex_col()
            .pl(px(10. + TIMES + 12.))
            .pr(px(10.))
            .child(text(when))
            .children(people.map(|people| people.mt(px(3.))))
            .children(buttons);
        (about, high)
    }

    /// One after it, in a line. A click folds out more about it, and the way in.
    fn later(&self, n: usize, event: &Event, cx: &mut Context<Self>) -> Stateful<Div> {
        let out = self.coming_up.out(event);
        let which = (event.start, event.title.clone());
        let about = (out > 0.).then(|| {
            let (about, high) = self.about(event, cx);
            div().h(px(high * out)).overflow_hidden().opacity(out).child(about)
        });
        let turned = Transformation::rotate(radians(out * std::f32::consts::PI));
        let arrow = icon(Icon::Down, 12., INK_QUIET).flex_none().with_transformation(turned);
        let mut under = rgba(SOFTER);
        under.a *= out;
        let start = When::from_minutes(event.start);
        let when = match start.short_day(self.today).as_str() {
            "Today" => start.clock(),
            day => day.to_string(),
        };
        // folded out, they're all named below
        let people = invited(&event.people).filter(|_| out < 1.);
        let line = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(10.))
            .py(px(7.))
            .child(quiet(when).flex_none().w(px(TIMES)).text_size(px(13.)))
            .child(div().flex_1().min_w_0().truncate().child(event.title.clone()))
            .children(people.map(|people| {
                quiet(people).flex_none().max_w(px(190.)).truncate().text_size(px(13.)).opacity(1. - out)
            }))
            .child(arrow);
        let row = div().id(("later", n)).rounded(px(12.)).bg(under).cursor_pointer();
        still(row.when(out == 0., |row| row.hover(|style| style.bg(rgba(SOFTER)))))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.coming_up.fold(which.clone());
                cx.notify();
            }))
            .child(line)
            .children(about)
    }
}

/// Who else was invited: "Kim, Sam and Omar". Nobody when the calendar doesn't say.
fn invited(people: &[String]) -> Option<String> {
    let first = |name: &String| name.split_whitespace().next().unwrap_or(name).to_string();
    match people {
        [] => None,
        [one] => Some(one.clone()),
        [some @ .., last] if some.len() < 3 => {
            Some(format!("{} and {}", some.iter().map(first).collect::<Vec<_>>().join(", "), first(last)))
        }
        [one, two, rest @ ..] => Some(format!("{}, {} and {} others", first(one), first(two), rest.len())),
    }
}

fn card() -> Div {
    div().flex().flex_col().bg(rgb(CARD)).border_1().border_color(rgba(LINE)).rounded(px(16.))
}

/// The calendar's sign, what it is, and a quieter line under it.
fn line(what: impl Into<gpui::SharedString>, note: impl Into<gpui::SharedString>) -> Div {
    let sign = div().flex().flex_none().items_center().justify_center().size(px(36.)).rounded(px(8.)).bg(rgba(SOFTER));
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .pl(px(8.))
        .pr(px(10.))
        .py(px(6.))
        .child(sign.child(icon(Icon::Calendar, 16., crate::look::INK_QUIET)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().truncate().child(what.into()))
                .child(quiet(note).text_size(px(13.))),
        )
}

fn turned_off() -> AnyElement {
    let open =
        button("calendar-allow", "Open System Settings", false).on_click(|_, _, _| open_settings(calendar::SETTINGS));
    line("Loudpaper can’t read your calendar", "To see your next meetings here, give it full access")
        .child(open)
        .into_any_element()
}

fn nothing_coming() -> AnyElement {
    let add = icon_button("calendar-account", Icon::Plus, "Add an account", false)
        .on_click(|_, _, _| open_settings(calendar::ACCOUNTS));
    line("Nothing in the next 7 days", "Google or Outlook missing? Add it to this Mac, with Calendars on")
        .child(add)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_folds_out_as_another_folds_in() {
        let event = |start| Event { title: "Call".into(), start, end: start + 30, link: None, people: Vec::new() };
        let mut coming = ComingUp::new();
        let to = |coming: &ComingUp, start| {
            coming.folds.iter().find(|((at, _), _)| *at == start).map_or(0., |(_, fold)| fold.to())
        };
        assert_eq!(coming.out(&event(60)), 0.);
        coming.fold((60, "Call".into()));
        assert_eq!((to(&coming, 60), to(&coming, 90)), (1., 0.));
        coming.fold((90, "Call".into()));
        assert_eq!((to(&coming, 60), to(&coming, 90)), (0., 1.));
        coming.fold((90, "Call".into()));
        assert_eq!((to(&coming, 60), to(&coming, 90)), (0., 0.));
    }

    #[test]
    fn it_says_who_else_is_coming() {
        let people = |names: &[&str]| invited(&names.iter().map(|name| name.to_string()).collect::<Vec<_>>());
        assert_eq!(people(&[]), None);
        assert_eq!(people(&["Riley Chen"]).as_deref(), Some("Riley Chen"));
        assert_eq!(people(&["Kim Park", "Sam Lee", "Omar"]).as_deref(), Some("Kim, Sam and Omar"));
        assert_eq!(people(&["Kim Park", "Sam", "Omar", "Ana", "Dev"]).as_deref(), Some("Kim, Sam and 3 others"));
    }
}
