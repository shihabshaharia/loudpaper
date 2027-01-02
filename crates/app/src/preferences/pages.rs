// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! How the Settings pages are drawn.

use super::{
    Choosing, LIT_FOR, Page, Preferences, SETTINGS, Went, find,
    licences::{Licence, Piece},
    matching,
};
use crate::scroll_bar::scroll_bar;
use crate::{
    ai_apps,
    fetch::{self, Pack},
    gemini::{self, Adding},
    kept_audio,
    local_notes::{self, Writer},
    login_item::State,
    look::{
        CARD, CHOSEN, CLAY, HAIRLINE, INK, INK_BODY, INK_QUIET, Icon, LINE, Logo, PAGE, Press, RED, SIDE, SOFT, SOFTER,
        TYPING, YOURS, app_icon, button, icon, key, logo, rgb, rgba, switch,
    },
    meetings_window::parts::{SIDE_WIDTH, backdrop, focus_on, handle, icon_button, over, quiet, raised, title},
    meetings_window::{app_sign, field::TextField},
    mic::Kind,
    onboarding::{KEYBOARD_SETTINGS, language_name as name, open_settings},
    own_ai::{self, Trying},
    quieter::{self, Out},
    quitting, settings,
    shortcut::recording::Asking,
    store,
    updates::{self, News},
    word_list,
};
use gpui::{
    Anchor, Animation, AnimationExt, AnyElement, App, Context, Div, ElementId, Entity, Focusable, FontWeight,
    MouseButton, Pixels, SharedString, Stateful, Window, anchored, canvas, div, list, prelude::*, px,
};
use voice_core::{
    Language,
    hold::TalkKey,
    onboarding::Permission,
    output::Format,
    settings::{AUDIO_DAYS, English, Look, OtherSound, OwnAi, QUIET_TO, REMIND_MINUTES, Tidy},
};

/// This computer, as one that tidies.
const THIS_ONE: &str = if cfg!(windows) { "This PC" } else { "This Mac" };
/// Whose microphone is used where none is chosen.
const OWN_CHOICE: &str = if cfg!(windows) { "Windows’ own choice" } else { "the Mac’s own choice" };
const LOGIN_SETTINGS: &str = "x-apple.systempreferences:com.apple.LoginItems-Settings.extension";
/// Opened in the browser when its button is clicked.
pub const REPORT: &str = concat!(
    "https://github.com/shihabshaharia/loudpaper/issues/new?body=",
    "What%20I%20did%3A%0A%0AWhat%20happened%3A%0A%0ALoudpaper%20",
    env!("CARGO_PKG_VERSION")
);
/// Every version and what changed in it, newest first.
pub const WHATS_NEW: &str = "https://loudpaper.oclasp.com/new";
/// The widest the rows get.
const ROWS: f32 = 640.;

type Cx<'a> = Context<'a, Preferences>;

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        let wide = f32::from(window.viewport_size().width) - SIDE_WIDTH;
        let mut body = match self.page {
            Page::General => self.general(cx),
            Page::Dictation => self.dictation(window, cx),
            Page::Sound => self.sound(cx),
            Page::Meetings => self.meetings(cx),
            Page::Words => self.words_page(window, cx),
            Page::Apps => self.apps(cx),
            Page::Licences => self.licences(cx),
            // a long read, drawn a piece at a time
            Page::Licence(_) => Vec::new(),
        };
        if let Some(why) = self.problem.clone() {
            // right under the title, or the field it's about
            let words = self.page == Page::Words;
            body.insert(
                body.len().min(if words { 3 } else { 1 }),
                div()
                    .when(words, |d| d.mt(px(-14.)))
                    .text_size(px(13.))
                    .text_color(rgb(RED))
                    .child(SharedString::from(why))
                    .into_any_element(),
            );
        }
        let close = self.choosing.is_some().then(|| {
            backdrop(
                "close-list",
                false,
                cx.listener(|this, _, _, cx| {
                    this.choosing = None;
                    cx.notify();
                }),
            )
        });
        let sides = px(if wide < 560. { 20. } else { 48. });
        let body = div().w_full().max_w(px(ROWS)).mx_auto().flex().flex_col().gap(px(24.)).pb(px(40.)).children(body);
        let shown = match self.page {
            Page::Licence(licence) => self.reading(licence, sides),
            _ => div()
                .id("settings-page")
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(12.))
                .px(sides)
                .child(body)
                .child(scroll_bar("settings-bar", &self.scroll))
                .into_any_element(),
        };
        div()
            .id("settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .flex()
            .bg(rgb(PAGE))
            .child(self.side(false, cx))
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(handle(div())).child(shown))
            .children(close)
    }
}

/// How a choice of minutes before a meeting is shown.
fn remind_name(minutes: u32) -> String {
    match minutes {
        0 => "Don’t remind".into(),
        1 => "1 minute before".into(),
        minutes => format!("{minutes} minutes before"),
    }
}

/// Rows in a white box, under what they're about.
fn group(about: &'static str, rows: Vec<Div>) -> AnyElement {
    let line = || div().h(px(1.)).mx(px(16.)).bg(rgba(HAIRLINE));
    let mut list = div().flex().flex_col().bg(rgb(CARD)).border_1().border_color(rgba(LINE)).rounded(px(14.));
    for (n, row) in rows.into_iter().enumerate() {
        list = list.when(n > 0, |d| d.child(line())).child(row);
    }
    let about = (!about.is_empty()).then(|| {
        div().pl(px(2.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(rgb(INK_BODY)).child(about)
    });
    div().flex().flex_col().gap(px(8.)).children(about).child(list).into_any_element()
}

/// What a setting is, what to know about it, and what it's set with.
fn row(what: impl Into<SharedString>, note: impl Into<SharedString>, with: impl IntoElement) -> Div {
    let note = note.into();
    let note = (!note.is_empty()).then(|| quiet(note).text_size(px(13.)).line_height(px(18.)));
    let what = what.into();
    let lit = find::is_lit(&what).then(lit);
    div()
        .relative()
        .children(lit)
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(56.))
        .px(px(16.))
        .py(px(8.))
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.)).child(what).children(note))
        .child(with)
}

/// Behind the row of a setting that was looked for, going out by itself. It has the page scroll to it.
fn lit() -> AnyElement {
    let place = canvas(
        |bounds, window, _| {
            if find::is_at(bounds.top()) {
                window.refresh();
            }
        },
        |_, _, _, _| {},
    );
    div()
        .absolute()
        .inset_0()
        .rounded(px(13.))
        .bg(rgba(YOURS))
        .child(place.size_full())
        .with_animation("lit", Animation::new(LIT_FOR), |lit, part| {
            // stays, then goes
            lit.opacity(((1. - part) * 2.5).min(1.))
        })
        .into_any_element()
}

/// The line round a field: in colour while it's typed in.
fn edge(field: &Entity<TextField>, window: &Window, cx: &App) -> gpui::Rgba {
    if field.read(cx).focus_handle(cx).is_focused(window) { rgb(TYPING) } else { rgba(LINE) }
}

fn head(text: &'static str) -> AnyElement {
    title(text, 30.).into_any_element()
}

/// Right under a title.
fn under(text: &'static str) -> AnyElement {
    quiet(text).mt(px(-14.)).line_height(px(20.)).into_any_element()
}

/// One of the things to choose from, ticked when it's chosen.
fn option(
    id: impl Into<ElementId>,
    what: impl Into<SharedString>,
    note: impl Into<SharedString>,
    chosen: bool,
) -> Stateful<Div> {
    let note = note.into();
    let note = (!note.is_empty()).then(|| quiet(note).text_size(px(12.)).line_height(px(16.)));
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(9.))
        .min_h(px(32.))
        .px(px(10.))
        .py(px(5.))
        .rounded(px(8.))
        .press()
        .hover(|style| style.bg(rgba(SOFT)))
        .child(div().flex_1().min_w_0().flex().flex_col().child(div().truncate().child(what.into())).children(note))
        .child(icon(Icon::Check, 14., CLAY).opacity(if chosen { 1. } else { 0. }))
}

/// The model that reads English, and what it's better at.
fn english_name(model: English) -> (&'static str, &'static str) {
    match model {
        English::Cohere => ("Cohere Nano", "Quicker, less memory, better in noise"),
        English::Parakeet => (
            "Parakeet v2",
            if fetch::here(Pack::Parakeet) { "The one before" } else { "The one before, a 662 MB download" },
        ),
    }
}

fn letters(language: Language, format: Format) -> &'static str {
    match (format, language) {
        (Format::Roman, _) => "English letters",
        (Format::Unicode, Language::Hindi) => "Hindi letters",
        (Format::Unicode, _) => "Bangla letters",
        (Format::Bijoy, _) => "Bijoy",
        (Format::KrutiDev, _) => "Kruti Dev",
    }
}

fn look_name(look: Look) -> &'static str {
    match look {
        Look::System if cfg!(windows) => "Same as Windows",
        Look::System => "Same as the Mac",
        Look::Light => "Light",
        Look::Dark => "Dark",
    }
}

/// How a permission stands.
fn allowed(words: &'static str) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .text_size(px(13.))
        .text_color(rgb(INK_QUIET))
        .child(icon(Icon::Check, 14., CLAY))
        .child(words)
        .into_any_element()
}

impl Preferences {
    /// The side of the window in Settings: the way out at the top, then its pages. `ai`: on the one for AI apps, which
    /// the window draws itself.
    pub fn side(&self, ai: bool, cx: &mut Cx) -> Div {
        let line = |id: &'static str, shape: Icon, label: &'static str, on: bool| {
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
                .when(on, |d| d.bg(rgba(CHOSEN)).font_weight(FontWeight::SEMIBOLD))
                .when(!on, |d| d.hover(|style| style.bg(rgba(SOFTER))))
                .child(icon(shape, 16., if on { CLAY } else { INK_QUIET }))
                .child(label)
        };
        let page = |id: &'static str, to: Page, cx: &mut Cx| {
            let on = match self.page {
                Page::Apps => to == Page::Dictation,
                Page::Licences | Page::Licence(_) => to == Page::General,
                page => page == to,
            };
            line(id, to.icon(), to.name(), on && !ai).on_click(cx.listener(move |this, _, window, cx| {
                cx.emit(Went::Here);
                this.go(to, window, cx);
            }))
        };
        let typed = !self.search.read(cx).text().trim().is_empty();
        let back = div()
            .id("settings-back")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(34.))
            .mx(px(10.))
            .pl(px(9.))
            .pr(px(7.))
            .rounded(px(10.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(crate::look::LINE_POINTED))
            .press()
            .hover(|style| style.border_color(rgb(INK_QUIET)))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Went::Back)))
            .child(icon(Icon::Left, 14., INK))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("Back to {}", self.back_to)),
            )
            .child(
                key("esc")
                    .px(px(6.))
                    .py(px(0.))
                    .rounded(px(5.))
                    .text_size(px(11.))
                    .line_height(px(17.))
                    .text_color(rgb(INK_BODY)),
            );
        div()
            .w(px(SIDE_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(SIDE))
            .border_r_1()
            .border_color(rgba(HAIRLINE))
            .child(handle(div()))
            .child(back)
            .child(self.search_field(cx))
            .child(if typed {
                self.results(cx)
            } else {
                let pages = [Page::General, Page::Dictation, Page::Sound, Page::Words, Page::Meetings];
                let ids =
                    ["settings-general", "settings-dictation", "settings-sound", "settings-words", "settings-meetings"];
                let pages = pages.into_iter().zip(ids).filter(|(to, _)| crate::MEETINGS || *to != Page::Meetings);
                let pages = pages.map(|(to, id)| page(id, to, cx)).collect::<Vec<_>>();
                let apps = line("settings-ai", Icon::Sparkles, "AI", ai)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Went::ToAiApps)));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px(px(10.))
                    .children(pages)
                    .children(crate::MEETINGS.then_some(apps))
                    .into_any_element()
            })
    }

    /// The box to look for a setting in.
    fn search_field(&self, cx: &mut Cx) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .mx(px(10.))
            .mt(px(12.))
            .mb(px(10.))
            .px(px(9.))
            .rounded(px(9.))
            .bg(rgba(SOFTER))
            .text_size(px(14.))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, focus_on(&self.search, cx))
            .on_key_down(cx.listener(Self::search_key))
            .child(icon(Icon::Search, 14., INK_QUIET))
            .child(div().flex_1().min_w_0().child(self.search.clone()))
    }

    /// The settings that have what's typed, in place of the pages.
    fn results(&self, cx: &mut Cx) -> AnyElement {
        let found = matching(self.search.read(cx).text());
        if found.is_empty() {
            return quiet("No setting has that").px(px(18.)).py(px(6.)).text_size(px(13.)).into_any_element();
        }
        let lines = found.into_iter().enumerate().map(|(at, n)| {
            let setting = &SETTINGS[n];
            let on = at == self.chosen;
            let page = quiet(setting.page.map_or("AI", Page::name)).text_size(px(12.)).line_height(px(16.));
            div()
                .id(("setting", n))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(8.))
                .press()
                .when(on, |d| d.bg(rgba(CHOSEN)))
                .when(!on, |d| d.hover(|style| style.bg(rgba(SOFTER))))
                .child(icon(setting.icon(), 16., if on { CLAY } else { INK_QUIET }))
                .child(div().flex_1().min_w_0().child(div().truncate().child(setting.title)).child(page))
                .on_click(cx.listener(move |this, _, window, cx| this.show(n, window, cx)))
        });
        div()
            .id("settings-found")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.))
            .px(px(10.))
            .pb(px(10.))
            .children(lines)
            .into_any_element()
    }

    /// A button that says what's chosen, and the list it opens.
    fn select(
        &self,
        id: impl Into<ElementId>,
        chosen: impl Into<SharedString>,
        what: Choosing,
        options: impl FnOnce(&mut Cx) -> Vec<Stateful<Div>>,
        cx: &mut Cx,
    ) -> Div {
        let open = self.choosing.as_ref() == Some(&what);
        let button = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(30.))
            .max_w(px(240.))
            .pl(px(12.))
            .pr(px(8.))
            .rounded_full()
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .press()
            .hover(|style| style.border_color(rgba(crate::look::LINE_POINTED)))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(what.clone(), cx)))
            .child(div().min_w_0().truncate().child(chosen.into()))
            .child(icon(Icon::Down, 14., INK_QUIET));
        div().relative().flex_none().child(button).children(open.then(|| self.list(options(cx), true)))
    }

    /// What's chosen from, under the button that opened it, or over it where there's no room.
    fn list(&self, options: Vec<Stateful<Div>>, at_right: bool) -> Div {
        let list = raised(14.)
            .id("choices")
            .min_w(px(210.))
            .max_w(px(320.))
            .max_h(px(360.))
            .overflow_y_scroll()
            .p(px(5.))
            .text_size(px(14.))
            .children(options);
        let corner = if at_right { Anchor::TopRight } else { Anchor::TopLeft };
        let placed = over(anchored().anchor(corner).snap_to_window_with_margin(px(10.)).child(list));
        div().absolute().top(px(35.)).when(at_right, |d| d.right_0()).when(!at_right, |d| d.left_0()).child(placed)
    }

    fn general(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let now = self.saved.look;
        let looks = |cx: &mut Cx| {
            Look::ALL
                .into_iter()
                .enumerate()
                .map(|(n, look)| {
                    option(("look", n), look_name(look), "", look == now).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.choosing = None;
                            this.change(cx, |s| s.look = look);
                        },
                    ))
                })
                .collect()
        };
        let mut first = vec![row("Look", "", self.select("look", look_name(now), Choosing::Look, looks, cx))];
        first.extend(self.at_login.map(|state| {
            let what = if cfg!(windows) { "Open when Windows starts" } else { "Open when the Mac starts" };
            if state == State::Blocked {
                let (says, there, place) = match cfg!(windows) {
                    true => {
                        ("Open Settings", "Turned off in Windows Settings, under Startup", "ms-settings:startupapps")
                    }
                    false => {
                        ("Open System Settings", "Turned off in System Settings, under Login Items", LOGIN_SETTINGS)
                    }
                };
                let open = button("login-items", says, false).on_click(move |_, _, _| open_settings(place));
                return row(what, there, open);
            }
            let on = state == State::On;
            let change = cx.listener(move |this, _, _, cx| this.open_at_login(!on, cx));
            let note = "";
            row(what, note, switch("at-login", on).on_click(change))
        }));
        let microphone = match self.checks.microphone {
            Permission::Allowed => allowed("Allowed"),
            Permission::NotAsked => button("allow-microphone", "Allow", false)
                .on_click(cx.listener(|this, _, _, _| this.allow_microphone()))
                .into_any_element(),
            Permission::Blocked => button("allow-microphone", "Turn on", false)
                .on_click(cx.listener(|this, _, _, _| this.allow_microphone()))
                .into_any_element(),
        };
        let pasting = if self.checks.pasting {
            allowed("Allowed")
        } else {
            button("allow-pasting", "Turn on", false)
                .on_click(cx.listener(|this, _, _, _| this.allow_pasting()))
                .into_any_element()
        };
        let lands = match crate::onboarding::is_added_to_a_list() {
            true => "So your words land where the cursor is. macOS calls it System & App Protection Override",
            false => "So your words land where the cursor is",
        };
        let other_side = match self.other_side {
            0 => allowed("Allowed"),
            1 => button("allow-audio", "Turn on", false)
                .on_click(|_, _, _| open_settings(crate::meeting_bar::AUDIO_SETTINGS))
                .into_any_element(),
            _ => quiet("Asked at your first meeting").flex_none().text_size(px(13.)).into_any_element(),
        };
        const OWN: &str = concat!("You have ", env!("CARGO_PKG_VERSION"));
        let versions = match self.news {
            News::Unknown | News::Looking => OWN.to_string(),
            News::Current => format!("{OWN}, the newest"),
            News::New(version) => format!("{OWN}. {version} is out"),
            News::Getting(version) => format!("{OWN}. {version} is on its way"),
            News::Ready(version) => format!("{OWN}. {version} is ready, and goes in place when Loudpaper restarts"),
            News::NoAnswer => format!("{OWN}. Couldn’t check for a newer one: try again later"),
        };
        let newer = match self.news {
            News::New(version) => button("versions", "Get it", true).on_click(move |_, _, _| updates::get(version)),
            News::Ready(_) => button("versions", "Restart to update", true).on_click(|_, _, _| quitting::restart()),
            News::Getting(_) => button("versions", "Downloading…", false),
            News::Looking => button("versions", "Checking…", false),
            _ => button("versions", "Check now", false).on_click(cx.listener(|this, _, _, cx| {
                updates::look(true);
                this.news = updates::news();
                cx.notify();
            })),
        };
        let tells = switch("tell-updates", self.saved.look_for_updates).on_click(cx.listener(|this, _, _, cx| {
            this.change(cx, |s| s.look_for_updates = !s.look_for_updates);
            if !this.saved.updates_itself() {
                updates::not_by_itself();
            }
        }));
        let itself = switch("update-itself", self.saved.auto_update).on_click(cx.listener(|this, _, _, cx| {
            this.change(cx, |s| s.auto_update = !s.auto_update);
            if !this.saved.auto_update {
                updates::not_by_itself();
            }
        }));
        let asks = switch("ask-feedback", self.saved.ask_feedback)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.ask_feedback = !s.ask_feedback)));
        let mut about = vec![
            row(
                "Something wrong?",
                "Opens GitHub. Anyone can read what you write there",
                button("report", "Report a problem", false).on_click(|_, _, _| open_settings(REPORT)),
            ),
            row(
                "Ask how it went",
                "A thumbs up or down after some dictations and under summaries. Nothing is sent by itself",
                asks,
            ),
        ];
        // the Store brings its own
        let updates = (!store::is_from_store()).then(|| {
            group(
                "Updates",
                vec![
                    row("New versions", versions, newer),
                    row(
                        "Look for new versions",
                        "Once a day, on GitHub, which counts it. Nothing about you is sent",
                        tells,
                    ),
                    row(
                        "Update by itself",
                        "Downloads a new version, and puts it in place the next time Loudpaper restarts",
                        itself,
                    ),
                ],
            )
        });
        about.push(row(
            find::ABOUT,
            "© 2026 Shihab Shaharia. Free software, under the GNU AGPL v3. English speech models: Cohere Transcribe 2.0 Nano, Apache 2.0, and Parakeet TDT 0.6B v2 by NVIDIA, CC BY 4.0",
            div()
                .flex()
                .gap(px(8.))
                .child(button("whats-new", "What’s new", false).on_click(|_, _, _| open_settings(WHATS_NEW)))
                .child(
                    button("licences", "Licences", false)
                        .on_click(cx.listener(|this, _, window, cx| this.go(Page::Licences, window, cx))),
                ),
        ));
        vec![
            head("General"),
            group("", first),
            group(
                "Permissions",
                // Windows asks for no more than this one
                match cfg!(windows) {
                    true => vec![row("Microphone", "So Loudpaper can hear you", microphone)],
                    false => vec![
                        row("Microphone", "So Loudpaper can hear you", microphone),
                        row("Accessibility", lands, pasting),
                        row("System audio", "So meeting notes include the other side", other_side),
                    ],
                },
            ),
        ]
        .into_iter()
        .chain(updates)
        .chain([group("About", about)])
        .collect()
    }

    fn licences(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let rows = Licence::ALL.into_iter().enumerate().map(|(n, licence)| {
            let read = button("read", "Read", false)
                .on_click(cx.listener(move |this, _, window, cx| this.go(Page::Licence(licence), window, cx)));
            // one button for each row: they're told apart by what's around them
            row(licence.name(), licence.note(), div().id(("licence", n)).flex_none().child(read))
        });
        vec![
            head("Licences"),
            under("Loudpaper is free software, made with the work of many others. These are everyone’s terms."),
            group("", rows.collect()),
        ]
    }

    /// A licence, whole. Only the pieces in view are drawn: some run to thousands of lines.
    fn reading(&self, licence: Licence, sides: Pixels) -> AnyElement {
        let pieces = self.reading.clone();
        list(self.reading_scroll.clone(), move |n, _, _| {
            let piece = match n.checked_sub(1).and_then(|n| pieces.get(n)) {
                None => title(licence.name(), 24.).pt(px(12.)).pb(px(18.)),
                Some(Piece::Heading(text)) => {
                    div().pt(px(12.)).pb(px(8.)).font_weight(FontWeight::MEDIUM).child(text.clone())
                }
                Some(Piece::Text(text)) => {
                    let text = div().text_color(rgb(INK_BODY)).child(text.clone());
                    text.pb(px(12.)).text_size(px(13.)).line_height(px(20.))
                }
            };
            let last = n == pieces.len();
            let piece = div().w_full().max_w(px(ROWS)).mx_auto().when(last, |d| d.pb(px(40.))).child(piece);
            div().w_full().px(sides).child(piece).into_any_element()
        })
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn dictation(&self, window: &Window, cx: &mut Cx) -> Vec<AnyElement> {
        let keys = |keys: &'static str| div().flex().flex_none().gap(px(4.)).children(keys.split('+').map(key));
        let talk = self.saved.talk_key;
        let talk_keys = |cx: &mut Cx| {
            let mut keys = crate::onboarding::talk_keys();
            // theirs from before, such as a right Ctrl not pressed since the app opened
            if cfg!(windows) && !keys.contains(&talk) {
                keys.push(talk);
            }
            let own = !keys.contains(&talk);
            keys.into_iter()
                .enumerate()
                .map(|(n, choice)| {
                    option(("talk-key", n), choice.name(), "", talk == choice).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.choosing = None;
                            this.change(cx, |s| s.talk_key = choice);
                        },
                    ))
                })
                .chain(crate::shortcut::hears_all().then(|| {
                    let note = if own { talk.name() } else { "Press the one you want" };
                    option("talk-key-own", "Your own", note, own).on_click(cx.listener(|this, _, _, cx| {
                        this.choosing = None;
                        this.asking = Some(Asking::begin());
                        cx.notify();
                    }))
                }))
                .collect()
        };
        let choose = self.select("talk-key", talk.name(), Choosing::TalkKey, talk_keys, cx);
        let hold = match talk {
            _ if let Some(asking) = &self.asking => {
                let stop = button("stop-asking", "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
                    Asking::stop(&mut this.asking);
                    cx.notify();
                }));
                let note = asking.why.clone().unwrap_or("One key, or a few together. Esc cancels".into());
                row("Press the key you want to hold", note, stop)
            }
            TalkKey::Fn if !self.checks.fn_key_free => {
                let open =
                    button("keyboard", "Keyboard settings", false).on_click(|_, _, _| open_settings(KEYBOARD_SETTINGS));
                let both = div().flex().flex_none().items_center().gap(px(10.)).child(open).child(choose);
                let note = "Let go, and it types. Emoji opens too? Set this key to “Do Nothing”";
                row("Hold to talk", note, both)
            }
            _ => row("Hold to talk", "Let go, and it types", choose),
        };
        let again = format!("Same key, with Space. {} or Return stops", talk.name());
        let word = &self.saved.wake_word;
        let typed = div()
            .flex()
            .items_center()
            .w(px(122.))
            .h(px(30.))
            .px(px(12.))
            .rounded_full()
            .bg(rgb(CARD))
            .border_1()
            .border_color(edge(&self.wake_word, window, cx))
            .text_size(px(13.))
            .cursor_text()
            // all of the box, not only the line of text in it
            .on_mouse_down(MouseButton::Left, focus_on(&self.wake_word, cx))
            .child(self.wake_word.clone());
        let on = self.saved.wake_word_on;
        let listens = switch("wake-word", on).on_click(cx.listener(|this, _, window, cx| {
            // a name typed just before counts
            this.save_wake_word(window, cx);
            this.change(cx, |s| s.wake_word_on = !s.wake_word_on);
        }));
        let wake = div().flex().flex_none().items_center().gap(px(10.)).child(typed).child(listens);
        let wake_note = format!("“{word}, send it.” The mic stays on for this");
        vec![
            head("Dictation"),
            group(
                "Start talking",
                vec![hold, row("Hands-free", again, keys(talk.hands_free())), row("Wake word", wake_note, wake)],
            ),
            group("Languages", self.language_rows(cx)),
            group("Before it types", vec![self.tidy_row(cx)]),
        ]
    }

    fn sound(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let sounds = switch("sounds", self.saved.sounds)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.sounds = !s.sounds)));
        let note = match crate::MEETINGS {
            true => "When you start, stop and tick off. Off during meetings",
            false => "When you start and stop",
        };
        vec![head("Sound"), group("What it hears", vec![self.microphone_row(cx)])]
            .into_iter()
            // TODO(windows): see quieter.rs
            .chain((!cfg!(windows)).then(|| group("While you dictate", self.other_sound_rows(cx))))
            .chain([group("Loudpaper’s own", vec![row("Sounds", note, sounds)])])
            .collect()
    }

    /// Who tidies what's dictated. Gemini is chosen here by itself: a key given for meetings doesn't turn it on.
    fn tidy_row(&self, cx: &mut Cx) -> Div {
        let now = self.saved.tidy;
        let here = crate::fetch::here(crate::fetch::Pack::Summaries);
        let coming = crate::fetch::fetcher().map(crate::fetch::Fetcher::status).unwrap_or_default();
        let note = match now {
            Tidy::Off => "Fixes slips and repeated words, in English only".to_string(),
            Tidy::Gemini => {
                "English only. What you dictate goes to Google as text, except into password fields. With a \
                             free key, Google may use it. If it’s slow or you’re offline, your words are typed as said"
                    .into()
            }
            Tidy::Claude => {
                "English only. What you dictate goes to Anthropic as text, except into password fields, and counts \
                 towards your Claude plan’s limits. If it’s slow or you’re offline, your words are typed as said"
                    .into()
            }
            Tidy::Mac if here => {
                "English only. Takes a second or two more, and 3.3 GB of memory while you dictate".into()
            }
            Tidy::Mac => match coming.line() {
                Some(line) => format!("Works once its model is here. Downloading ({line})"),
                None => "Works once its 3.3 GB model is here".into(),
            },
        };
        let says = match now {
            Tidy::Off => "Off",
            Tidy::Gemini => "Gemini",
            Tidy::Claude => "Claude",
            Tidy::Mac => THIS_ONE,
        };
        let options = move |cx: &mut Cx| {
            let gemini = match gemini::key() {
                Some(_) => "Your own key. Your words go to Google",
                None => "Add your own key first",
            };
            let mac = if here { "Nothing leaves it" } else { "Nothing leaves it. A 3.3 GB download" };
            let claude = match own_ai::program(OwnAi::Claude) {
                Some(_) => "On your plan. Words go to Anthropic",
                None if cfg!(windows) => "Needs Claude Code on this PC. Click to get it",
                None => "Needs Claude Code on this Mac. Click to get it",
            };
            let all = [
                (Tidy::Off, "Off", ""),
                (Tidy::Claude, "Claude", claude),
                (Tidy::Gemini, "Gemini", gemini),
                (Tidy::Mac, THIS_ONE, mac),
            ];
            all.into_iter()
                .enumerate()
                .map(|(n, (by, name, note))| {
                    option(("tidy", n), name, note, by == now)
                        .on_click(cx.listener(move |this, _, window, cx| this.tidy_with(by, window, cx)))
                })
                .collect()
        };
        row("Tidy grammar and punctuation", note, self.select("tidy", says, Choosing::Tidy, options, cx))
    }

    fn tidy_with(&mut self, by: Tidy, window: &mut Window, cx: &mut Cx) {
        self.choosing = None;
        if by == Tidy::Claude && own_ai::program(OwnAi::Claude).is_none() {
            open_settings(own_ai::get(OwnAi::Claude));
            return cx.notify();
        }
        if by == Tidy::Gemini && gemini::key().is_none() {
            // that's where a key is added
            self.go(Page::Meetings, window, cx);
            return self.ask_for_key(cx);
        }
        self.change(cx, |s| s.tidy = by);
    }

    fn microphone_row(&self, cx: &mut Cx) -> Div {
        let chosen = self.saved.microphone.as_ref();
        let plugged_in = chosen.and_then(|name| self.microphones.iter().find(|m| m.name == *name));
        let note = match (chosen, plugged_in) {
            (Some(_), Some(used)) => used.note().unwrap_or_default().to_string(),
            (Some(_), None) => format!("Not plugged in, so {OWN_CHOICE} is used"),
            (None, _) => match &self.default_microphone {
                Some(used) => format!("{}, {OWN_CHOICE}", used.label()),
                None => "There’s none".into(),
            },
        };
        let says = chosen.map_or("Auto".to_string(), |name| plugged_in.map_or(name.clone(), |m| m.label().to_string()));
        let options = |cx: &mut Cx| {
            let auto = option(
                "mic-auto",
                "Auto",
                if cfg!(windows) { "Windows’ own choice" } else { "The Mac’s own choice" },
                chosen.is_none(),
            )
            .on_click(cx.listener(|this, _, _, cx| this.use_microphone(None, cx)));
            let each = self.microphones.iter().enumerate().map(|(n, m)| {
                let name = m.name.clone();
                option(("mic", n), m.label().to_string(), m.note().unwrap_or_default(), chosen == Some(&m.name))
                    .on_click(cx.listener(move |this, _, _, cx| this.use_microphone(Some(name.clone()), cx)))
            });
            [auto].into_iter().chain(each).collect()
        };
        row("Microphone", note, self.select("microphone", says, Choosing::Microphone, options, cx))
    }

    /// Turning music, videos and calls down during a dictation. How, and a try of it, only once it's wanted.
    fn other_sound_rows(&self, cx: &mut Cx) -> Vec<Div> {
        let now = self.saved.other_sound;
        let what_name = |does| match does {
            OtherSound::Leave => "Leave it alone",
            OtherSound::Quieter => "Make it quieter",
            OtherSound::Silent => "Silence it",
        };
        let choices = |cx: &mut Cx| {
            let each = OtherSound::ALL.into_iter().enumerate();
            each.map(|(n, does)| {
                option(("other-sound", n), what_name(does), "", does == now).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.choosing = None;
                        this.change(cx, |s| s.other_sound = does);
                    },
                ))
            })
            .collect()
        };
        let chosen = self.saved.microphone.as_ref();
        let used = chosen.and_then(|name| self.microphones.iter().find(|m| m.name == *name));
        let bluetooth = used.or(self.default_microphone.as_ref()).is_some_and(|m| m.kind == Kind::Bluetooth);
        let note = match &self.speaker {
            _ if now == OtherSound::Leave => "Music, videos and calls can go quiet while you talk".to_string(),
            Out::Fixed(name) => format!("{name} has a volume only its own buttons change, so it stays as it is"),
            _ if bluetooth => {
                "Not in the headphones whose microphone you’re using: they change their volume then".into()
            }
            _ => "Music, videos and calls. It comes back when you stop".into(),
        };
        let mut rows = vec![row(
            "Other sound",
            note,
            self.select("other-sound", what_name(now), Choosing::OtherSound, choices, cx),
        )];
        if now == OtherSound::Leave {
            return rows;
        }
        if now == OtherSound::Quieter {
            let to = self.saved.quiet_to;
            let amounts = |cx: &mut Cx| {
                QUIET_TO
                    .into_iter()
                    .map(|share| {
                        option(("quiet-to", share as usize), format!("{share}%"), "", share == to).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.choosing = None;
                                this.change(cx, |s| s.quiet_to = share);
                            }),
                        )
                    })
                    .collect()
            };
            let select = self.select("quiet-to", format!("{to}%"), Choosing::QuietTo, amounts, cx);
            rows.push(row("How quiet", "Of the volume you had", select));
        }
        let headphones = switch("not-in-headphones", self.saved.not_in_headphones)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.not_in_headphones = !s.not_in_headphones)));
        rows.push(row("Leave it alone in headphones", "The microphone doesn’t hear those", headphones));
        let hear = button("try-quieter", "Try it", false).on_click(|_, _, _| quieter::try_it());
        rows.push(row("Hear what it does", "Play something first. It goes down for two seconds, then back", hear));
        rows
    }

    fn language_rows(&self, cx: &mut Cx) -> Vec<Div> {
        let chosen = self.saved.languages().to_vec();
        let names = chosen.iter().map(|l| name(*l)).collect::<Vec<_>>().join(", ");
        let output = &self.saved.output;
        let fetching = fetch_note(&chosen);
        let note = match chosen.as_slice() {
            _ if !fetching.is_empty() => fetching.as_str(),
            [_, _, ..] => "Each extra one uses more memory",
            _ => "",
        };
        let options = |cx: &mut Cx| {
            let each = Language::ALL.into_iter().enumerate();
            each.map(|(n, language)| {
                option(("language", n), name(language), "", chosen.contains(&language))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_language(language, cx)))
            })
            .collect()
        };
        let mut rows = vec![row("You speak", note, self.select("languages", names, Choosing::Languages, options, cx))];
        if chosen.contains(&Language::English) {
            let now = self.saved.english;
            let options = |cx: &mut Cx| {
                let each = English::ALL.into_iter().enumerate();
                each.map(|(n, model)| {
                    let (name, note) = english_name(model);
                    option(("english", n), name, note, model == now).on_click(cx.listener(move |this, _, _, cx| {
                        this.choosing = None;
                        this.change(cx, |s| s.english = model);
                    }))
                })
                .collect()
            };
            let select = self.select("english", english_name(now).0, Choosing::English, options, cx);
            rows.push(row("English is read by", "", select));
        }
        for (language, format) in [(Language::Bangla, output.bangla), (Language::Hindi, output.hindi)] {
            if chosen.contains(&language) {
                let what = format!("{} is typed in", name(language));
                let note = if format.is_built() {
                    String::new()
                } else {
                    let for_now = letters(language, Format::Unicode);
                    format!("{} isn’t built yet, so it’s typed in {for_now} until it is", letters(language, format))
                };
                rows.push(row(what, note, self.letters(language, None, format, cx)));
            }
        }
        if rows.len() > 1 {
            let note = match output.apps.len() {
                0 => "English letters in one app, their own in another".to_string(),
                1 => "1 app has its own".into(),
                n => format!("{n} apps have their own"),
            };
            let change = button("apps", "Change", false)
                .on_click(cx.listener(|this, _, window, cx| this.go(Page::Apps, window, cx)));
            rows.push(row("Different in some apps", note, change));
        }
        rows
    }

    /// Which letters a language is typed in, in one app or in all without their own.
    fn letters(&self, language: Language, app: Option<String>, now: Format, cx: &mut Cx) -> Div {
        let old = if language == Language::Bangla { Format::Bijoy } else { Format::KrutiDev };
        let id = format!("{} {}", name(language), app.as_deref().unwrap_or_default());
        let what = Choosing::Letters(language, app.clone());
        let options = |cx: &mut Cx| {
            // the older schemes aren't built yet: only shown where one was chosen before
            [Format::Roman, Format::Unicode, old]
                .into_iter()
                .filter(|format| format.is_built() || *format == now)
                .enumerate()
                .map(|(n, format)| {
                    let note = match format {
                        Format::Roman if language == Language::Hindi => "lekin kal subah",
                        Format::Roman => "ami ekhon",
                        Format::Unicode => "",
                        Format::Bijoy => "For SutonnyMJ fonts. Not built yet",
                        Format::KrutiDev => "For Kruti Dev fonts. Not built yet",
                    };
                    let app = app.clone();
                    option(("letters", n), letters(language, format), note, format == now).on_click(
                        cx.listener(move |this, _, _, cx| this.set_letters(language, app.clone(), format, cx)),
                    )
                })
                .collect()
        };
        self.select(SharedString::from(id), letters(language, now), what, options, cx)
    }

    fn apps(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let output = &self.saved.output;
        let speaks = |language| self.saved.languages().contains(&language);
        let line = |app: Option<String>, what: String, bangla: Format, hindi: Format, cx: &mut Cx| {
            let mut both = div().flex().flex_wrap().justify_end().gap(px(10.));
            for (language, format) in [(Language::Bangla, bangla), (Language::Hindi, hindi)] {
                if speaks(language) {
                    both = both.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(quiet(name(language)).text_size(px(13.)))
                            .child(self.letters(language, app.clone(), format, cx)),
                    );
                }
            }
            let remove = match app {
                // in line with the crosses of the others, when there are any
                None if output.apps.is_empty() => None,
                None => Some(div().flex_none().w(px(24.)).into_any_element()),
                Some(app) => Some(
                    cross(format!("remove {app}"))
                        .on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| s.output.remove_app(&app))))
                        .into_any_element(),
                ),
            };
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(54.))
                .pl(px(14.))
                .pr(px(if remove.is_some() { 8. } else { 14. }))
                .py(px(8.))
                .child(div().flex_1().min_w(px(90.)).truncate().child(what))
                .child(both)
                .children(remove)
        };
        let all = line(
            None,
            if output.apps.is_empty() { "All apps" } else { "All other apps" }.into(),
            output.bangla,
            output.hindi,
            cx,
        );
        let own: Vec<_> =
            output.apps.iter().map(|a| line(Some(a.app.clone()), a.app.clone(), a.bangla, a.hindi, cx)).collect();
        let open = match &self.choosing {
            Some(Choosing::NewApp(open)) => Some(open),
            _ => None,
        };
        let list = open.map(|open| {
            let mut options: Vec<_> = open
                .iter()
                .enumerate()
                .map(|(n, app)| {
                    let app = app.clone();
                    option(("app", n), app.clone(), "", false).on_click(cx.listener(move |this, _, _, cx| {
                        this.choosing = None;
                        this.change(cx, |s| s.output.add_app(&app));
                    }))
                })
                .collect();
            if options.is_empty() {
                options.push(option("no-app", "Open the app first", "Then it shows up here", false));
            }
            self.list(options, false)
        });
        let add = icon_button("add-app", Icon::Plus, "Add an app", false).h(px(32.));
        let add = add.on_click(cx.listener(|this, _, _, cx| this.choose_app(cx)));
        let mut page = vec![
            head("Letters in each app"),
            under("Type Bangla or Hindi in English letters in some apps, and in their own in others."),
            group("", vec![all]),
        ];
        if !own.is_empty() {
            page.push(group("These have their own", own));
        }
        page.push(div().flex().child(div().relative().child(add).children(list)).into_any_element());
        page
    }

    fn meetings(&self, cx: &mut Cx) -> Vec<AnyElement> {
        let saved = &self.saved;
        let offers = switch("offers", saved.offer_notes)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.offer_notes = !s.offer_notes)));
        let stops = switch("stops", saved.stop_with_call)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.stop_with_call = !s.stop_with_call)));
        let bar = switch("bar", saved.show_bar)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.show_bar = !s.show_bar)));
        let days = saved.meeting_audio_days;
        let audio_days = |cx: &mut Cx| {
            AUDIO_DAYS
                .into_iter()
                .map(|choice| {
                    option(("audio-days", choice as usize), kept_audio::days_name(choice), "", days == Some(choice))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choosing = None;
                            this.change(cx, |s| s.meeting_audio_days = Some(choice));
                        }))
                })
                .collect()
        };
        let chosen = days.map_or("Choose".into(), kept_audio::days_name);
        let audio = self.select("audio-days", chosen, Choosing::MeetingAudio, audio_days, cx);
        let audio_note = match days {
            None => "Not chosen yet, so none is kept",
            Some(0) => "",
            Some(_) => "So you can listen again. Let the others know",
        };
        let before = saved.remind_before;
        let reminds = |cx: &mut Cx| {
            REMIND_MINUTES
                .into_iter()
                .map(|choice| {
                    option(("remind", choice as usize), remind_name(choice), "", before == choice).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.choosing = None;
                            this.change(cx, |s| s.remind_before = choice);
                        }),
                    )
                })
                .collect()
        };
        let remind = self.select("remind", remind_name(before), Choosing::Remind, reminds, cx);
        let remind_note = match self.calendar {
            Permission::Allowed => "",
            _ => "Connect your calendar first",
        };
        let counts = switch("count-down", saved.count_down)
            .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.count_down = !s.count_down)));
        let counts_note = match self.calendar {
            Permission::Allowed => "For the last 15 minutes before a meeting",
            _ => "Connect your calendar first",
        };
        let left = saved.keep_meeting_audio;
        let keeps = switch("keeps", left > 0).on_click(cx.listener(|this, _, _, cx| {
            this.change(cx, |s| s.keep_meeting_audio = if s.keep_meeting_audio > 0 { 0 } else { kept_audio::MEETINGS });
        }));
        let kept = match left {
            0 => format!(
                "The next {}, to check how they’re read. It stays on this Mac. Let the others know",
                kept_audio::MEETINGS
            ),
            left => format!("{left} left. It stays on this Mac. Let the others know"),
        };
        let stops_note = match saved.stop_with_call {
            true => "It asks first",
            false => "",
        };
        let bar_note = if saved.show_bar { "" } else { "Stop from the menu bar or the Loudpaper window" };
        let (calendar_note, calendar) = match self.calendar {
            Permission::Allowed => (
                calendar_stays(),
                switch("calendar", saved.show_calendar)
                    .on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.show_calendar = !s.show_calendar))),
            ),
            Permission::NotAsked => (
                calendar_stays(),
                button("allow-calendar", "Connect", true)
                    .on_click(cx.listener(|this, _, _, cx| this.allow_calendar(cx))),
            ),
            Permission::Blocked => (
                "Turned off in System Settings. Loudpaper needs full access to read it".to_string(),
                button("allow-calendar", "Turn on", false)
                    .on_click(cx.listener(|this, _, _, cx| this.allow_calendar(cx))),
            ),
        };
        let show = button("notes-folder", "Show in Finder", false)
            .on_click(cx.listener(|this, _, _, cx| this.show_notes_folder(cx)));
        let summaries = switch("summaries", saved.summaries != Some(false)).on_click(cx.listener(|this, _, _, cx| {
            this.change(cx, |s| s.summaries = Some(s.summaries == Some(false)));
        }));
        let summaries_note = summaries_note(saved.summaries != Some(false));
        let mut page = vec![
            head("Meetings"),
            group(
                "Summaries",
                vec![row("Write a summary after each meeting", summaries_note, summaries), self.writer(cx)],
            ),
            group(
                "During a call",
                vec![
                    row(
                        "Offer to take notes when a call begins",
                        "Google Meet, Slack and WhatsApp",
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.))
                            .children([Logo::Meet, Logo::Slack, Logo::WhatsApp].map(|app| logo(app, 16.)))
                            .child(div().ml(px(6.)).child(offers)),
                    ),
                    row("Stop when the call ends", stops_note, stops),
                    row("Show the small bar", bar_note, bar),
                ],
            ),
            group(
                "Calendar",
                vec![
                    row("Show your next meetings on Home", calendar_note, calendar),
                    row("Remind me before a meeting", remind_note, remind),
                    row("Count down in the menu bar", counts_note, counts),
                ],
            ),
            group("Afterwards", vec![row("Keep the sound", audio_note, audio), row("Where notes are kept", "", show)]),
        ];
        // in builds for development only
        if cfg!(debug_assertions) {
            page.push(group("For testing", vec![row("Keep the sound of the next meetings", kept, keeps)]));
        }
        page
    }

    /// Who writes the summaries: their own Claude or Codex, Gemini with their own key, or the model on this Mac.
    fn writer(&self, cx: &mut Cx) -> Div {
        const WHO: &str = "Written by";
        let buttons = |all: Vec<Stateful<Div>>| div().flex().flex_none().gap(px(6.)).children(all);
        let get = || button("get-key", "Get a key", false).on_click(|_, _, _| open_settings(gemini::GET_A_KEY));
        let paste =
            || button("paste-key", "Paste key", false).on_click(cx.listener(|this, _, _, cx| this.paste_key(cx)));
        let ask =
            |label| button("use-gemini", label, false).on_click(cx.listener(|this, _, _, cx| this.ask_for_key(cx)));
        let cancel = button("cancel-key", "Cancel", false).on_click(cx.listener(|this, _, _, cx| {
            this.adding = Adding::No;
            cx.notify();
        }));
        let (writer, key) = (local_notes::writer(), gemini::key());
        let (note, right) = match &self.adding {
            Adding::Checking => ("Asking Google whether the key works…".to_string(), buttons(vec![])),
            Adding::Asked => (gemini::WHAT_GOES.to_string(), buttons(vec![cancel, get(), paste()])),
            Adding::Problem(why) => (why.clone(), buttons(vec![cancel, get(), paste()])),
            Adding::No => match (&self.trying, writer) {
                (Some(Trying { ai, failed: None }), _) => {
                    (format!("Asking {} whether it works…", own_ai::name(*ai)), buttons(vec![]))
                }
                (Some(Trying { failed: Some(why), .. }), _) => (why.clone(), buttons(vec![])),
                (None, Writer::Own(ai)) => {
                    let (name, company) = (own_ai::name(ai), own_ai::company(ai));
                    (format!("{name}, on your plan. The words of your meetings go to {company}"), buttons(vec![]))
                }
                (None, Writer::Gemini) => {
                    let tail = key.as_ref().map(|key| format!(", with your key ending in {}", key.tail()));
                    let note =
                        format!("Gemini, by Google{}. The words of your meetings go there", tail.unwrap_or_default());
                    let remove = button("remove-key", "Remove key", false).on_click(cx.listener(|this, _, _, cx| {
                        this.problem = gemini::remove().err();
                        this.saved = settings::load();
                        cx.notify();
                    }));
                    (note, buttons(vec![ask("Change key"), remove]))
                }
                (None, Writer::Mac) => ("On this Mac. Nothing leaves it".to_string(), buttons(vec![])),
            },
        };
        let line = row(WHO, note, right);
        if self.adding != Adding::No {
            return line;
        }
        let here = OwnAi::ALL.into_iter().filter(|ai| own_ai::program(*ai).is_some()).map(Writer::Own);
        let choices = here.chain([Writer::Gemini, Writer::Mac]).enumerate().map(|(n, one)| {
            let (sign, name) = match one {
                Writer::Own(ai) => (app_sign(own_ai::app(ai), 14.), own_ai::name(ai)),
                Writer::Gemini => (app_sign(ai_apps::App::Gemini, 14.), "Gemini"),
                Writer::Mac if fetch::here(Pack::Summaries) => (app_icon(14.).into_any_element(), "This Mac"),
                Writer::Mac => (app_icon(14.).into_any_element(), "This Mac, 3.3 GB"),
            };
            let on = self.trying.is_none() && one == writer;
            div()
                .id(("written-by", n))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(if on { rgb(CLAY) } else { rgba(LINE) })
                .text_size(px(13.))
                .text_color(rgb(if on { INK } else { INK_BODY }))
                .press()
                .hover(|style| style.bg(rgba(SOFTER)))
                .child(sign)
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| this.write_by(one, cx)))
        });
        let choices = div().flex().flex_wrap().gap(px(6.)).px(px(16.)).pb(px(12.)).children(choices);
        div().flex().flex_col().child(line).child(choices)
    }

    /// Chooses who writes the summaries. One of theirs is tried first, and a key is asked for where there's none.
    fn write_by(&mut self, writer: Writer, cx: &mut Cx) {
        if self.trying.as_ref().is_some_and(|trying| trying.failed.is_none()) {
            return;
        }
        self.trying = None;
        match writer {
            Writer::Own(ai) => {
                self.trying = Some(Trying { ai, failed: None });
                let tried = cx.background_executor().spawn(async move { own_ai::write_with(ai, false) });
                cx.spawn(async move |this, cx| {
                    let tried = tried.await;
                    let _ = this.update(cx, |this, cx| {
                        this.trying = tried.err().map(|why| Trying { ai, failed: Some(why) });
                        this.saved = settings::load();
                        cx.notify();
                    });
                })
                .detach();
            }
            Writer::Gemini if gemini::key().is_none() => return self.ask_for_key(cx),
            Writer::Gemini => {
                self.problem = gemini::choose().err();
                self.saved = settings::load();
            }
            Writer::Mac => self.change(cx, |s| (s.by_gemini, s.summaries_by) = (false, None)),
        }
        cx.notify();
    }

    /// Shows where to get a key and how to put it in. One that's there is kept until another works.
    pub fn ask_for_key(&mut self, cx: &mut Cx) {
        if self.adding != Adding::Checking {
            self.adding = Adding::Asked;
        }
        cx.notify();
    }

    /// Tries the key they copied, and keeps it if it works.
    fn paste_key(&mut self, cx: &mut Cx) {
        let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        self.adding = Adding::Checking;
        let tried = cx.background_executor().spawn(async move { gemini::add(&copied) });
        cx.spawn(async move |this, cx| {
            let tried = tried.await;
            let _ = this.update(cx, |this, cx| {
                this.adding = tried.err().map_or(Adding::No, Adding::Problem);
                this.saved = settings::load();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn words_page(&self, window: &Window, cx: &mut Cx) -> Vec<AnyElement> {
        let field = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .h(px(36.))
            .px(px(14.))
            .rounded_full()
            .bg(rgb(CARD))
            .border_1()
            .border_color(edge(&self.new_word, window, cx))
            .cursor_text()
            // all of the box, not only the line of text in it
            .on_mouse_down(MouseButton::Left, focus_on(&self.new_word, cx))
            .child(self.new_word.clone());
        let add = button("add-word", "Add", true)
            .h(px(36.))
            .px(px(16.))
            .on_click(cx.listener(|this, _, window, cx| this.add_word(window, cx)));
        let rows: Vec<_> = self
            .words
            .iter()
            .map(|word| {
                let heard = match word.sounds_like.as_slice() {
                    [] => String::new(),
                    heard => format!("also heard as {}", heard.join(", ")),
                };
                let spelling = word.spelling.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .min_h(px(42.))
                    .pl(px(14.))
                    .pr(px(8.))
                    .child(div().flex_1().min_w_0().truncate().child(word.spelling.clone()))
                    .child(quiet(heard).flex_1().min_w_0().truncate().text_size(px(13.)))
                    .child(
                        cross(format!("remove {}", word.spelling))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_word(&spelling, cx))),
                    )
            })
            .collect();
        let file = button("words-file", "Open the list as a text file", false).on_click(|_, _, _| {
            if let Err(error) = word_list::edit() {
                eprintln!("word list: {error}");
            }
        });
        let mut page = vec![
            head("Words"),
            under("Names and words you use, so they’re always spelled right."),
            div().flex().items_center().gap(px(8.)).child(field).child(add).into_any_element(),
            quiet("Still comes out wrong? Add what you get after a colon, like “Siobhan: Shevaun”.")
                .mt(px(-14.))
                .text_size(px(13.))
                .into_any_element(),
        ];
        if !rows.is_empty() {
            page.push(group("", rows));
            page.push(div().flex().child(file).into_any_element());
        }
        page
    }
}

/// Takes something off a list.
fn cross(id: String) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded_full()
        .press()
        .hover(|style| style.bg(rgba(SOFT)))
        .child(icon(Icon::Close, 14., INK))
}

/// Where the app's own menu is.
fn our_menu() -> &'static str {
    if cfg!(windows) { "from its icon by the clock" } else { "in the menu bar" }
}

/// How the models for these languages are coming, if any aren't in yet: "Downloading Bangla, 30% of 250 MB".
fn fetch_note(languages: &[Language]) -> String {
    let status = fetch::fetcher().map(fetch::Fetcher::status).unwrap_or_default();
    let mut packs = Pack::for_languages(languages);
    if settings::load().english == English::Parakeet {
        packs.push(Pack::Parakeet);
    }
    if let Some((pack, why)) = status.failures.iter().find(|(pack, _)| packs.contains(pack)) {
        return format!("{} couldn’t be downloaded: {why}. Choose Set up… {} to try again", pack.name(), our_menu());
    }
    if status.offline && packs.iter().any(|pack| status.coming(*pack)) {
        return "No internet. The download goes on once it’s back".into();
    }
    match status.line() {
        Some(line) if packs.iter().any(|pack| status.coming(*pack)) => format!("Downloading {line}"),
        _ => match packs.into_iter().find(|pack| !fetch::here(*pack)) {
            Some(pack) => format!("{} will download, {}", pack.name(), fetch::megabytes(pack.size())),
            None => String::new(),
        },
    }
}

/// What becomes of the calendar: a meeting's title and who was invited are in its notes, which go to who writes the summaries.
fn calendar_stays() -> String {
    match local_notes::goes_to() {
        Some(company) => format!("Only read. A meeting’s title and who’s invited go to {company}"),
        None => "Loudpaper only reads it".into(),
    }
}

/// What turning summaries on or off does, and how their model is coming.
fn summaries_note(on: bool) -> String {
    let status = fetch::fetcher().map(fetch::Fetcher::status).unwrap_or_default();
    match status.line() {
        _ if local_notes::writer() != Writer::Mac => String::new(),
        _ if !on => "Choose who writes them, or turn on to download a 3.3 GB model".into(),
        _ if fetch::here(Pack::Summaries) => String::new(),
        Some(line) if status.coming(Pack::Summaries) => format!("Downloading {line}"),
        _ => match status.failed(Pack::Summaries) {
            Some(why) => format!("Couldn’t download its model: {why}. Choose Set up… {} to try again", our_menu()),
            None => "Its model downloads after the speech models".into(),
        },
    }
}
