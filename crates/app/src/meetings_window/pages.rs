// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How the window's pages are drawn.

use super::{
    Awaiting, Dialog, Found, From, LookIn, MeetingsWindow, Menu, Page, Tab, Wish,
    ask::By,
    folders::{self, Suggested},
    notes::{Meeting, Turn},
    parts::{
        COLUMN, Flow, SIDE_WIDTH, at_work, backdrop, bubble, button_with, chip, chip_with, fact, handle, icon_button,
        menu_line, offer, over, plain_button, quiet, raised, rule, sign, still, tip, title, to_come, warning,
        with_bold, with_mark, working, written,
    },
    say::MicBox,
    weave, wish,
};
use crate::{
    context_menu::{self, Choice, choice},
    scroll_bar::scroll_bar,
};
use crate::{
    dictations::Dictation,
    look::{
        CARD, CHOSEN, CLAY, EDGE, FAINT, FIELD, FONT, HAIRLINE, INK, INK_BODY, INK_QUIET, Icon, LINE, LINE_POINTED,
        Logo, NO_PAGE, PAGE, Press, RED, SIDE, SOFT, SOFTER, Shade, TYPING, VOICE, YOURS, app_icon, bars, button, icon,
        key, lifted, logo, quiet_button, red_button, rgb, rgba,
    },
    meeting, meeting_bar, mic_list,
    motion::{self, Glide},
    preferences::{self, SETTINGS},
    shortcut,
};
use gpui::{
    AnyElement, Context, Div, Focusable, FontWeight, MouseButton, MouseDownEvent, NavigationDirection, SharedString,
    Stateful, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px,
};
use std::{path::Path, time::Instant};
use voice_core::{
    Millis,
    calls::CallPlace,
    transcript::{Track, clock},
};

/// What was said beside your own notes, during a call.
const LIVE_WIDTH: f32 = 320.;
/// Narrower than this, the page has no room for both.
const ROOM_FOR_LIVE: f32 = 620.;
/// Narrower than this, a meeting's link is copied by a sign without words, so its title has room beside it.
const ROOM_FOR_LABELS: f32 = 760.;
/// The latest turns shown during a call: all of them are there once it's over.
const LIVE_TURNS: usize = 120;
/// The answers beside a page.
const ASK_WIDTH: f32 = 340.;
/// How far a page moves as it comes, how far up the notes do when a meeting ends, and how far down the search.
const PANEL_SLIDES: f32 = 8.;
const NOTES_RISE: f32 = 10.;
const SEARCH_DROPS: f32 = 8.;
/// How long what a page waits for takes to show, and what comes with a summary.
const STATE_COMES: u64 = 160;
const DONE_COMES: u64 = 200;
/// The tabs are the second thing on a meeting's page, after its title; and how high they are until they've been drawn.
const TABS_AT: usize = 1;
const TABS_HIGH: f32 = 36.;
/// The room for a time, or a day, at the start of a row.
pub(super) const TIMES: f32 = 66.;
/// In a folder the day has its date too.
const DAYS: f32 = 84.;
/// Narrower than this, a meeting's folder isn't beside it.
const ROOMY: f32 = 620.;
/// The line round the field that opens the search, and the chosen tab.
const FIELD_EDGE: Shade = Shade(0x3d3d3a99, 0xffffff59);
const TAB: Shade = Shade(0xffffff, 0x3d3d3a);
/// How high each bar of the sound meter goes with a loud voice.
const TALLEST: [f32; 4] = [9., 14., 16., 11.];

type Cx<'a> = Context<'a, MeetingsWindow>;

impl Render for MeetingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.height = window.viewport_size().height.into();
        self.keep_keys(window, cx);
        self.about_to_ask = self.question.read(cx).focus_handle(cx).is_focused(window);
        if self.flows() {
            // scrolled meanwhile: all of it at once
            self.all_there |= self.scroll.offset() != self.flows_from;
        }
        // what has folded away is let go of in the same frame, for what comes in its place
        self.to_do.sweep();
        let arriving = self.flows();
        let done = self.written_at.is_some_and(|since| motion::is_on(since, DONE_COMES));
        let coming = self.awaiting.is_some_and(|(_, since)| motion::is_on(since, STATE_COMES));
        if [self.page_shown, self.asking_shown, self.search_shown].iter().any(Glide::moves)
            || self.coming_up.moves()
            || self.to_do.moves()
            || self.action_items_move()
            || self.mic.is_some()
            || arriving
            || done
            || coming
        {
            window.request_animation_frame();
        }
        let in_settings = matches!(self.page, Page::Settings | Page::AiApps);
        // Tab stays in what's open over the page
        crate::look::behind(self.dialog.is_some() || self.searching.is_some() || self.menu.is_some());
        let folded = self.folded && !in_settings;
        let wide = f32::from(window.viewport_size().width) - if folded { 0. } else { SIDE_WIDTH };
        // beside the page, or over it where there's no room for both
        let asks = self.asking && matches!(self.page, Page::Meeting(_) | Page::Folder(_)) && !self.is_live();
        let beside = wide - ASK_WIDTH >= ROOM_FOR_LIVE;
        let asking = asks.then(|| self.ask_panel(beside, cx));
        let page_wide = if asks && beside { wide - ASK_WIDTH } else { wide };
        let page = match &self.page {
            Page::Home => self.home(page_wide, cx),
            Page::Folder(name) => self.folder(name, page_wide, cx),
            Page::Ask => self.ask_page(wide, cx),
            Page::Meeting(_) if self.is_live() => self.live_page(page_wide, cx),
            Page::Meeting(_) => self.meeting_page(page_wide, cx),
            Page::ActionItems => self.action_items_page(page_wide, cx),
            Page::Dictation => self.dictation_page(cx),
            Page::Trash => self.trash_page(cx),
            Page::AiApps => self.ai_page(cx),
            Page::Settings => div().size_full().child(self.settings.clone()),
        };
        let side = match self.page {
            // it draws its own
            Page::Settings => None,
            Page::AiApps => Some(self.settings.update(cx, |settings, cx| settings.side(true, cx))),
            _ => (!folded).then(|| self.side(cx)),
        };
        let left = 1. - self.page_shown.now();
        let page = div().relative().flex_1().min_w_0().h_full().flex().flex_col().child(page);
        let page = match self.page_from {
            _ if left == 0. || self.page == Page::Settings => page,
            From::Nowhere => page.opacity(1. - left),
            From::Below => page.opacity(1. - left).top(px(left * NOTES_RISE)),
        };
        let menu = self.menu.map(|_| {
            backdrop(
                "close-menu",
                false,
                cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    cx.notify();
                }),
            )
        });
        // closed, it's still there for the moment it takes to fade
        crate::look::behind(self.dialog.is_some());
        let search = (self.searching.is_some() || self.search_shown.now() > 0.).then(|| self.search_box(cx));
        crate::look::behind(false);
        let dialog = self.dialog.clone().map(|dialog| self.dialog_box(&dialog, cx));
        self.with_actions(div().id("window"), cx)
            .key_context("Meetings")
            // the button at the side of a mouse
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    if this.dialog.is_none() && this.can_go_back() {
                        this.go_back(window, cx);
                    }
                }),
            )
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            // whatever they do, they needn't wait for a summary to flow in
            .capture_key_down(cx.listener(|this, _, _, _| this.all_there = true))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.all_there = true))
            .relative()
            .size_full()
            .flex()
            .bg(rgb(PAGE))
            .font_family(FONT)
            .text_color(rgb(INK))
            .text_size(px(14.))
            .line_height(px(18.))
            .children(side)
            .child(page)
            .children(asking)
            .children(menu)
            .children(search.into_iter().flatten())
            .children(dialog.into_iter().flatten())
    }
}

pub(super) fn column() -> Div {
    div().w_full().max_w(px(COLUMN)).mx_auto().flex().flex_col()
}

/// A key to press, beside what it does.
fn small_key(label: &'static str) -> Div {
    key(label).px(px(6.)).py(px(0.)).rounded(px(5.)).text_size(px(11.)).line_height(px(17.))
}

/// A folder's colour, before its name.
fn dot(colour: u32) -> Div {
    div().flex_none().size(px(8.)).rounded(px(3.)).bg(rgb(colour))
}

/// Whether a list says a summary is being written for it, with a light.
pub(super) fn is_being_written(meeting: &Meeting) -> bool {
    meeting.gist().is_none() && crate::local_notes::is_writing(&meeting.path)
}

/// "Clients / Acme"
fn spoken(folder: &str) -> String {
    folder.replace('/', " / ")
}

const STAYS: &str = if cfg!(windows) { "Everything stays on this PC" } else { "Everything stays on this Mac" };

/// The logo of the app a call was in, on a small tile; a page where it isn't known.
fn place_tile(place: Option<CallPlace>) -> Div {
    let sign = match place {
        Some(place) => {
            Logo::of(place).map_or_else(|| icon(Icon::Globe, 16., INK_QUIET).into_any_element(), |it| logo(it, 18.))
        }
        None => icon(Icon::Doc, 16., INK_QUIET).into_any_element(),
    };
    div().flex().flex_none().items_center().justify_center().size(px(32.)).rounded(px(9.)).bg(rgba(SOFTER)).child(sign)
}

impl MeetingsWindow {
    fn side(&self, cx: &mut Cx) -> Div {
        // what an AI app or Gemini reads goes to its maker
        let elsewhere = self.ai.any() || crate::local_notes::goes_to().is_some() || crate::own_ai::chosen();
        let kept = match elsewhere {
            true if cfg!(windows) => "Kept on this PC",
            true => "Kept on this Mac",
            false => STAYS,
        };
        // in a meeting, where it was opened from; the one going on has a line of its own
        let here = match &self.page {
            Page::Meeting(path) => (!self.is_listening(path)).then_some(&self.back),
            page => Some(page),
        };
        let line = |id: SharedString, sign: AnyElement, label: String, on: bool, trail: Option<String>| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(8.))
                .rounded(px(8.))
                .press()
                .aria_label(label.clone())
                .when(on, |d| d.bg(rgba(CHOSEN)).font_weight(FontWeight::SEMIBOLD))
                .when(!on, |d| d.hover(|style| style.bg(rgba(SOFTER))))
                .child(sign)
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(trail.map(|trail| quiet(trail).text_size(px(12.)).when(on, |d| d.text_color(rgb(INK_BODY)))))
        };
        let page = |id: &'static str, shape: Icon, label: &str, to: Page, cx: &mut Cx| {
            let left = self.to_dos_left();
            let trail = (to == Page::ActionItems && left > 0).then(|| left.to_string());
            let on = here == Some(&to);
            line(
                id.into(),
                icon(shape, 16., if on { CLAY } else { INK_QUIET }).into_any_element(),
                label.into(),
                on,
                trail,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.go(to.clone(), window, cx)))
        };
        let folders: Vec<_> = self
            .folders
            .iter()
            .map(|folder| {
                let count = self.meetings.iter().filter(|m| folders::holds(&folder.name, m.folder.as_deref())).count();
                let dot = dot(folder.colour).mx(px(4.));
                let to = Page::Folder(folder.name.clone());
                let id = format!("folder {}", folder.name).into();
                let name = folder.name.clone();
                line(id, dot.into_any_element(), spoken(&folder.name), here == Some(&to), Some(count.to_string()))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| this.offer_folder(&name, window, cx)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.go(to.clone(), window, cx)))
            })
            .collect();
        let search = div()
            .id("search")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .h(px(34.))
            .mx(px(10.))
            .pl(px(11.))
            .pr(px(7.))
            .rounded(px(10.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(FIELD_EDGE))
            .press()
            .aria_label("Search meetings and settings")
            .cursor_text()
            .hover(|style| style.border_color(rgb(INK_QUIET)))
            .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)))
            .child(icon(Icon::Search, 15., INK))
            .child(quiet("Search").flex_1().min_w_0().truncate())
            .child(small_key(if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" }).text_color(rgb(INK_BODY)));
        let settings = line(
            "settings".into(),
            icon(Icon::Gear, 16., INK_QUIET).into_any_element(),
            "Settings".into(),
            false,
            None,
        )
        .on_click(cx.listener(|this, _, window, cx| this.show_settings(preferences::Page::General, window, cx)));
        div()
            .w(px(SIDE_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(SIDE))
            .border_r_1()
            .border_color(rgba(HAIRLINE))
            .child(handle(div()).px(px(12.)).justify_end().child(self.fold_button("fold", cx)))
            .when(crate::MEETINGS, |d| d.child(search))
            .children(self.live_line(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(1.))
                    .px(px(10.))
                    .pt(px(12.))
                    .pb(px(16.))
                    .when(crate::MEETINGS, |d| {
                        d.child(page("home", Icon::Home, "Home", Page::Home, cx))
                            .child(page("ask-page", Icon::Chat, "Ask", Page::Ask, cx))
                            .child(page("action-items", Icon::Task, "Action items", Page::ActionItems, cx))
                    })
                    .child(page("dictation", Icon::Mic, "Dictation", Page::Dictation, cx)),
            )
            .when(crate::MEETINGS, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .pl(px(18.))
                        .pr(px(12.))
                        .pb(px(4.))
                        .child(quiet("Folders").text_size(px(12.)).font_weight(FontWeight::MEDIUM))
                        .child(
                            quiet_button("new-folder", Icon::Plus, 24.)
                                .when(self.dialog.is_none(), |d| d.tooltip(tip("New folder")))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.ask_first(Dialog::NewFolder(None), window, cx)
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id("folders")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px(px(10.))
                    .pb(px(8.))
                    .children(folders),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(1.))
                    .mx(px(10.))
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(rgba(HAIRLINE))
                    .when(crate::MEETINGS, |d| d.child(page("trash", Icon::Trash, "Trash", Page::Trash, cx)))
                    .child(settings),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .px(px(18.))
                    .py(px(12.))
                    .child(icon(Icon::Lock, 12., INK_QUIET))
                    .child(quiet(kept).text_size(px(12.))),
            )
    }

    /// The meeting going on, in the side of every page.
    fn live_line(&self, cx: &mut Cx) -> Option<Stateful<Div>> {
        let (file, now) = self.going.as_ref()?;
        let title = self.meeting_in(file).map_or("Meeting".into(), Meeting::title);
        let doing = match now.doing {
            meeting_bar::Doing::Listening => format!("Taking notes · {}", clock(now.elapsed)),
            meeting_bar::Doing::Finishing => "Finishing…".into(),
        };
        let file = file.clone();
        Some(
            div()
                .id("live-line")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(9.))
                .h(px(46.))
                .mx(px(10.))
                .mt(px(12.))
                .px(px(9.))
                .rounded(px(10.))
                .bg(rgba(YOURS))
                .border_1()
                .border_color(rgb(TYPING))
                .press()
                .on_click(cx.listener(move |this, _, window, cx| this.show(&file, window, cx)))
                .child(bars([6., 11., 14., 8.].map(|height| (height, rgb(TYPING)))))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().line_height(px(17.)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(px(12.)).line_height(px(15.)).text_color(rgb(INK_BODY)).child(doing)),
                ),
        )
    }

    fn fold_button(&self, id: &'static str, cx: &mut Cx) -> Stateful<Div> {
        let what = if self.folded { "Show the side" } else { "Hide the side" };
        still(sign(id, Icon::Side, 28., what)).on_click(cx.listener(|this, _, _, cx| this.fold(cx)))
    }

    /// The bar at the top of a page, with what's on its right.
    pub(super) fn top(&self, right: Vec<AnyElement>, cx: &mut Cx) -> Div {
        let back = match self.page {
            Page::Meeting(_) => Some(self.page_name(&self.back)),
            Page::Ask if self.open_chat().is_some() => Some("All chats".into()),
            _ => None,
        };
        let back = back.map(|name| {
            still(button_with("back", icon(Icon::Left, 14., INK_BODY).into_any_element(), name))
                .pl(px(8.))
                .max_w(px(260.))
                .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)))
        });
        let folded = self.folded && self.page != Page::AiApps;
        // clear of the window's own three buttons
        let unfold = folded.then(|| self.fold_button("unfold", cx).ml(px(72.)));
        // the side has it while it's there
        let elsewhere = !matches!(&self.page, Page::Meeting(path) if meeting::recording(path));
        let live = self.going.as_ref().filter(|_| folded && elsewhere).map(|(file, _)| {
            let file = file.clone();
            still(button("open-live", "Open live notes", true))
                .on_click(cx.listener(move |this, _, window, cx| this.show(&file, window, cx)))
        });
        handle(div())
            .gap(px(6.))
            .pl(px(12.))
            .pr(px(12.))
            .children(unfold)
            .children(back)
            .child(div().flex_1().min_w_0().flex().justify_center().children(self.name_on_top(cx)))
            .children(live)
            .children(right)
    }

    /// The title and tabs of a meeting's page have scrolled up past its top.
    pub(super) fn is_past_tabs(&self) -> bool {
        let tabs = self.scroll.bounds_for_item(TABS_AT);
        matches!(self.page, Page::Meeting(_))
            && !self.is_live()
            && tabs.is_some_and(|tabs| tabs.top() + self.scroll.offset().y < self.scroll.bounds().top())
    }

    /// Where the page begins under its tabs, if they're at the top; else its very beginning.
    pub(super) fn under_tabs(&self) -> gpui::Point<gpui::Pixels> {
        let tabs = self.scroll.bounds_for_item(TABS_AT).filter(|_| self.is_past_tabs());
        // a touch further, so they stay there
        point(px(0.), tabs.map_or(px(0.), |tabs| self.scroll.bounds().top() - tabs.top() - px(1.)))
    }

    /// Which meeting this is, in the bar at the top once its title has scrolled away. A click goes back up to it.
    fn name_on_top(&self, cx: &mut Cx) -> Option<Stateful<Div>> {
        let name = self.shown().filter(|_| self.is_past_tabs())?.title();
        let name = div()
            .id("name-on-top")
            .min_w_0()
            .px(px(8.))
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .press()
            .on_click(cx.listener(|this, _, _, cx| {
                this.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }))
            .child(name);
        Some(still(name))
    }

    /// What starts notes, unless some are being taken.
    fn start_button(&self, cx: &mut Cx) -> Option<AnyElement> {
        if self.going.is_some() {
            return None;
        }
        let starting = self.starting.is_some();
        let label = if starting { "Starting…" } else { "Take notes now" };
        let start = still(icon_button("start", Icon::Plus, label, false))
            .h(px(32.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .when(starting, |d| d.opacity(0.6))
            .on_click(cx.listener(|this, _, _, cx| this.start_notes(cx)));
        Some(start.into_any_element())
    }

    /// A page that scrolls, with room under it for the Ask field.
    pub(super) fn scrolls(&self, id: &'static str, body: Div) -> Stateful<Div> {
        div()
            .id(id)
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(24.))
            .pt(px(12.))
            .child(body.pb(px(150.)))
            .child(scroll_bar("page-bar", &self.scroll))
    }

    /// Why something didn't happen: in the box in the middle while there's one, else on the page.
    pub(super) fn problem_line(&self, boxed: bool) -> Option<Div> {
        self.problem
            .clone()
            .filter(|_| boxed == self.dialog.is_some())
            .map(|why| div().text_size(px(13.)).text_color(rgb(RED)).child(why))
    }

    /// A meeting in a list: `when` it was, what came of it, and at its right `trail`.
    fn row(&self, meeting: &Meeting, when: String, trail: Option<AnyElement>, cx: &mut Cx) -> AnyElement {
        let path = meeting.path.clone();
        let nothing = meeting.notes.turns.is_empty() && meeting.notes.before.is_empty();
        let writes = is_being_written(meeting);
        let what: String = if self.is_listening(&path) {
            "Taking notes…".into()
        } else if meeting::recording(&path) {
            "Reading the last sentences…".into()
        } else if let Some(gist) = meeting.gist() {
            gist
        } else if crate::local_notes::is_writing(&path) {
            "Writing the summary…".into()
        } else if nothing {
            "Nothing was said".into()
        } else {
            "No summary yet".into()
        };
        let wide = if matches!(self.page, Page::Folder(_)) { DAYS } else { TIMES };
        let (name, people, about) = meeting.listed();
        let summed = meeting.gist().is_some();
        // what's being done to it, or what it was about
        let what = about.filter(|_| summed).unwrap_or(what);
        let what = match people.filter(|_| !writes) {
            Some(people) => format!("{people} · {what}"),
            None => what,
        };
        let asks = (!writes && meeting.notes.unknown().is_some()).then(|| {
            let path = meeting.path.clone();
            div()
                .flex()
                .flex_none()
                .gap(px(7.))
                .text_size(px(13.))
                .child(
                    div()
                        .id(SharedString::from(format!("who {}", path.display())))
                        .press()
                        .text_color(rgb(CLAY))
                        .hover(|style| style.underline())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.who_was_it(&path, window, cx);
                        }))
                        .child("Who was this?"),
                )
                .child(quiet("·"))
        });
        let offered = meeting.path.clone();
        let ran = (!writes && !meeting.notes.turns.is_empty() && meeting.notes.length().is_some())
            .then(|| quiet(meeting.length()).flex_none().text_size(px(13.)));
        div()
            .id(SharedString::from(meeting.path.to_string_lossy().into_owned()))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(12.))
            .press()
            .hover(|style| style.bg(rgba(SOFTER)))
            .aria_label(format!("{name}, {when}"))
            .on_click(cx.listener(move |this, _, window, cx| this.show(&path, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| this.offer_meeting(&offered, window, cx)),
            )
            .child(quiet(when).flex_none().w(px(wide)).text_size(px(13.)))
            .child(place_tile(meeting.notes.place))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .children(writes.then(|| at_work(motion::beat(self.made))))
                            .children(asks)
                            .child(quiet(what).min_w_0().text_size(px(13.)).truncate()),
                    ),
            )
            .children(trail)
            .children(ran)
            .into_any_element()
    }

    /// What can be done with a meeting without opening it.
    fn offer_meeting(&self, path: &Path, window: &mut Window, cx: &mut Cx) {
        cx.stop_propagation();
        let Some(meeting) = self.meeting_in(path) else { return };
        let to = |name: String, folder: Option<String>| {
            let path = path.to_path_buf();
            choice(name, move |this: &mut Self, window, cx| this.put(&path, folder, window, cx))
        };
        let others = self.folders.iter().filter(|folder| meeting.folder.as_ref() != Some(&folder.name));
        let mut folders: Vec<_> = others.map(|it| to(spoken(&it.name), Some(it.name.clone()))).collect();
        if meeting.folder.is_some() {
            folders.push(to("No Folder".into(), None));
        }
        if !folders.is_empty() {
            folders.push(Choice::Rule);
        }
        let (open, link, made, shown, gone) = [(); 5].map(|()| path.to_path_buf()).into();
        folders.push(choice("New Folder…", move |this: &mut Self, window, cx| {
            this.ask_first(Dialog::NewFolder(Some(made)), window, cx);
        }));
        let choices = vec![
            choice("Open", move |this: &mut Self, window, cx| this.show(&open, window, cx)),
            choice("Copy Link", move |this: &mut Self, _, cx| {
                let link = voice_notes::meeting::link(&this.root, &link);
                this.copy("link", link, cx);
            }),
            choice(if cfg!(windows) { "Show in File Explorer" } else { "Show in Finder" }, move |_, _, cx| {
                cx.reveal_path(&shown)
            }),
            Choice::Rule,
            Choice::More("Move to Folder".into(), folders),
            Choice::Rule,
            choice("Move to Trash…", move |this: &mut Self, window, cx| {
                this.ask_first(Dialog::Delete(gone), window, cx);
            }),
        ];
        context_menu::open(choices, window, cx);
    }

    /// What can be done with a folder in the side.
    fn offer_folder(&self, name: &str, window: &mut Window, cx: &mut Cx) {
        cx.stop_propagation();
        let (open, renamed, removed) = [(); 3].map(|()| name.to_string()).into();
        let empty = !self.meetings.iter().any(|m| folders::holds(name, m.folder.as_deref()));
        let choices = vec![
            choice("Open", move |this: &mut Self, window, cx| this.go(Page::Folder(open), window, cx)),
            choice("Rename…", move |this: &mut Self, window, cx| {
                this.ask_first(Dialog::RenameFolder(renamed), window, cx);
            }),
            match empty {
                true => choice("Remove Folder", move |this: &mut Self, window, cx| {
                    this.remove_folder(&removed, window, cx);
                }),
                false => Choice::Grey("Remove Folder".into()),
            },
            Choice::Rule,
            choice("New Folder…", |this: &mut Self, window, cx| {
                this.ask_first(Dialog::NewFolder(None), window, cx);
            }),
        ];
        context_menu::open(choices, window, cx);
    }

    /// The apps the calls were in, to see only one's.
    fn places(&self, cx: &mut Cx) -> Option<Div> {
        let has = |place| self.meetings.iter().any(|meeting| meeting.notes.place == Some(place));
        let there: Vec<CallPlace> = CallPlace::ALL.into_iter().filter(|place| has(*place)).collect();
        let one = |place: Option<CallPlace>| {
            let on = self.only == place;
            let sign = place.and_then(Logo::of).map(|sign| logo(sign, 15.));
            div()
                .id(place.map_or("all-calls", CallPlace::name))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(7.))
                .h(px(30.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .press()
                .aria_label(place.map_or("All", CallPlace::name))
                .when(on, |d| d.bg(rgb(INK)).border_color(rgb(INK)).text_color(rgb(PAGE)))
                .when(!on, |d| {
                    d.border_color(rgba(LINE)).text_color(rgb(INK_BODY)).hover(|style| style.bg(rgba(SOFTER)))
                })
                .children(sign)
                .child(place.map_or("All", CallPlace::name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.only = place;
                    cx.notify();
                }))
        };
        let all = [None].into_iter().chain(there.iter().copied().map(Some));
        (!there.is_empty()).then(|| div().flex().flex_wrap().gap(px(6.)).px(px(8.)).children(all.map(one)))
    }

    /// The folder a meeting is in, at the end of its row.
    fn folder_trail(&self, folder: &str) -> AnyElement {
        let colour = self.folders.iter().find(|known| known.name == folder).map(|known| known.colour);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .max_w(px(150.))
            .children(colour.map(dot))
            .child(quiet(spoken(folder)).min_w_0().truncate().text_size(px(13.)))
            .into_any_element()
    }

    /// Meetings under a heading for each day, week or month they were in.
    fn groups(&self, inside: &str, weeks: bool, wide: f32, cx: &mut Cx) -> Vec<Div> {
        let mut groups: Vec<(String, Vec<AnyElement>)> = Vec::new();
        // the last call in it may have gone to the Trash
        let has = |place| self.meetings.iter().any(|meeting| meeting.notes.place == Some(place));
        let only = self.only.filter(|place| !weeks && has(*place));
        for meeting in &self.meetings {
            let going = self.is_listening(&meeting.path);
            if (!inside.is_empty() && !folders::holds(inside, meeting.folder.as_deref())) || (going && !weeks) {
                continue;
            }
            if only.is_some() && meeting.notes.place != only {
                continue;
            }
            let at = meeting.at();
            let (group, when, trail) = if weeks {
                (at.week_name(self.today), at.short_day(self.today), None)
            } else {
                let day = at.day_name(self.today);
                let day = if day == "Today" { "Earlier today".into() } else { day };
                let folder = meeting.folder.as_deref().filter(|_| wide >= ROOMY);
                (day, at.clock(), folder.map(|folder| self.folder_trail(folder)))
            };
            let row = self.row(meeting, when, trail, cx);
            match groups.last_mut() {
                Some((name, rows)) if *name == group => rows.push(row),
                _ => groups.push((group, vec![row])),
            }
        }
        let shown = |(name, rows): (String, Vec<AnyElement>)| {
            let heading = div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(INK_BODY))
                .px(px(10.))
                .pb(px(6.))
                .child(name);
            div().flex().flex_col().gap(px(2.)).child(heading).children(rows)
        };
        groups.into_iter().map(shown).collect()
    }

    fn home(&self, wide: f32, cx: &mut Cx) -> Div {
        if self.meetings.is_empty() {
            let card = self.news_card(cx).map(|card| div().px(px(24.)).pt(px(12.)).child(column().child(card)));
            let top = self.top(Vec::new(), cx);
            return div().size_full().flex().flex_col().child(top).children(card).child(self.first_time(cx));
        }
        let top = self.top(self.start_button(cx).into_iter().collect(), cx);
        let date = self.today.map(|today| quiet(today.date()));
        let head = div().px(px(8.)).flex().items_baseline().gap(px(10.)).child(title("Today", 30.)).children(date);
        let body = column()
            .gap(px(24.))
            .child(head)
            // one at a time: the models still coming, a new version, a Gemini key, then AI apps, which also wait for the calendar's offer
            .children(self.news_card(cx).or_else(|| if self.offers_calendar() { None } else { self.ai_card(cx) }))
            .children(self.coming_up(cx))
            .child(self.to_dos(cx))
            .children(self.places(cx))
            .children(self.groups("", false, wide, cx));
        let mut asks = vec!["What did I agree to do?".to_string(), "Sum up this week".to_string()];
        let named = self.meetings.iter().find_map(|m| m.notes.others().0.first().map(|name| name.to_string()));
        asks.extend(named.map(|name| format!("What did {name} say?")));
        div().size_full().flex().flex_col().child(top).child(self.scrolls("home-page", body)).child(self.ask_bar(
            "Ask about your meetings",
            asks,
            None,
            wide,
            cx,
        ))
    }

    /// What's most pressing at the top of Home, one at a time: a new version before a download that can't be had, which
    /// it may put right; else the models still coming first.
    fn news_card(&self, cx: &mut Cx) -> Option<Div> {
        if self.fetching.failures.is_empty() {
            return self.fetch_card(cx).or_else(|| self.update_card(cx)).or_else(|| self.gemini_card(cx));
        }
        self.update_card(cx).or_else(|| self.fetch_card(cx)).or_else(|| self.gemini_card(cx))
    }

    fn first_time(&self, cx: &mut Cx) -> Div {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .px(px(24.))
            .pb(px(60.))
            .child(app_icon(56.))
            .child(title("Your meeting notes will appear here", 24.).text_center())
            .child(
                quiet("Join a call in Google Meet, Slack or WhatsApp, and Loudpaper offers to take notes.")
                    .max_w(px(360.))
                    .text_center()
                    .line_height(px(20.)),
            )
            .child(
                div().mt(px(6.)).child(
                    icon_button("first-start", Icon::Plus, "Take notes now", true)
                        .on_click(cx.listener(|this, _, _, cx| this.start_notes(cx))),
                ),
            )
            .child(
                quiet(format!("To type by voice in any app, hold {} and talk.", shortcut::name()))
                    .mt(px(14.))
                    .text_center()
                    .line_height(px(20.)),
            )
    }

    fn folder(&self, name: &str, wide: f32, cx: &mut Cx) -> Div {
        let groups = self.groups(name, true, wide, cx);
        let empty = groups.is_empty();
        let more = (self.menu == Some(Menu::More)).then(|| {
            let (renamed, removed) = (name.to_string(), name.to_string());
            let rename = menu_line("rename-folder", Icon::Pen, "Rename", false).on_click(cx.listener(
                move |this, _, window, cx| this.ask_first(Dialog::RenameFolder(renamed.clone()), window, cx),
            ));
            let remove = if empty {
                menu_line("remove-folder", Icon::Trash, "Remove folder", true)
                    .on_click(cx.listener(move |this, _, window, cx| this.remove_folder(&removed, window, cx)))
                    .into_any_element()
            } else {
                quiet("It can be removed once its meetings are moved out.")
                    .text_size(px(12.))
                    .px(px(10.))
                    .py(px(6.))
                    .into_any_element()
            };
            over(
                div()
                    .absolute()
                    .top(px(34.))
                    .right_0()
                    .child(raised(14.).w(px(220.)).p(px(5.)).child(rename).child(rule()).child(remove)),
            )
        });
        let dots = still(quiet_button("folder-more", Icon::More, 28.))
            .when(self.menu != Some(Menu::More), |d| d.tooltip(tip("More")))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::More, cx)));
        let dots = div().relative().child(dots).children(more).into_any_element();
        let body = column()
            .gap(px(26.))
            .child(
                div()
                    .px(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(title(spoken(name), 24.))
                    .children(self.problem_line(false)),
            )
            .children(groups)
            .when(empty, |d| {
                d.child(
                    quiet("Nothing in here yet. Open a meeting and click “Add to a folder” under its title.")
                        .px(px(8.))
                        .line_height(px(20.)),
                )
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top([dots].into_iter().chain(self.start_button(cx)).collect(), cx))
            .child(self.scrolls("folder-page", body))
            // asking, it's at the bottom of the panel beside
            .when(!empty && !self.asking, |d| {
                d.child(self.ask_bar("Ask about this folder", Vec::new(), None, wide, cx))
            })
    }

    /// A question to click instead of typing one.
    pub(super) fn asks(&self, n: usize, ask: String, cx: &mut Cx) -> Stateful<Div> {
        let asked = ask.clone();
        self.suggestion(n, ask).on_click(cx.listener(move |this, _, window, cx| this.ask(&asked, window, cx)))
    }

    pub(super) fn suggestion(&self, n: usize, ask: String) -> Stateful<Div> {
        div()
            .id(("ask", n))
            .flex()
            .items_center()
            .h(px(28.))
            .max_w(px(230.))
            .px(px(12.))
            .rounded_full()
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .text_size(px(13.))
            .text_color(rgb(INK_BODY))
            .press()
            .hover(|style| style.border_color(rgba(LINE_POINTED)))
            .child(div().truncate().child(ask))
    }

    /// The Ask field, floating at the bottom of a page. While it's chosen and empty there are questions to click over
    /// it; else `above`, if there's something else to float there.
    fn ask_bar(
        &self,
        placeholder: &'static str,
        asks: Vec<String>,
        above: Option<AnyElement>,
        wide: f32,
        cx: &mut Cx,
    ) -> Div {
        let room = (wide - 48.).max(200.);
        let empty = self.question.read(cx).text().is_empty() && self.mic.is_none();
        let asks = (self.about_to_ask && empty && !asks.is_empty() && room >= 540.).then(|| {
            let asks = asks.into_iter().enumerate().map(|(n, ask)| self.asks(n, ask, cx));
            div().block_mouse_except_scroll().flex().justify_center().gap(px(6.)).children(asks.collect::<Vec<_>>())
        });
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .pt(px(36.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .child(
                div().absolute().left_0().right_0().bottom_0().h(px(if asks.is_some() { 138. } else { 104. })).bg(
                    linear_gradient(180., linear_color_stop(rgba(NO_PAGE), 0.), linear_color_stop(rgb(PAGE), 0.35)),
                ),
            )
            .children(asks)
            .children(above.map(|above| div().relative().flex().justify_center().w(px(room.min(COLUMN))).child(above)))
            .child(div().flex().w(px(room.min(COLUMN))).child(self.ask_field(placeholder, room >= 420., cx)))
    }

    fn ask_field(&self, placeholder: &'static str, key: bool, cx: &mut Cx) -> Div {
        self.question.update(cx, |field, _| field.set_placeholder(placeholder));
        let hears = self.listens_in(MicBox::Question);
        // beside its words, which may be some lines
        let beside = |part: Div| part.flex().flex_none().items_center().h(px(28.));
        let shortcut = (key && !hears).then(|| {
            beside(div())
                .child(small_key(if cfg!(target_os = "macos") { "⌘J" } else { "Ctrl+J" }).text_color(rgb(INK_BODY)))
        });
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_end()
            .gap(px(8.))
            .py(px(7.))
            .pl(px(16.))
            .pr(px(8.))
            .rounded(px(22.))
            .bg(rgb(FIELD))
            .border_1()
            .border_color(if hears { rgb(VOICE) } else { rgb(EDGE) })
            .shadow(lifted(4., 12., 0x0000001a))
            .capture_key_down(cx.listener(Self::question_first))
            .on_key_down(cx.listener(Self::question_key))
            // it floats over the page: a click here isn't for the meeting underneath
            .block_mouse_except_scroll()
            .cursor_text()
            // anywhere in it
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_question(window, cx);
                    // or the click gives the keys to the page
                    window.prevent_default();
                    this.show_answers(cx);
                }),
            )
            .child(beside(div()).child(self.asks_whom(cx)))
            .child(div().flex().flex_1().min_w_0().when(!hears, |d| d.py(px(5.))).child(self.question_words("", cx)))
            .children(shortcut)
            .child(self.mic_in(MicBox::Question, cx).mr(px(-4.)))
            .child(self.send_button(28., cx))
    }

    /// Before the question: who answers it, to change, where there's a choice.
    fn asks_whom(&self, cx: &mut Cx) -> AnyElement {
        if let Some(who) = self.who_button(self.who_there(), self.by(), true, true, cx) {
            return who;
        }
        match self.by() {
            by @ By::Own(ai) => {
                let sign = div().id("asks-whom").child(by.sign(15.));
                let says = match ai {
                    voice_core::settings::OwnAi::Claude => {
                        "Your Claude answers: the question and what it reads go to Anthropic"
                    }
                    voice_core::settings::OwnAi::Codex => {
                        "Your Codex answers: the question and what it reads go to OpenAI"
                    }
                };
                sign.tooltip(tip(says)).into_any_element()
            }
            _ => icon(Icon::Chat, 15., CLAY).into_any_element(),
        }
    }

    /// Questions about a meeting to click instead of typing one.
    fn meeting_asks(meeting: &Meeting) -> Vec<String> {
        let mut asks = vec!["What was decided?".to_string(), "Write a follow-up email".to_string()];
        asks.extend(meeting.notes.others().0.first().map(|name| format!("What did {name} say?")));
        asks
    }

    /// What was asked about the meeting or the folder, and the answers, at the right of its page.
    fn ask_panel(&self, beside: bool, cx: &mut Cx) -> Div {
        let there = self.asking_shown.now();
        let asks: Vec<String> = self.shown().map(Self::meeting_asks).unwrap_or_default();
        let asked =
            |ask: &String| self.open_chat().is_some_and(|chat| chat.turns.iter().any(|turn| turn.question == *ask));
        let asks: Vec<_> = asks.into_iter().filter(|ask| !asked(ask)).take(2).enumerate().collect();
        let asks: Vec<_> = asks.into_iter().map(|(n, ask)| self.asks(n, ask, cx)).collect();
        let more = (!asks.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .pt(px(14.))
                .border_t_1()
                .border_color(rgba(HAIRLINE))
                .child(quiet("Or ask").text_size(px(12.)))
                .children(asks)
        });
        let close =
            still(sign("close-asking", Icon::Close, 28., "Close")).on_click(cx.listener(|this, _, window, cx| {
                this.asking = false;
                window.focus(&this.focus, cx);
                cx.notify();
            }));
        let name = div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Ask");
        let new = self.open_chat().is_some().then(|| {
            still(sign("new-question", Icon::Plus, 28., "New chat")).on_click(cx.listener(|this, _, window, cx| {
                this.show_chat(None, window, cx);
            }))
        });
        div()
            .when(!beside, |d| d.absolute().top_0().bottom_0().occlude().shadow(lifted(0., 30., 0x00000038)))
            .when(beside, |d| d.relative().flex_none().h_full())
            .right(px((there - 1.) * PANEL_SLIDES))
            .opacity(there)
            .w(px(ASK_WIDTH))
            .flex()
            .flex_col()
            .bg(rgb(SIDE))
            .border_l_1()
            .border_color(rgba(HAIRLINE))
            .child(handle(div()).pl(px(18.)).pr(px(12.)).child(name).children(new).child(close))
            .child(
                div()
                    .id("answers")
                    .track_scroll(&self.answers_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .px(px(18.))
                    .pt(px(6.))
                    .pb(px(18.))
                    .children(self.open_chat().map(|chat| self.turns(chat, cx)).unwrap_or_default())
                    .children(more)
                    .child(scroll_bar("answers-bar", &self.answers_scroll)),
            )
            .child(div().flex().flex_none().px(px(14.)).pb(px(20.)).child(self.ask_field(
                "Ask something else",
                false,
                cx,
            )))
    }

    /// Who said a turn and when; a click names them, when the call didn't or got it wrong.
    fn who(&self, n: usize, turn: &Turn, fixed: bool, cx: &mut Cx) -> AnyElement {
        let at = clock(turn.at);
        let naming = self
            .naming
            .as_ref()
            .is_some_and(|(path, at, _)| *at == n && self.shown().is_some_and(|meeting| meeting.path == *path));
        if naming {
            let field = div()
                .w(px(190.))
                .flex()
                .text_size(px(13.))
                .on_key_down(cx.listener(|this, event, window, cx| this.name_key(false, event, window, cx)))
                .child(self.speaker.clone());
            // the calendar's invitees not yet a speaker here, one click each
            let meeting = self.shown();
            let named = |name: &String| meeting.is_some_and(|m| m.notes.turns.iter().any(|turn| turn.speaker == *name));
            let invited = meeting.map(|m| m.notes.invited.clone()).unwrap_or_default();
            let picks = invited.into_iter().filter(|name| !named(name)).enumerate().map(|(i, name)| {
                div()
                    .id(("invited", i))
                    .flex_none()
                    .px(px(9.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(LINE))
                    .text_size(px(12.))
                    .text_color(rgb(INK_BODY))
                    .press()
                    .hover(|style| style.border_color(rgb(CLAY)).text_color(rgb(CLAY)))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.speaker.update(cx, |field, cx| field.set_text(&name, window, cx));
                        this.end_naming(true, window, cx);
                    }))
            });
            let picks: Vec<_> = picks.collect();
            if picks.is_empty() {
                return field.into_any_element();
            }
            return div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field)
                .child(div().flex().flex_wrap().gap(px(6.)).children(picks))
                .into_any_element();
        }
        if turn.is_you() || fixed {
            return div().child(format!("{} · {at}", turn.speaker)).into_any_element();
        }
        div()
            .id(("speaker", n))
            .press()
            .hover(|style| style.text_color(rgb(CLAY)))
            .tooltip(tip("Change the name"))
            .on_click(cx.listener(move |this, _, window, cx| this.start_naming(n, window, cx)))
            .child(format!("{} · {at}", turn.speaker))
            .into_any_element()
    }

    /// Plays a turn from the kept sound, or stops it.
    fn hear_button(&self, path: &Path, n: usize, turn: &Turn, until: Option<Millis>, cx: &mut Cx) -> AnyElement {
        let playing = crate::hear::is_playing(path, n);
        let (shape, label) = if playing { (Icon::Stop, "Stop") } else { (Icon::Play, "Hear it") };
        let (path, side, from) = (path.to_path_buf(), if turn.is_you() { Track::Me } else { Track::Them }, turn.at);
        div()
            .id(("hear", n))
            .press()
            .rounded_full()
            .p(px(3.))
            .hover(|style| style.bg(rgba(SOFT)))
            .tooltip(tip(label))
            .child(icon(shape, 11., INK_QUIET))
            .on_click(cx.listener(move |this, _, _, cx| {
                if playing {
                    crate::hear::stop();
                } else {
                    crate::hear::play(path.clone(), n, side, from, until);
                }
                this.hearing = (!playing).then(Instant::now);
                cx.notify();
            }))
            .into_any_element()
    }

    /// Everything said, or only what has the words looked for.
    fn said(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let Some(meeting) = self.shown() else { return Vec::new() };
        let notes = &meeting.notes;
        let sought = if self.finding { self.find.read(cx).text().trim().to_lowercase() } else { String::new() };
        let mut lines: Vec<AnyElement> = Vec::new();
        for line in notes.before.iter().filter(|line| sought.is_empty() || line.to_lowercase().contains(&sought)) {
            lines.push(quiet(line.clone()).line_height(px(20.)).into_any_element());
        }
        // a turn can be heard again from the sound kept of it
        let hear = !self.is_live() && crate::kept_audio::has_sound(&meeting.path);
        let next = |n: usize| notes.turns.get(n + 1).map(|next| next.at);
        let outside = |n: usize| notes.call.is_outside(notes.turns[n].at, next(n));
        // where the summary starts and stops reading; not when that's all of it, as then it reads everything
        let part = !(0..notes.turns.len()).all(outside);
        for (n, turn) in notes.turns.iter().enumerate() {
            if part && sought.is_empty() && outside(n) != (n > 0 && outside(n - 1)) {
                let says = match (outside(n), n) {
                    (true, 0) => "Before the others joined. Not in the summary",
                    (true, _) => "After the others left. Not in the summary",
                    (false, _) => "The others joined",
                };
                lines.push(quiet(says).text_size(px(13.)).pt(px(4.)).into_any_element());
            }
            let has = |text: &String| sought.is_empty() || text.to_lowercase().contains(&sought);
            let who = self.who(n, turn, false, cx);
            let mut who = Some(if hear {
                let until = next(n);
                let play = self.hear_button(&meeting.path, n, turn, until, cx);
                div().flex().items_center().gap(px(6.)).child(who).child(play).into_any_element()
            } else {
                who
            });
            let said = turn.paragraphs.iter().filter(|text| has(text));
            let mut turn_lines = div().flex().flex_col().gap(px(3.));
            let mut any = false;
            for text in said {
                turn_lines =
                    turn_lines.child(bubble(who.take(), with_bold(text, &places(text, &sought)), turn.is_you()));
                any = true;
            }
            if any {
                lines.push(turn_lines.into_any_element());
            }
        }
        if sought.is_empty() {
            for section in &notes.sections {
                let heading = div().font_weight(FontWeight::MEDIUM).child(section.heading.clone());
                let text = section.paragraphs.iter().map(|line| quiet(line.clone()).line_height(px(20.)));
                lines.push(
                    div().pt(px(6.)).flex().flex_col().gap(px(4.)).child(heading).children(text).into_any_element(),
                );
            }
        }
        if lines.is_empty() {
            let why = if sought.is_empty() { "Nothing was said in this meeting." } else { "Nobody said that." };
            lines.push(quiet(why).into_any_element());
        }
        lines
    }

    fn heard_twice(&self) -> Vec<AnyElement> {
        let copies = self.shown().map(|meeting| meeting.notes.heard_twice.clone()).unwrap_or_default();
        let why = "Your mic also picked these up from the speakers, so they’re left out of what was said.";
        let mut lines = vec![quiet(why).text_size(px(13.)).line_height(px(19.)).into_any_element()];
        lines.extend(copies.into_iter().map(|copy| {
            let from = copy.at.map_or("From the speakers".into(), |at| format!("From the speakers · {}", clock(at)));
            bubble(Some(div().child(from).into_any_element()), div().child(copy.text), false).into_any_element()
        }));
        lines
    }

    /// A meeting's title, and under it when it was, who was there and which folder it's in.
    fn head(&self, meeting: &Meeting, cx: &mut Cx) -> Div {
        let name = if self.renaming.as_ref() == Some(&meeting.path) {
            div()
                .flex()
                .mx(px(-11.))
                .my(px(-7.))
                .font_family(crate::look::TITLE_FONT)
                .text_size(px(30.))
                .line_height(px(38.))
                .on_key_down(cx.listener(|this, event, window, cx| this.name_key(true, event, window, cx)))
                .child(self.title.clone())
                .into_any_element()
        } else {
            title(meeting.title(), 30.)
                .id("title")
                .cursor_text()
                .on_click(cx.listener(|this, _, window, cx| this.start_rename(window, cx)))
                .into_any_element()
        };
        let at = meeting.at();
        let live = self.is_live();
        let mut when = format!("{}, {}", at.short_day(self.today), at.clock());
        if !live && !meeting.notes.turns.is_empty() {
            when += &format!(" · {}", meeting.length());
        }
        let unknown = !live && meeting.notes.unknown().is_some();
        let people = meeting.notes.people().filter(|_| !unknown).map(|people| fact(Icon::People, people));
        let place = meeting.notes.place.map(|place| match Logo::of(place) {
            Some(sign) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(logo(sign, 14.))
                .child(quiet(place.name()).text_size(px(13.))),
            None => fact(Icon::Globe, place.name()),
        });
        let asks = unknown.then(|| {
            let path = meeting.path.clone();
            chip_with("who-was-it", icon(Icon::Pen, 12., CLAY).into_any_element(), "Who was this?")
                .text_color(rgb(CLAY))
                .border_dashed()
                .press()
                .hover(|style| style.bg(rgba(SOFT)))
                .on_click(cx.listener(move |this, _, window, cx| this.who_was_it(&path, window, cx)))
        });
        let folder = meeting.folder.as_deref().map_or("Add to a folder".into(), spoken);
        let folders = (self.menu == Some(Menu::Folder)).then(|| over(self.folder_menu(meeting, cx)));
        let colour = self.folders.iter().find(|known| meeting.folder.as_ref() == Some(&known.name));
        let sign = match colour {
            Some(known) => dot(known.colour).into_any_element(),
            None => icon(Icon::Folder, 14., INK_QUIET).into_any_element(),
        };
        let folder = chip_with("folder", sign, folder)
            .bg(rgb(CARD))
            .child(icon(Icon::Down, 12., INK_QUIET))
            .press()
            .hover(|style| style.bg(rgba(SOFT)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Folder, cx)));
        let suggested = (!live).then(|| folders::suggest(&self.folders, &self.meetings, meeting)).flatten();
        let suggested = suggested.map(|to| {
            let label = match &to {
                Suggested::Into(folder) => format!("Add to “{}”", spoken(folder)),
                Suggested::New(name, all) if all.len() == 2 => format!("New folder “{name}” for both"),
                Suggested::New(name, all) => format!("New folder “{name}” for all {}", all.len()),
            };
            let path = meeting.path.clone();
            chip_with("suggested-folder", icon(Icon::Plus, 12., CLAY).into_any_element(), label)
                .text_color(rgb(CLAY))
                .border_dashed()
                .press()
                .hover(|style| style.bg(rgba(SOFT)))
                .on_click(cx.listener(move |this, _, window, cx| match &to {
                    Suggested::Into(folder) => this.put(&path, Some(folder.clone()), window, cx),
                    Suggested::New(name, all) => this.put_all(name, all, window, cx),
                }))
        });
        let series = self.offers_series(meeting).then(|| {
            let path = meeting.path.clone();
            chip_with("series", icon(Icon::Plus, 12., CLAY).into_any_element(), "Add future ones too")
                .text_color(rgb(CLAY))
                .border_dashed()
                .press()
                .hover(|style| style.bg(rgba(SOFT)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_series(&path, true, cx)))
        });
        div().flex().flex_col().gap(px(12.)).child(name).children(self.problem_line(false)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(14.))
                .child(fact(Icon::Calendar, when))
                .children(place)
                .children(people)
                .children(asks)
                // it's still being written where it is
                .when(!live, |d| d.child(div().relative().child(folder).children(folders)))
                .children(suggested)
                .children(series),
        )
    }

    fn folder_menu(&self, meeting: &Meeting, cx: &mut Cx) -> Div {
        let put = |id: usize, sign: AnyElement, label: String, to: Option<String>, on: bool, cx: &mut Cx| {
            let path = meeting.path.clone();
            div()
                .id(("put", id))
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(8.))
                .press()
                .hover(|style| style.bg(rgba(SOFT)))
                .on_click(cx.listener(move |this, _, window, cx| this.put(&path, to.clone(), window, cx)))
                .child(sign)
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when(on, |d| d.child(icon(Icon::Check, 14., CLAY)))
        };
        let lines: Vec<_> = self
            .folders
            .iter()
            .enumerate()
            .map(|(n, folder)| {
                let dot = div().flex_none().mx(px(3.)).size(px(8.)).rounded(px(3.)).bg(rgb(folder.colour));
                let on = meeting.folder.as_ref() == Some(&folder.name);
                put(n, dot.into_any_element(), spoken(&folder.name), Some(folder.name.clone()), on, cx)
            })
            .collect();
        let none = meeting.folder.is_some().then(|| {
            let cross = icon(Icon::Close, 14., INK_QUIET).into_any_element();
            put(usize::MAX, cross, "No folder".into(), None, false, cx)
        });
        let path = meeting.path.clone();
        let new = menu_line("folder-for-it", Icon::Plus, "New folder", false).on_click(
            cx.listener(move |this, _, window, cx| this.ask_first(Dialog::NewFolder(Some(path.clone())), window, cx)),
        );
        let stop = self.filing.has(meeting).then(|| {
            let path = meeting.path.clone();
            menu_line("stop-series", Icon::Close, "Stop adding future ones", false)
                .on_click(cx.listener(move |this, _, _, cx| this.set_series(&path, false, cx)))
        });
        let any = !lines.is_empty();
        div().absolute().top(px(34.)).left_0().child(
            raised(14.)
                .w(px(220.))
                .p(px(5.))
                .text_size(px(14.))
                .child(div().id("folder-list").max_h(px(260.)).overflow_y_scroll().children(lines))
                .when(any, |d| d.child(rule()))
                .child(new)
                .children(stop)
                .children(none),
        )
    }

    fn more_menu(&self, meeting: &Meeting, cx: &mut Cx) -> Div {
        let folder = if meeting.folder.is_some() { "Move to a folder" } else { "Add to a folder" };
        let path = meeting.path.clone();
        let live = self.is_live();
        let twice = !meeting.notes.heard_twice.is_empty();
        let can_write = !live && !meeting.notes.turns.is_empty() && !super::is_busy(&meeting.path);
        let write = if self.summary.is_some() { "Write the summary again" } else { "Write the summary" };
        let can_go_on = !live && Self::can_go_on(&meeting.path);
        let can_again = !live && !super::is_busy(&meeting.path) && crate::kept_audio::has_sound(&meeting.path);
        div().absolute().top(px(34.)).right_0().child(
            raised(14.)
                .w(px(220.))
                .p(px(5.))
                .child(
                    menu_line("rename", Icon::Pen, "Rename", false)
                        .on_click(cx.listener(|this, _, window, cx| this.start_rename(window, cx))),
                )
                .when(can_go_on, |d| {
                    d.child(
                        menu_line("go-on-notes", Icon::Mic, "Resume notes", false)
                            .on_click(cx.listener(|this, _, _, cx| this.go_on(cx))),
                    )
                })
                .when(!live, |d| {
                    d.when(can_write, |d| {
                        d.child(
                            menu_line("write-summary", Icon::Points, write, false)
                                .on_click(cx.listener(|this, _, _, cx| this.write_summary(cx))),
                        )
                    })
                    .when(can_again, |d| {
                        d.child(
                            menu_line("transcribe-again", Icon::Again, "Transcribe again", false)
                                .on_click(cx.listener(|this, _, _, cx| this.transcribe_again(cx))),
                        )
                    })
                    .child(
                        menu_line("move", Icon::Folder, folder, false)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Folder, cx))),
                    )
                    .when(twice, |d| {
                        d.child(menu_line("twice", Icon::Speaker, "Lines heard twice", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.set_tab(Tab::Said, window, cx);
                                this.twice = true;
                            },
                        )))
                    })
                })
                .child(
                    menu_line("open-in-editor", Icon::Doc, "Open the file", false)
                        .on_click(cx.listener(|this, _, _, cx| this.open_in_editor(cx))),
                )
                .child(rule())
                .child(menu_line("delete", Icon::Trash, "Move to Trash", true).on_click(
                    cx.listener(move |this, _, window, cx| this.ask_first(Dialog::Delete(path.clone()), window, cx)),
                )),
        )
    }

    fn dots(&self, meeting: &Meeting, cx: &mut Cx) -> AnyElement {
        let menu = (self.menu == Some(Menu::More)).then(|| over(self.more_menu(meeting, cx)));
        let dots = still(quiet_button("more", Icon::More, 28.))
            .when(self.menu != Some(Menu::More), |d| d.tooltip(tip("More")))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::More, cx)));
        div().relative().child(dots).children(menu).into_any_element()
    }

    /// The three parts of a meeting, one of them on the page; and that its summary just came.
    fn tabs(&self, cx: &mut Cx) -> Div {
        let now = self.tab();
        let tab = |id: &'static str, label: &'static str, tab: Tab, cx: &mut Cx| {
            let on = now == tab;
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(30.))
                .px(px(14.))
                .rounded_full()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if on { INK } else { INK_BODY }))
                .press()
                .when(on, |d| d.bg(rgb(TAB)).shadow(lifted(1., 3., 0x0000002e)))
                .when(!on, |d| d.hover(|style| style.text_color(rgb(INK))))
                .on_click(cx.listener(move |this, _, window, cx| this.set_tab(tab, window, cx)))
                .child(label)
        };
        let ready = self.written_at.filter(|_| now == Tab::Summary).map(|since| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .text_color(rgb(INK_BODY))
                .opacity(motion::come(since, 0, DONE_COMES))
                .child(icon(Icon::Check, 14., CLAY))
                .child("Summary ready")
        });
        let tabs = div()
            .flex()
            .flex_none()
            .p(px(3.))
            .rounded_full()
            .bg(rgba(SOFT))
            .child(tab("tab-summary", "Summary", Tab::Summary, cx))
            .child(tab("tab-said", "What was said", Tab::Said, cx))
            .child(tab("tab-mine", "Your notes", Tab::Mine, cx));
        let waiting = self.awaiting.filter(|_| now == Tab::Summary).map(|(what, since)| self.waiting(what, since));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(10.))
            .child(tabs)
            .children(waiting)
            .children(ready)
    }

    /// What's still to come, with a light running over it: the last sentences, then the summary.
    fn waiting(&self, what: Awaiting, since: Instant) -> Div {
        let at = motion::beat(self.made);
        let words = match what {
            Awaiting::Words => "Reading the last sentences",
            Awaiting::Summary => "Writing the summary",
        };
        working(words.into(), since, at).opacity(motion::come(since, 0, STATE_COMES))
    }

    /// Where the lines of a summary being written will be.
    fn lines_to_come(&self, since: Instant) -> Div {
        const LINES: [(f32, f32); 6] = [(0.42, 6.), (0.94, 20.), (0.86, 13.), (0.64, 13.), (0.36, 32.), (0.8, 20.)];
        to_come(&LINES, motion::beat(self.made)).opacity(motion::come(since, 0, STATE_COMES))
    }

    /// In place of a summary there isn't: why not, and the way to one.
    fn no_summary(&self, meeting: &Meeting, cx: &mut Cx) -> Option<Div> {
        let waits = self.is_waiting() || super::is_busy(&meeting.path);
        if self.summary.is_some() || meeting.notes.turns.is_empty() || waits {
            return None;
        }
        let failed = crate::local_notes::failure(&meeting.path);
        let (sign, what) = match failed {
            Some(_) => (icon(Icon::Warn, 16., RED), "The summary couldn’t be written"),
            None => (icon(Icon::Points, 16., CLAY), "No summary yet"),
        };
        let key = self.key_button(failed.is_some(), cx).map(|key| key.h(px(32.)));
        let note = match failed {
            Some(why) => why,
            None if meeting.notes.call.nobody_came => "Nobody else joined, so it wasn’t written by itself.".into(),
            None if self.tab() == Tab::Said => "Here’s what was said. A summary takes a minute or two.".into(),
            None => "It takes a minute or two.".into(),
        };
        let write = button("write-summary", "Write the summary", true)
            .on_click(cx.listener(|this, _, _, cx| this.write_summary(cx)));
        Some(offer(sign.into_any_element(), what, note, key.into_iter().chain([write])))
    }

    /// What to know about the notes on any of their tabs: what's missing in them, and that they're being made again.
    fn cautions(&self, meeting: &Meeting, cx: &mut Cx) -> Vec<AnyElement> {
        let notes = &meeting.notes;
        let mut said: Vec<AnyElement> = Vec::new();
        // the summary is of half a call: said above it, not only under what was said
        if let Some(section) = notes.sections.iter().find(|section| section.heading == meeting::ONLY_YOURS) {
            let off = section.paragraphs.iter().any(|why| why.contains("is turned off for Loudpaper"));
            let words = "Only your side was recorded, so what the others said isn’t in these notes.";
            said.push(warning(words, off.then(turn_on)).into_any_element());
        }
        // the app stopped while it was being recorded: what came after isn't here
        if notes.unfinished && !meeting::recording(&meeting.path) {
            let at = notes.length().map(|ms| format!(" at {}", clock(ms))).unwrap_or_default();
            let words = format!(
                "The recording stopped{at}: Loudpaper closed while it was taking notes, so anything said after that \
                 isn’t here."
            );
            let resume = Self::can_go_on(&meeting.path).then(|| {
                plain_button("go-on", Icon::Mic, "Resume").on_click(cx.listener(|this, _, _, cx| this.go_on(cx)))
            });
            said.push(warning(words, resume).into_any_element());
        }
        let line = |text: String| quiet(text).line_height(px(21.)).into_any_element();
        // done again, from what was said or from the sound kept of it
        match (crate::again::progress(&meeting.path), crate::again::failure(&meeting.path)) {
            (Some(done), _) if done > 0. => said.push(line(format!(
                "Transcribing again from the kept sound… {}%. The summary is written again once it’s done.",
                (done * 100.).round()
            ))),
            (Some(_), _) => said.push(line("Getting the kept sound ready to transcribe again…".into())),
            (None, Some(why)) => said.push(line(format!("It couldn’t be transcribed again: {why}."))),
            (None, None) => {}
        }
        said
    }

    /// The summary was written a moment ago, and is still flowing in.
    pub(super) fn flows(&self) -> bool {
        !self.all_there
            && self.written_at.is_some_and(|since| {
                let mine = self.shown().map_or(&[][..], |meeting| &meeting.notes.mine);
                let lines = weave::weave(self.summary.as_deref().unwrap_or_default(), mine);
                motion::is_on(since, Flow::takes(&lines))
            })
    }

    /// The summary, or what there is until it's written.
    fn summed_up(&self, meeting: &Meeting, cx: &mut Cx) -> Div {
        let notes = &meeting.notes;
        let writing = crate::local_notes::is_writing(&meeting.path);
        let again = match crate::local_notes::failure(&meeting.path) {
            _ if self.summary.is_none() => None,
            _ if writing => Some("Writing the summary again. This one stays until it’s ready.".to_string()),
            why => why.map(|why| format!("The summary couldn’t be written again: {why}")),
        };
        let nothing = notes.turns.is_empty() && notes.before.is_empty() && self.awaiting.is_none();
        let nothing = (nothing && self.summary.is_none())
            .then(|| quiet("Nothing was said in this meeting, so there’s no summary.").line_height(px(21.)));
        let lines = weave::weave(self.summary.as_deref().unwrap_or_default(), &notes.mine);
        let coming = self.awaiting.filter(|(what, _)| *what == Awaiting::Summary);
        let flow = self.written_at.filter(|_| self.flows());
        let flow = flow.map(|since| Flow::at(&lines, motion::part(since, Flow::takes(&lines))));
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .children(again.map(|state| quiet(state).line_height(px(21.))))
            .children(self.no_summary(meeting, cx))
            .children(nothing)
            .children(self.asked_to_do(meeting, cx))
            .when(!lines.is_empty(), |d| d.child(written(&lines, true, flow)))
            // below what they wrote themselves, which stays where it is when the summary comes
            .children(coming.map(|(_, since)| self.lines_to_come(since)))
    }

    /// What was said, or the lines left out of it.
    fn said_part(&self, meeting: &Meeting, cx: &mut Cx) -> Div {
        let body = div().flex().flex_col().gap(px(14.));
        if self.twice {
            let back = button("all-said", "Show what was said", false).on_click(cx.listener(|this, _, _, cx| {
                this.twice = false;
                cx.notify();
            }));
            return body.children(self.heard_twice()).child(div().flex().child(back));
        }
        let finding = self.finding.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(12.))
                .h(px(36.))
                .rounded(px(10.))
                .bg(rgb(CARD))
                .border_1()
                .border_color(rgb(TYPING))
                .child(icon(Icon::Search, 14., INK_QUIET))
                .child(self.find.clone())
        });
        body.children(self.no_summary(meeting, cx)).children(finding).children(self.said(cx))
    }

    /// The person's own notes, to go on writing in.
    fn own_notes(&self, cx: &mut Cx) -> Div {
        let pad = div()
            .id("pad")
            .min_h(px((self.height - 420.).max(120.)))
            .px(px(20.))
            .py(px(16.))
            .rounded(px(16.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .text_size(px(16.))
            .line_height(px(26.))
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| this.open_pad(window, cx)))
            .child(div().flex().child(self.pad.clone()));
        div().flex().flex_col().child(pad)
    }

    fn meeting_page(&self, wide: f32, cx: &mut Cx) -> Div {
        let Some(meeting) = self.shown() else { return div() };
        let tab = self.tab();
        let part = match tab {
            Tab::Summary => self.summed_up(meeting, cx),
            Tab::Said => self.said_part(meeting, cx),
            Tab::Mine => self.own_notes(cx),
        };
        let can_copy = match tab {
            Tab::Summary => self.summary.is_some(),
            Tab::Said => !self.twice && !meeting.notes.turns.is_empty(),
            Tab::Mine => !meeting.notes.mine.is_empty(),
        };
        let copy = can_copy.then(|| {
            let (shape, label) = if self.has_copied("page") { (Icon::Check, "Copied") } else { (Icon::Copy, "Copy") };
            still(plain_button("copy", shape, label))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_pad(cx);
                    let Some(meeting) = this.shown() else { return };
                    let text = match this.tab() {
                        Tab::Summary => {
                            let summary = this.summary.as_deref().unwrap_or_default();
                            as_markdown(&meeting.title(), &weave::weave(summary, &meeting.notes.mine))
                        }
                        Tab::Said => as_text(&meeting.notes.turns),
                        Tab::Mine => meeting.notes.mine.join("\n"),
                    };
                    this.copy("page", text, cx);
                }))
                .into_any_element()
        });
        let find = (tab == Tab::Said && !self.twice).then(|| {
            still(sign(
                "find",
                Icon::Search,
                28.,
                if cfg!(target_os = "macos") { "Find (⌘F)" } else { "Find (Ctrl+F)" },
            ))
            .on_click(cx.listener(|this, _, window, cx| this.open_find(window, cx)))
            .into_any_element()
        });
        // narrow, the ones there also are elsewhere give way
        let ask_in = (wide >= ROOM_FOR_LIVE).then(|| self.ask_in_button(cx));
        let link = self.copy_link_button(wide < ROOM_FOR_LABELS, cx);
        let right = ask_in.into_iter().chain([link]).chain(find).chain(copy).chain([self.dots(meeting, cx)]).collect();
        let how = (tab == Tab::Summary && !self.asking).then(|| self.how_was_it(meeting, cx)).flatten();
        let rating = how.is_some();
        let asks_here = self.can_ask() && !self.is_waiting() && !self.asking;
        let (how, alone) = if asks_here { (how, None) } else { (None, how) };
        let alone = alone.map(|how| {
            div().absolute().left_0().right_0().bottom_0().px(px(24.)).pb(px(20.)).flex().justify_center().child(how)
        });
        // the last to come, once its summary has
        let bar = asks_here.then(|| {
            let asks = Self::meeting_asks(meeting);
            // once they start to ask, what they could ask is there instead
            let how = how.filter(|_| !self.about_to_ask);
            let bar = self.ask_bar("Ask about this meeting", asks, how, wide, cx);
            bar.opacity(self.written_at.map_or(1., |since| motion::come(since, 0, DONE_COMES)))
        });
        // the tabs stay at the top once they get there: drawn over the page, with their room kept in it
        let past = self.is_past_tabs();
        let room = self.scroll.bounds_for_item(TABS_AT).map_or(px(TABS_HIGH), |tabs| tabs.size.height);
        let tabs = column().px(px(8.));
        let (tabs, on_top) = if past {
            let on_top = div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .px(px(24.))
                .pb(px(10.))
                .bg(rgb(PAGE))
                .border_b_1()
                .border_color(rgba(HAIRLINE))
                .block_mouse_except_scroll()
                .child(column().px(px(8.)).child(self.tabs(cx)));
            (tabs.h(room), Some(on_top))
        } else {
            (tabs.child(self.tabs(cx)), None)
        };
        let body = column().gap(px(18.)).pt(px(18.)).px(px(8.)).children(self.cautions(meeting, cx)).child(part);
        let page = div()
            .id("meeting-page")
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .px(px(24.))
            .pt(px(12.))
            // TABS_AT is the place of the tabs among these
            .child(column().pt(px(8.)).pb(px(18.)).px(px(8.)).child(self.head(meeting, cx)))
            .child(tabs)
            .child(body.pb(px(if rating { 210. } else { 150. })))
            .child(scroll_bar("meeting-bar", &self.scroll));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top(right, cx))
            .child(div().relative().flex_1().min_h_0().child(page).children(on_top))
            .children(bar)
            .children(alone)
    }

    /// During the call: room for your own notes, with what's being said beside them.
    fn live_page(&self, wide: f32, cx: &mut Cx) -> Div {
        let Some(meeting) = self.shown() else { return div() };
        let beside = wide >= ROOM_FOR_LIVE;
        let pad = div()
            .id("pad")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h(px(90.))
            .overflow_y_scroll()
            .px(px(20.))
            .py(px(16.))
            .rounded(px(16.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            // all of the box: a click under the last line goes on writing
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| this.open_pad(window, cx)))
            .child(quiet("Your notes").pb(px(8.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM))
            .child(div().flex().text_size(px(16.)).line_height(px(26.)).child(self.pad.clone()))
            .child(scroll_bar("pad-bar", &self.scroll));
        let others = self.going.as_ref().and_then(|(_, now)| {
            let off = now.others == meeting_bar::Others::Off;
            Some(warning(now.others.problem()?, off.then(turn_on)))
        });
        let covered = self.going.as_ref().is_some_and(|(_, now)| now.covered);
        let notes = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .px(px(if beside { 32. } else { 20. }))
            .pt(px(8.))
            .pb(px(if beside { 20. } else { 12. }))
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(self.head(meeting, cx))
                    .children(others)
                    .when(covered, |d| d.child(warning(meeting_bar::COVERED, None)))
                    .child(pad)
                    .child(self.live_foot(cx)),
            );
        let shown = !self.live_hidden;
        let said = shown.then(|| self.being_said(meeting, beside, cx));
        let mut right = self.live_top(cx);
        if !shown {
            let show = still(plain_button("show-said", Icon::Side, "Being said now")).on_click(cx.listener(
                |this, _, _, cx| {
                    this.live_hidden = false;
                    this.said_scroll.scroll_to_bottom();
                    cx.notify();
                },
            ));
            right.insert(0, show.into_any_element());
        }
        right.push(self.dots(meeting, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top(right, cx))
            .child(div().flex_1().min_h_0().flex().when(!beside, |d| d.flex_col()).child(notes).children(said))
    }

    /// What's being said, as it's heard.
    fn being_said(&self, meeting: &Meeting, beside: bool, cx: &mut Cx) -> Div {
        let turns = &meeting.notes.turns;
        let first = turns.len().saturating_sub(LIVE_TURNS);
        let mut said: Vec<AnyElement> = Vec::new();
        for (n, turn) in turns.iter().enumerate().skip(first) {
            let mut who = Some(self.who(n, turn, true, cx));
            let lines = turn.paragraphs.iter().map(|text| bubble(who.take(), div().child(text.clone()), turn.is_you()));
            said.push(div().flex().flex_col().gap(px(3.)).children(lines).into_any_element());
        }
        // still being said: in grey, until the sentence ends and its words come from the full read
        for (text, you) in self.live.iter().zip([true, false]) {
            let Some(text) = text else { continue };
            let words = div().text_color(rgb(INK_QUIET)).child(text.clone());
            said.push(bubble(None, words, you).into_any_element());
        }
        if said.is_empty() {
            said.push(quiet("Listening… What’s said shows up here.").line_height(px(20.)).into_any_element());
        }
        let close = sign("hide-said", Icon::Close, 28., "Hide").on_click(cx.listener(|this, _, _, cx| {
            this.live_hidden = true;
            cx.notify();
        }));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .pl(px(18.))
            .pr(px(12.))
            .pt(px(6.))
            .pb(px(8.))
            .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Being said now"))
            .child(close);
        div()
            .when(beside, |d| d.w(px(LIVE_WIDTH)).flex_none().border_l_1())
            .when(!beside, |d| d.h(px(180.)).flex_none().border_t_1())
            .border_color(rgba(HAIRLINE))
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .id("live")
                    .track_scroll(&self.said_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(18.))
                    .pb(px(20.))
                    .children(said)
                    .child(scroll_bar("live-bar", &self.said_scroll)),
            )
    }

    /// How long it has run, and Stop, at the top right.
    fn live_top(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let Some((_, now)) = &self.going else { return Vec::new() };
        let heights: [f32; 4] =
            std::array::from_fn(|n| 3. + (TALLEST[n] - 3.) * self.levels[[1, 0, 2, 3][n]].clamp(0., 1.));
        let time = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .mr(px(8.))
            .child(bars(heights.map(|height| (height, rgb(VOICE)))))
            .child(div().font_weight(FontWeight::MEDIUM).child(clock(now.elapsed)));
        let stop = still(icon_button("stop", Icon::Stop, "Stop", true)).on_click(cx.listener(|_, _, _, cx| {
            wish(Wish::Stop);
            cx.notify();
        }));
        vec![time.into_any_element(), stop.into_any_element()]
    }

    /// Under the notes: the microphone, and who is heard.
    fn live_foot(&self, cx: &mut Cx) -> Div {
        let Some((_, now)) = &self.going else { return div() };
        let microphone = now.microphone.as_ref();
        let name = microphone.map_or("Microphone".to_string(), |microphone| microphone.label().to_string());
        let menu = (self.menu == Some(Menu::Microphone)).then(|| {
            let this = cx.entity().downgrade();
            let list = mic_list::draw(&self.microphones, microphone.map(|m| m.name.as_str()), None, move |name, cx| {
                wish(Wish::Use(Some(name)));
                let _ = this.update(cx, |this, cx| {
                    this.menu = None;
                    cx.notify();
                });
            });
            over(div().absolute().bottom(px(36.)).left_0().child(list.occlude()))
        });
        let choose = chip("microphone", Icon::Mic, name)
            .bg(rgb(CARD))
            .text_color(rgb(INK))
            .child(icon(Icon::Down, 12., INK_QUIET))
            .press()
            .hover(|style| style.border_color(rgba(LINE_POINTED)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Microphone, cx)));
        let hears = if now.silent {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(rgb(RED))
                .child(icon(Icon::Warn, 14., RED))
                .child("Can’t hear you. Try another microphone")
        } else if now.others.problem().is_some() {
            quiet("Loudpaper only hears you")
        } else {
            quiet("Loudpaper hears you and the call")
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(6.))
            .child(div().relative().flex_none().child(choose).children(menu))
            .child(hears.text_size(px(13.)))
    }

    /// What can be done with one thing that was dictated.
    fn offer_dictation(n: usize, text: String, window: &mut Window, cx: &mut Cx) {
        cx.stop_propagation();
        let choices = vec![
            choice("Copy", move |this: &mut Self, _, cx| this.copy(&format!("dictation {n}"), text, cx)),
            Choice::Rule,
            choice(if cfg!(windows) { "Clear list…" } else { "Clear List…" }, |this: &mut Self, window, cx| {
                this.ask_first(Dialog::ClearDictations, window, cx);
            }),
        ];
        context_menu::open(choices, window, cx);
    }

    fn dictation_page(&self, cx: &mut Cx) -> Div {
        let mut days: Vec<(String, Vec<(usize, &Dictation)>)> = Vec::new();
        for (n, said) in self.dictations.iter().enumerate() {
            let day = said.when.map_or("Earlier".into(), |when| when.day_name(self.today));
            match days.last_mut() {
                Some((name, rows)) if *name == day => rows.push((n, said)),
                _ => days.push((day, vec![(n, said)])),
            }
        }
        let mut groups = Vec::new();
        for (day, rows) in days {
            let mut list = div().flex().flex_col().bg(rgb(CARD)).border_1().border_color(rgba(LINE)).rounded(px(12.));
            for (at, (n, said)) in rows.into_iter().enumerate() {
                let text = said.text.clone();
                let offered = text.clone();
                let copied = self.has_copied(&format!("dictation {n}"));
                let copy = div()
                    .id(("copy-dictation", n))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded_full()
                    .press()
                    .hover(|style| style.bg(rgba(SOFT)))
                    .tooltip(tip("Copy"))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(&format!("dictation {n}"), text.clone(), cx)))
                    .child(icon(if copied { Icon::Check } else { Icon::Copy }, 14., INK_BODY));
                let fact =
                    |text: String, width: f32| quiet(text).flex_none().w(px(width)).text_size(px(12.)).truncate();
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .mx(px(14.))
                        .py(px(9.))
                        .when(at > 0, |d| d.border_t_1().border_color(rgba(HAIRLINE)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, _, window, cx| Self::offer_dictation(n, offered.clone(), window, cx)),
                        )
                        .child(div().flex_1().min_w_0().line_height(px(20.)).child(said.text.clone()))
                        .child(fact(said.app.clone(), 84.))
                        .child(fact(said.when.map(|when| when.clock()).unwrap_or_default(), 56.))
                        .child(copy),
                );
            }
            let heading = quiet(day).text_size(px(13.)).pl(px(8.));
            groups.push(div().flex().flex_col().gap(px(8.)).child(heading).child(list));
        }
        let any = !groups.is_empty();
        let how = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(rgb(INK_QUIET))
            .child("Hold")
            .child(key(shortcut::name()))
            .child("and talk");
        let head = div().px(px(8.)).flex().items_center().justify_between().child(title("Dictation", 24.)).child(how);
        let body = column().gap(px(26.)).child(head).children(groups).when(!any, |d| {
            d.child(
                quiet("What you dictate shows up here, so you can copy it again. Passwords are never kept.").px(px(8.)),
            )
        });
        let settings = still(plain_button("dictation-settings", Icon::Gear, "Dictation settings"))
            .on_click(cx.listener(|this, _, window, cx| this.show_settings(preferences::Page::Dictation, window, cx)))
            .into_any_element();
        let clear = any.then(|| {
            still(plain_button("clear-dictations", Icon::Trash, "Clear list"))
                .on_click(cx.listener(|this, _, window, cx| this.ask_first(Dialog::ClearDictations, window, cx)))
                .into_any_element()
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top(clear.into_iter().chain([settings]).collect(), cx))
            .child(self.scrolls("dictations", body))
    }

    fn trash_page(&self, cx: &mut Cx) -> Div {
        let rows: Vec<_> = self
            .trashed
            .iter()
            .enumerate()
            .map(|(n, gone)| {
                let when = gone.when.map_or("Deleted".into(), |when| {
                    let day = when.short_day(self.today);
                    let near = matches!(day.as_str(), "Today" | "Yesterday");
                    if near { format!("Deleted {}", day.to_lowercase()) } else { format!("Deleted {day}") }
                });
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(36.))
                            .rounded(px(8.))
                            .bg(rgba(SOFTER))
                            .child(icon(Icon::Doc, 17., INK_QUIET)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().truncate().child(gone.title.clone()))
                            .child(quiet(when).text_size(px(13.))),
                    )
                    .child(
                        button("put-back", "Put back", false)
                            .id(("put-back", n))
                            .on_click(cx.listener(move |this, _, _, cx| this.put_back(n, cx))),
                    )
            })
            .collect();
        let empty = rows.is_empty();
        let body = column()
            .gap(px(20.))
            .child(
                div()
                    .px(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(title("Trash", 24.))
                    .child(
                        quiet("Deleted meetings go to the Mac’s Trash, with any sound that was kept.")
                            .line_height(px(20.)),
                    )
                    .children(self.problem_line(false)),
            )
            .child(div().flex().flex_col().gap(px(2.)).children(rows))
            .when(empty, |d| d.child(quiet("No meetings in the Trash.").px(px(8.))));
        div().size_full().flex().flex_col().child(self.top(Vec::new(), cx)).child(self.scrolls("trashed", body))
    }

    fn search_box(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let chosen = self.searching;
        let there = self.search_shown.now();
        let typed = self.search.read(cx).text().trim().to_string();
        let sought = typed.to_lowercase();
        let (found, all) = self.found(cx);
        let line = |id: usize, shape: Icon, place: Option<Logo>, words: Div, trail: AnyElement| {
            let on = Some(id) == chosen;
            let enter = on.then(|| small_key("↵"));
            div()
                .id(("found", id))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(10.))
                .press()
                .when(on, |d| d.bg(rgba(SOFT)))
                .when(!on, |d| d.hover(|style| style.bg(rgba(FAINT))))
                .child(match place {
                    Some(place) => logo(place, 16.),
                    None => icon(shape, 16., if on { CLAY } else { INK_QUIET }).into_any_element(),
                })
                .child(words.flex_1().min_w_0())
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(10.))
                        .text_size(px(12.))
                        .text_color(rgb(INK_QUIET))
                        .child(trail)
                        .children(enter),
                )
        };
        let heading = |text: &'static str| {
            quiet(text).px(px(12.)).pt(px(8.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM)
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        let first_dictation = found.iter().position(|found| matches!(found, Found::Dictation(_)));
        let first_meeting = found.iter().position(|found| matches!(found, Found::Meeting(_)));
        let first_setting = found.iter().position(|found| matches!(found, Found::Setting(_)));
        for (at, found) in found.iter().enumerate() {
            match *found {
                Found::Meeting(n) => {
                    if first_meeting == Some(at) {
                        lines.push(heading(if typed.is_empty() { "Latest" } else { "Meetings" }).into_any_element());
                    }
                    let meeting = &self.meetings[n];
                    let detail = match excerpt(meeting, &typed) {
                        Some((text, marked)) => div().text_color(rgb(INK_BODY)).child(with_mark(&text, &marked)),
                        None => quiet(meeting.gist().unwrap_or_else(|| "No summary yet".into())),
                    };
                    let title = meeting.title();
                    let marked = places(&title, &sought);
                    let name = div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(with_mark(&title, &marked)),
                        )
                        .children(meeting.notes.people().map(|people| quiet(people).flex_1().min_w_0().truncate()));
                    let words =
                        div().flex().flex_col().gap(px(1.)).child(name).child(detail.text_size(px(13.)).truncate());
                    let day = meeting.at().short_day(self.today).into_any_element();
                    let (path, typed) = (meeting.path.clone(), typed.clone());
                    lines.push(
                        line(at, Icon::Doc, meeting.notes.place.and_then(Logo::of), words, day)
                            .on_click(cx.listener(move |this, _, window, cx| this.open_hit(&path, &typed, window, cx)))
                            .into_any_element(),
                    );
                }
                Found::Setting(n) => {
                    if first_setting == Some(at) {
                        lines.push(heading("Settings").into_any_element());
                    }
                    let setting = &SETTINGS[n];
                    let marked = places(setting.title, &sought);
                    let name = div().truncate().font_weight(FontWeight::MEDIUM);
                    let words = div()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(name.child(with_mark(setting.title, &marked)))
                        .child(quiet(setting.place()).text_size(px(13.)).truncate());
                    let now = self.settings.read(cx).now(n).unwrap_or_default().into_any_element();
                    lines.push(
                        line(at, setting.icon(), None, words, now)
                            .on_click(cx.listener(move |this, _, window, cx| this.show_setting(n, window, cx)))
                            .into_any_element(),
                    );
                }
                Found::Dictation(n) => {
                    if first_dictation == Some(at) {
                        lines.push(heading("Dictation").into_any_element());
                    }
                    let said = &self.dictations[n];
                    let word = sought.split_whitespace().next().unwrap_or_default();
                    let (text, marked) = near(&said.text, word);
                    let words =
                        div().truncate().text_size(px(13.)).text_color(rgb(INK_BODY)).child(with_mark(&text, &marked));
                    let day = said.when.map(|when| when.short_day(self.today)).unwrap_or_default().into_any_element();
                    lines.push(
                        line(at, Icon::Mic, None, words, day)
                            .on_click(cx.listener(|this, _, window, cx| this.go(Page::Dictation, window, cx)))
                            .into_any_element(),
                    );
                }
            }
        }
        if found.is_empty() {
            let none = match (typed.is_empty(), self.look_in) {
                (true, _) => "No meetings yet".to_string(),
                (_, LookIn::Everywhere) => format!("Nothing mentions “{typed}”"),
                (_, LookIn::Titles) => format!("No title has “{typed}” in it"),
                (_, LookIn::Said) => format!("Nobody said “{typed}”"),
            };
            lines.push(quiet(none).px(px(12.)).py(px(18.)).text_center().into_any_element());
        }
        let ask = (!typed.is_empty()).then(|| {
            let words = div().truncate().child(format!("Ask about “{typed}” instead"));
            let ask = line(
                found.len(),
                Icon::Chat,
                None,
                words,
                small_key(if cfg!(target_os = "macos") { "⌘↵" } else { "Ctrl+↵" }).into_any_element(),
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_found(true, window, cx)));
            div().flex_none().p(px(8.)).border_t_1().border_color(rgba(HAIRLINE)).child(ask)
        });
        let close = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, window, cx| {
            this.close_search();
            window.focus(&this.focus, cx);
            cx.notify();
        });
        let clear = sign("clear-search", Icon::Close, 28., "Clear").on_click(cx.listener(|this, _, window, cx| {
            this.search.update(cx, |field, cx| field.clear(window, cx));
            window.focus(&this.search.read(cx).focus_handle(cx), cx);
        }));
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(46.))
            .m(px(14.))
            .mb(px(10.))
            .pl(px(16.))
            .pr(px(8.))
            .rounded(px(12.))
            .bg(rgb(PAGE))
            .border_2()
            .border_color(rgb(TYPING))
            .text_size(px(16.))
            .line_height(px(22.))
            .on_key_down(cx.listener(Self::search_key))
            .child(icon(Icon::Search, 17., INK))
            .child(self.search.clone())
            .when(!typed.is_empty(), |d| d.child(clear));
        let place = |id: &'static str, label: &'static str, place: LookIn, cx: &mut Cx| {
            let on = self.look_in == place;
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .press()
                .when(on, |d| d.bg(rgb(INK)).border_color(rgb(INK)).text_color(rgb(PAGE)))
                .when(!on, |d| d.border_color(rgba(LINE)).hover(|style| style.border_color(rgba(LINE_POINTED))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.look_in = place;
                    this.searching = this.searching.map(|_| 0);
                    window.focus(&this.search.read(cx).focus_handle(cx), cx);
                    cx.notify();
                }))
                .child(label)
        };
        let places = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .px(px(14.))
            .pb(px(6.))
            .child(place("everywhere", "Everywhere", LookIn::Everywhere, cx))
            .child(place("titles", "Titles", LookIn::Titles, cx))
            .child(place("in-said", "What was said", LookIn::Said, cx))
            .child(div().flex_1())
            .when(!typed.is_empty(), |d| d.child(quiet(format!("{all} found")).text_size(px(13.))));
        let hint = |keys: &'static str, what: &'static str| {
            div().flex().items_center().gap(px(6.)).child(small_key(keys)).child(quiet(what))
        };
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .h(px(37.))
            .px(px(20.))
            .bg(rgb(PAGE))
            .border_t_1()
            .border_color(rgba(HAIRLINE))
            .rounded_b(px(19.))
            .text_size(px(12.))
            .child(hint("↑↓", "move"))
            .child(hint("↵", "open"))
            .child(hint("esc", "close"));
        let results = div()
            .id("all-found")
            .flex_1()
            .min_h_0()
            .max_h(px((self.height - 330.).clamp(120., 440.)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.))
            .px(px(8.))
            .pb(px(8.))
            .children(lines);
        let inner = raised(20.)
            .w(px(COLUMN))
            .max_w(gpui::relative(0.92))
            .overflow_hidden()
            .opacity(there)
            .child(field)
            .child(places)
            .child(results)
            .children(ask)
            .child(foot);
        // the space around it lets clicks through to the backdrop
        let top = px(80. - (1. - there) * SEARCH_DROPS);
        let place = div().absolute().top(top).left_0().right_0().flex().justify_center().child(inner);
        // on its way out nothing is in the way of the page
        let cover = chosen.map(|_| backdrop("close-search", true, close));
        cover.into_iter().chain([over(place)]).collect()
    }

    fn dialog_box(&self, dialog: &Dialog, cx: &mut Cx) -> Vec<AnyElement> {
        let (name, why, label): (String, _, _) = match dialog {
            Dialog::Delete(path) => {
                let summary = self.meeting_in(path).is_some_and(|meeting| meeting.summary_path().exists());
                let what = if summary { "Its notes and summary go there." } else { "Its notes go there." };
                let live = meeting::recording(path);
                let what =
                    if live { "Loudpaper is still taking notes of this call, and this stops them." } else { what };
                let why = format!("{what} You can put them back.");
                let name = if live { "Stop and move to the Trash?" } else { "Move this meeting to the Trash?" };
                (name.into(), Some(why), "Move to Trash")
            }
            Dialog::NewFolder(_) => ("New folder".into(), None, "Make folder"),
            Dialog::RenameFolder(_) => ("Rename folder".into(), None, "Rename"),
            Dialog::ClearDictations => {
                let why = "They can’t be brought back. What you dictate next is kept again.".to_string();
                ("Clear the list of dictations?".into(), Some(why), "Clear list")
            }
            Dialog::Join { from, to, .. } => {
                let why = format!(
                    "{to} is in this meeting already. Every line of {from} goes under {to}, and can’t be told apart again."
                );
                (format!("Are {from} and {to} the same person?"), Some(why), "Yes, join them")
            }
        };
        let red = matches!(dialog, Dialog::Delete(_) | Dialog::ClearDictations);
        let typed = matches!(dialog, Dialog::NewFolder(_) | Dialog::RenameFolder(_));
        let confirm = if red { red_button("confirm", label) } else { button("confirm", label, true) };
        let confirm = confirm.on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)));
        let cancel = button("cancel", "Cancel", false)
            .h(px(32.))
            .on_click(cx.listener(|this, _, window, cx| this.close_top(window, cx)));
        // Windows has the one that goes on first, the Mac last
        let answers = if cfg!(windows) { [confirm, cancel] } else { [cancel, confirm] };
        let inner = raised(20.)
            .w(px(380.))
            .p(px(20.))
            .gap(px(8.))
            .child(title(name, 20.))
            .children(why.map(|why| quiet(why).line_height(px(20.))))
            .when(typed, |d| d.child(div().flex().pt(px(6.)).child(self.folder_name.clone())))
            .when(typed && self.folder_name.read(cx).text().chars().count() >= super::LONGEST_NAME, |d| {
                d.child(quiet("That’s as long as a folder name can be.").text_size(px(13.)))
            })
            .children(self.problem_line(true))
            .child(div().flex().justify_end().gap(px(8.)).pt(px(10.)).children(answers));
        let place = div().absolute().inset_0().flex().items_center().justify_center().child(inner);
        let close = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, window, cx| this.close_top(window, cx));
        vec![backdrop("close-dialog", true, close), over(place)]
    }
}

/// Where `sought`, in small letters, is in `text`. Nowhere when small letters take another amount of room.
fn places(text: &str, sought: &str) -> Vec<std::ops::Range<usize>> {
    let small = text.to_lowercase();
    if sought.is_empty() || small.len() != text.len() {
        return Vec::new();
    }
    let found = small.match_indices(sought).map(|(at, found)| at..at + found.len());
    found.filter(|range| text.is_char_boundary(range.start) && text.is_char_boundary(range.end)).collect()
}

/// `text` cut to start near the first `word` in it, and where the words are in what's left.
fn near(text: &str, word: &str) -> (String, Vec<std::ops::Range<usize>>) {
    const BEFORE: usize = 24;
    let at = places(text, word).first().map_or(0, |range| range.start);
    let from = text[..at].char_indices().rev().take(BEFORE).last().map_or(0, |(from, _)| from);
    // from the start of a word
    let from = if from == 0 { 0 } else { text[from..at].find(' ').map_or(at, |space| from + space + 1) };
    let shown = format!("“{}{}”", if from > 0 { "…" } else { "" }, &text[from..]);
    let marked = places(&shown, word);
    (shown, marked)
}

/// The first thing said, summed up or written with the first word looked for, and who said it when.
fn excerpt(meeting: &Meeting, sought: &str) -> Option<(String, Vec<std::ops::Range<usize>>)> {
    let word = sought.split_whitespace().next()?.to_lowercase();
    let said = meeting.notes.turns.iter().flat_map(|turn| {
        turn.paragraphs.iter().map(move |text| (format!("{}, {}: ", turn.speaker, clock(turn.at)), text.clone()))
    });
    let summed = meeting.summed().map(|text| ("Summary: ".to_string(), text));
    let mine = meeting.notes.mine.iter().map(|text| ("Your notes: ".to_string(), text.clone()));
    let before = meeting.notes.before.iter().map(|text| (String::new(), text.clone()));
    let mut all = said.chain(summed).chain(mine).chain(before);
    let (who, text) = all.find(|(_, text)| !places(text, &word).is_empty())?;
    let (shown, marked) = near(&text, &word);
    let marked = marked.into_iter().map(|range| range.start + who.len()..range.end + who.len()).collect();
    Some((format!("{who}{shown}"), marked))
}

/// What was said, to paste somewhere else.
fn as_text(turns: &[Turn]) -> String {
    let turn = |turn: &Turn| format!("{} · {}\n{}\n", turn.speaker, clock(turn.at), turn.paragraphs.join("\n"));
    turns.iter().map(turn).collect::<Vec<_>>().join("\n")
}

/// A summary to paste somewhere else, with the person's own notes where they're shown.
fn as_markdown(title: &str, lines: &[weave::Line]) -> String {
    let mut text = format!("# {title}\n");
    for line in lines {
        text += &match line.kind {
            weave::Kind::Heading => format!("\n## {}\n", line.text),
            weave::Kind::Item(depth) => format!("{}- {}\n", "  ".repeat(depth), line.text),
            weave::Kind::Text => format!("{}\n", line.text),
        };
    }
    text
}

fn turn_on() -> gpui::Stateful<Div> {
    button("others-on", "Turn on", false)
        .on_click(|_, _, _| crate::onboarding::open_settings(meeting_bar::AUDIO_SETTINGS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings_window::{WIDTH, notes};

    #[test]
    fn a_search_shows_where_the_word_was_said() {
        let dir = std::env::temp_dir().join(format!("loudpaper-excerpt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Meeting 2026-12-12 05.23.md");
        std::fs::write(
            &file,
            "# Call\n\n**Ravi** · 0:42\nTheek hai. Aur kuch guests ko Reminder do baar ja raha hai.\n",
        )
        .unwrap();
        let meeting = notes::Meeting::read(&file, None);
        let (text, bold) = excerpt(&meeting, "reminder twice").expect("it was said");
        assert_eq!(
            (text.as_str(), &text[bold[0].clone()]),
            ("Ravi, 0:42: “…Aur kuch guests ko Reminder do baar ja raha hai.”", "Reminder")
        );
        assert_eq!(excerpt(&meeting, "invoice"), None);
        assert_eq!(excerpt(&meeting, " "), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_summary_is_copied_as_it_is_shown() {
        let lines =
            weave::weave("## Plan\n- **Ravi:** ship the new photos", &["tell Elif which photos ship".to_string()]);
        assert_eq!(
            as_markdown("Call", &lines),
            "# Call\n\n## Plan\n- Ravi: ship the new photos\n- tell Elif which photos ship\n"
        );
    }

    #[test]
    fn the_window_has_room_for_both_sides_of_a_call_as_it_opens() {
        const { assert!(WIDTH - SIDE_WIDTH >= ROOM_FOR_LIVE) };
    }
}
