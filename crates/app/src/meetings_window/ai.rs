// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! AI apps, such as Claude, reading the meetings: a page of their own to connect each in one click, an offer on Home
//! until one is, and on a meeting, asking about it in one of them.

use super::{
    MeetingsWindow, Menu, Page,
    parts::{button_with, offer, over, plain_button, quiet, raised, rule, sign, still, title},
};
use crate::{
    ai_apps::{self, APPS, App, Home},
    look::{CARD, CLAY, INK, INK_BODY, INK_QUIET, Icon, LINE, Logo, RED, SOFTER, button, icon, logo, rgb, rgba},
    settings,
};
use gpui::{AnyElement, Context, Div, FontWeight, SharedString, div, prelude::*, px};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use voice_notes::meeting::link;

/// How often the apps' own settings are read again while it matters: they can be changed outside Loudpaper.
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// Questions to try once an app is connected.
const TRIES: [&str; 4] = [
    "Using Loudpaper, what do I still have to do?",
    "Using Loudpaper, what did I agree to do in my meetings this week?",
    "Using Loudpaper, sum up my last meeting.",
    "Using Loudpaper, write a follow-up email for my last meeting.",
];

type Cx<'a> = Context<'a, MeetingsWindow>;

pub(super) struct Ai {
    home: Option<Home>,
    server: Option<PathBuf>,
    /// For each of `APPS`: on this Mac, and told to start Loudpaper's server.
    has: [bool; APPS.len()],
    connected: [bool; APPS.len()],
    /// They set up one that isn't among them by hand.
    other: bool,
    looked: Option<Instant>,
    /// Being connected or disconnected.
    busy: Option<App>,
    /// Claude was connected while it was open: it reads its list of servers again once opened again.
    restart: bool,
    restarting: bool,
    problem: Option<(App, String)>,
    card_closed: bool,
}

fn index(app: App) -> usize {
    APPS.iter().position(|&each| each == app).unwrap_or_default()
}

impl Ai {
    pub fn new() -> Self {
        let mut ai = Self {
            home: Home::find(),
            server: ai_apps::server(),
            has: [false; APPS.len()],
            connected: [false; APPS.len()],
            other: settings::load().ai_other,
            looked: None,
            busy: None,
            restart: false,
            restarting: false,
            problem: None,
            card_closed: settings::load().ai_card_closed,
        };
        ai.read();
        ai
    }

    /// Reads what's on this Mac and connected again; true if any of it changed.
    fn read(&mut self) -> bool {
        self.looked = Some(Instant::now());
        let (Some(home), Some(server)) = (&self.home, &self.server) else { return false };
        let has = APPS.map(|app| home.has(app));
        let connected = APPS.map(|app| home.connected(app, server));
        let changed = has != self.has || connected != self.connected;
        (self.has, self.connected) = (has, connected);
        changed
    }

    /// It's on this Mac.
    pub fn has(&self, app: App) -> bool {
        self.has[index(app)]
    }

    pub fn any(&self) -> bool {
        self.connected.contains(&true)
    }

    /// The connected ones, in the order they're listed.
    pub fn connected(&self) -> impl Iterator<Item = App> + '_ {
        APPS.into_iter().filter(|&app| self.connected[index(app)])
    }

    /// The first connected one that can be opened with a question written in.
    fn asks(&self) -> Option<App> {
        self.connected().find(|app| app.can_be_asked())
    }
}

/// An app's logo, or the first letter of its name where Loudpaper has none.
pub fn app_sign(app: App, size: f32) -> AnyElement {
    match app.logo() {
        Some(shape) => logo(shape, size),
        None => div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(size))
            .text_size(px(size * 0.8))
            .line_height(px(size))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(INK_BODY))
            .child(&app.name()[..1])
            .into_any_element(),
    }
}

/// Opens a link with whatever app it's for. In checks, with made-up apps, only says so.
fn open(link: &str) -> Result<(), String> {
    if std::env::var_os("LOUDPAPER_AI_HOME").is_some() {
        eprintln!("ai apps: OPENS {link}");
        return Ok(());
    }
    match Command::new("/usr/bin/open").arg(link).status() {
        Ok(status) if status.success() => Ok(()),
        _ => Err("It couldn’t be opened".into()),
    }
}

fn claude_is_open() -> bool {
    std::env::var_os("LOUDPAPER_AI_HOME").is_none()
        && Command::new("/usr/bin/pgrep").args(["-x", "Claude"]).output().is_ok_and(|out| out.status.success())
}

impl MeetingsWindow {
    /// Called often: reads the apps' settings again now and then, while a page that shows them is open.
    pub(super) fn look_at_ai(&mut self, cx: &mut Cx) {
        let shown = matches!(self.page, Page::AiApps | Page::Home | Page::Ask | Page::ActionItems | Page::Meeting(_));
        if shown && self.ai.looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) && self.ai.read() {
            cx.notify();
        }
    }

    pub(super) fn is_connected(&self, app: App) -> bool {
        self.ai.connected[index(app)]
    }

    pub(super) fn read_ai_now(&mut self) {
        self.ai.read();
    }

    /// Connects `app` in one click: it's told to start the server, and the server is let answer.
    pub(super) fn connect_ai(&mut self, app: App, cx: &mut Cx) {
        let (Some(home), Some(server)) = (self.ai.home.clone(), self.ai.server.clone()) else { return };
        if self.ai.busy.is_some() {
            return;
        }
        self.ai.busy = Some(app);
        self.ai.problem = None;
        let connecting = cx.background_executor().spawn(async move {
            let done = home.connect(app, &server);
            (done, app == App::Claude && claude_is_open())
        });
        cx.spawn(async move |this, cx| {
            let (done, open) = connecting.await;
            let _ = this.update(cx, |this, cx| {
                this.ai.busy = None;
                match done {
                    Ok(()) => {
                        this.ai.restart |= open;
                        let mut saved = settings::load();
                        (saved.ai_apps, saved.ai_asked) = (true, true);
                        if let Err(error) = settings::save(&saved) {
                            this.ai.problem = Some((app, format!("Couldn’t save it: {error}")));
                        }
                        eprintln!("ai apps: connected {}", app.name());
                    }
                    Err(error) => this.ai.problem = Some((app, error)),
                }
                this.ai.read();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn disconnect_ai(&mut self, app: App, cx: &mut Cx) {
        let Some(home) = self.ai.home.clone() else { return };
        if self.ai.busy.is_some() {
            return;
        }
        self.ai.busy = Some(app);
        self.ai.problem = None;
        let disconnecting = cx.background_executor().spawn(async move { home.disconnect(app) });
        cx.spawn(async move |this, cx| {
            let done = disconnecting.await;
            let _ = this.update(cx, |this, cx| {
                this.ai.busy = None;
                if let Err(error) = done {
                    this.ai.problem = Some((app, error));
                }
                this.ai.read();
                if app == App::Claude {
                    this.ai.restart = false;
                }
                // with none left, none may read them
                if !this.ai.any() && !this.ai.other {
                    let mut saved = settings::load();
                    saved.ai_apps = false;
                    let _ = settings::save(&saved);
                }
                eprintln!("ai apps: disconnected {}", app.name());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Copies what to paste into an AI app that isn't among those listed, and lets it read the meetings.
    fn set_up_other(&mut self, cx: &mut Cx) {
        let Some(server) = &self.ai.server else { return };
        let setup = ai_apps::setup(server);
        self.let_other(true, cx);
        self.copy("ai setup", setup, cx);
    }

    fn let_other(&mut self, on: bool, cx: &mut Cx) {
        let mut saved = settings::load();
        saved.ai_other = on;
        saved.ai_apps = on || self.ai.any();
        saved.ai_asked |= on;
        match settings::save(&saved) {
            Ok(()) => self.ai.other = on,
            Err(error) => self.problem = Some(format!("Couldn’t save it: {error}")),
        }
        cx.notify();
    }

    fn restart_claude(&mut self, cx: &mut Cx) {
        if self.ai.restarting {
            return;
        }
        self.ai.restarting = true;
        let made_up = std::env::var_os("LOUDPAPER_AI_HOME").is_some();
        let restarting = cx.background_executor().spawn(async move {
            match made_up {
                true => {
                    eprintln!("ai apps: RESTARTS Claude");
                    Ok(())
                }
                false => ai_apps::restart_claude(),
            }
        });
        cx.spawn(async move |this, cx| {
            let done = restarting.await;
            let _ = this.update(cx, |this, cx| {
                this.ai.restarting = false;
                match done {
                    Ok(()) => this.ai.restart = false,
                    Err(error) => this.ai.problem = Some((App::Claude, error)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_ai_card(&mut self, cx: &mut Cx) {
        self.ai.card_closed = true;
        let mut saved = settings::load();
        saved.ai_card_closed = true;
        self.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
        cx.notify();
    }

    /// Opens `app` with a question about the meeting shown written in, ready to send.
    fn ask_in(&mut self, app: App, cx: &mut Cx) {
        self.menu = None;
        let Some(meeting) = self.shown() else { return };
        let prompt = ai_apps::prompt(&meeting.title(), &link(&self.root, &meeting.path));
        self.ask_with(app, &prompt, cx);
    }

    /// Opens `app` with `prompt` written in, or, when it can't be opened so, copies it.
    pub(super) fn ask_with(&mut self, app: App, prompt: &str, cx: &mut Cx) {
        match app.ask(prompt) {
            Some(link) => self.problem = open(&link).err(),
            None => self.copy("prompt", prompt.to_string(), cx),
        }
        cx.notify();
    }

    /// Opens the first connected app with `question` written in, or copies it.
    fn try_asking(&mut self, question: &str, cx: &mut Cx) {
        let Some(app) = self.ai.asks().or_else(|| self.ai.connected().next()) else { return };
        self.ask_with(app, question, cx);
    }

    /// What a click beside a to-do does, and the sign of the app it opens.
    pub(super) fn asks_first(&self) -> Option<(&'static str, AnyElement)> {
        let app = self.ai.asks()?;
        let says = match app {
            App::ClaudeCode => "Ask Claude Code to help with it",
            App::Codex => "Ask Codex to help with it",
            App::Cursor => "Ask Cursor to help with it",
            _ => "Ask Claude to help with it",
        };
        Some((says, app_sign(app, 14.)))
    }

    /// Opens the first connected app with the `n`th to-do written in.
    pub(super) fn ask_about_to_do(&mut self, n: usize, cx: &mut Cx) {
        let (Some(app), Some((what, from))) = (self.ai.asks(), self.to_do_at(n)) else { return };
        let from = from.map(|meeting| (meeting.title(), link(&self.root, &meeting.path)));
        let prompt = ai_apps::to_do_prompt(&what, from.as_ref().map(|(title, link)| (&**title, &**link)));
        self.ask_with(app, &prompt, cx);
    }

    /// The page, among those of Settings.
    pub(super) fn ai_page(&self, cx: &mut Cx) -> Div {
        let ai = &self.ai;
        let rows: Vec<AnyElement> = APPS.into_iter().map(|app| self.app_row(app, cx)).collect();
        let card = div().flex().flex_col().bg(rgb(CARD)).border_1().border_color(rgba(LINE)).rounded(px(16.)).p(px(5.));
        let restart = ai.restart.then(|| {
            let label = if ai.restarting { "Restarting…" } else { "Restart Claude" };
            let again =
                button("restart-claude", label, true).on_click(cx.listener(|this, _, _, cx| this.restart_claude(cx)));
            notice(
                "Restart Claude to start",
                "It reads which apps it may use when it opens. Your chats stay as they are",
            )
            .child(again)
        });
        let tries = ai.any().then(|| {
            let tries = TRIES.iter().enumerate().map(|(n, &question)| {
                div()
                    .id(("try", n))
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(10.))
                    .bg(rgba(SOFTER))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(LINE)))
                    .text_size(px(14.))
                    .child(shown(question))
                    .on_click(cx.listener(move |this, _, _, cx| this.try_asking(question, cx)))
            });
            let first = match (ai.asks(), ai.connected().next()) {
                (Some(app), _) => format!("Opens {} with it written in", app.name()),
                (None, Some(app)) => format!("Copies it, to paste into {}", app.name()),
                (None, None) => String::new(),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .px(px(8.))
                .child(title("Try asking", 18.))
                .child(quiet(if self.has_copied("prompt") { "Copied".into() } else { first }).text_size(px(13.)))
                .child(div().flex().flex_wrap().gap(px(8.)).children(tries))
        });
        let trust = div().flex().gap(px(8.)).px(px(8.)).child(icon(Icon::Lock, 14., INK_QUIET).mt(px(2.))).child(
            quiet(
                "Your meetings are kept on this Mac. An AI app reads one only when you ask it, and can’t change \
                 them. It can read your action items and tick one off, which you can put back. What it reads goes to the company that runs it.",
            )
            .text_size(px(13.))
            .flex_1()
            .min_w_0(),
        );
        let how = if self.ai.has.contains(&true) || self.ai.any() {
            "Ask Claude, Codex or another AI app about your meetings and action items. Connect one in a click."
        } else {
            "Ask Claude, Codex or another AI app about your meetings and action items. Install one, then come back here."
        };
        let head = div().flex().flex_col().gap(px(6.)).px(px(8.)).child(title("AI apps", 30.)).child(quiet(how));
        let body = super::pages::column()
            .gap(px(24.))
            .child(head)
            .child(card.children(rows).child(self.other_row(cx)))
            .children(self.who_answers(cx).map(|who| who.px(px(8.))))
            .children(restart)
            .children(tries)
            .child(trust)
            .children(self.problem_line(false).map(|why| why.px(px(8.))));
        div().size_full().flex().flex_col().child(self.top(Vec::new(), cx)).child(self.scrolls("ai-page", body))
    }

    /// Any other app that can start servers on this Mac, set up by pasting.
    fn other_row(&self, cx: &mut Cx) -> Div {
        let ai = &self.ai;
        let copied = self.has_copied("ai setup");
        let note = match (copied, ai.other) {
            (true, _) => "Copied. Paste it into the app’s MCP settings",
            (_, true) => "Any AI app you set up by hand can read your meetings",
            _ => "Copy the setup, then paste it into the app’s MCP settings",
        };
        let copy = plain_button("copy-ai-setup", if copied { Icon::Check } else { Icon::Copy }, "Copy setup")
            .on_click(cx.listener(|this, _, _, cx| this.set_up_other(cx)));
        let stop = ai.other.then(|| {
            plain_button("stop-other-ai", Icon::Close, "Stop")
                .on_click(cx.listener(|this, _, _, cx| this.let_other(false, cx)))
        });
        let sign =
            div().flex().flex_none().items_center().justify_center().size(px(36.)).rounded(px(8.)).bg(rgba(SOFTER));
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(div().font_weight(FontWeight::MEDIUM).child("Any other AI app"))
            .child(quiet(note).text_size(px(13.)));
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .pl(px(8.))
            .pr(px(10.))
            .py(px(8.))
            .child(sign.child(icon(Icon::Plug, 16., INK_BODY)))
            .child(words)
            .children(ai.server.is_some().then_some(copy))
            .children(stop)
    }

    fn app_row(&self, app: App, cx: &mut Cx) -> AnyElement {
        let ai = &self.ai;
        let n = index(app);
        let (has, connected) = (ai.has[n], ai.connected[n]);
        let problem = ai.problem.as_ref().filter(|(which, _)| *which == app).map(|(_, why)| why.clone());
        let ids = match app {
            App::Claude => ("connect-claude", "disconnect-claude"),
            App::ClaudeCode => ("connect-claude-code", "disconnect-claude-code"),
            App::Codex => ("connect-codex", "disconnect-codex"),
            App::Cursor => ("connect-cursor", "disconnect-cursor"),
            App::VsCode => ("connect-vs-code", "disconnect-vs-code"),
            App::OpenCode => ("connect-opencode", "disconnect-opencode"),
            App::Gemini => ("connect-gemini", "disconnect-gemini"),
        };
        let note: SharedString = match (&problem, has, connected) {
            (Some(_), ..) => "".into(),
            (_, _, true) if app == App::Claude && ai.restart => "Connected. Restart Claude to start".into(),
            (_, _, true) => "Connected. Ask it about any meeting".into(),
            (_, false, _) => "Not installed on this Mac".into(),
            _ => app.about().into(),
        };
        let right: AnyElement = if ai.busy == Some(app) {
            quiet(if connected { "Disconnecting…" } else { "Connecting…" }).text_size(px(13.)).into_any_element()
        } else if connected {
            let off = plain_button(ids.1, Icon::Close, "Disconnect")
                .on_click(cx.listener(move |this, _, _, cx| this.disconnect_ai(app, cx)));
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(13.))
                        .text_color(rgb(CLAY))
                        .child(icon(Icon::Check, 14., CLAY))
                        .child("Connected"),
                )
                .child(off)
                .into_any_element()
        } else if has {
            button(ids.0, "Connect", true)
                .on_click(cx.listener(move |this, _, _, cx| this.connect_ai(app, cx)))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        // when its own command couldn't do it, the one to type instead
        let typed = problem.as_ref().and(ai.server.as_ref()).and_then(|server| {
            let typed =
                ai_apps::command(app, server).map(|command| ("Or type it in a terminal", "Copy command", command));
            let by_hand = || ai.home.as_ref()?.by_hand(app, server);
            typed.or_else(|| Some(("Or add it to its settings yourself", "Copy setup", by_hand()?)))
        });
        let typed = typed.map(|(how, label, command)| {
            let copied = self.has_copied("ai command");
            let copy = plain_button("copy-ai-command", if copied { Icon::Check } else { Icon::Copy }, label)
                .on_click(cx.listener(move |this, _, _, cx| this.copy("ai command", command.clone(), cx)));
            div().flex().items_center().gap(px(8.)).child(quiet(how).text_size(px(13.))).child(copy)
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(div().font_weight(FontWeight::MEDIUM).child(app.name()))
            .when(!note.is_empty(), |d| d.child(quiet(note).text_size(px(13.))))
            .children(problem.map(|why| div().text_size(px(13.)).text_color(rgb(RED)).child(why)))
            .children(typed);
        let sign =
            div().flex().flex_none().items_center().justify_center().size(px(36.)).rounded(px(8.)).bg(rgba(SOFTER));
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .pl(px(8.))
            .pr(px(10.))
            .py(px(8.))
            .child(sign.when(!has && !connected, |d| d.opacity(0.6)).child(app_sign(app, 20.)))
            .child(words)
            .child(div().flex_none().child(right))
            .into_any_element()
    }

    /// On Home until an AI app is connected or it's closed.
    pub(super) fn ai_card(&self, cx: &mut Cx) -> Option<Div> {
        let ai = &self.ai;
        if ai.any() || ai.other || ai.card_closed || ai.home.is_none() || !ai.has.contains(&true) {
            return None;
        }
        let later = button("ai-later", "Not now", false)
            .h(px(32.))
            .on_click(cx.listener(|this, _, _, cx| this.close_ai_card(cx)));
        let claude = ai.has[index(App::Claude)];
        let connect = button("ai-connect", if claude { "Connect Claude" } else { "Connect" }, true).on_click(
            cx.listener(move |this, _, window, cx| {
                if claude {
                    this.connect_ai(App::Claude, cx);
                }
                this.go(Page::AiApps, window, cx);
            }),
        );
        let sign = if claude { logo(Logo::Claude, 20.) } else { icon(Icon::Plug, 16., CLAY).into_any_element() };
        Some(offer(
            sign,
            "Ask Claude about your meetings",
            "Connect once, then ask Claude, Codex or another AI app about any meeting",
            [later, connect],
        ))
    }

    /// At the top of a meeting: ask about it in a connected AI app, or copy what to paste into one.
    pub(super) fn ask_in_button(&self, cx: &mut Cx) -> AnyElement {
        let first = self.ai.asks();
        let label = match first {
            Some(App::Claude) => "Ask in Claude",
            Some(App::ClaudeCode) => "Ask in Claude Code",
            Some(App::Codex) => "Ask in Codex",
            Some(App::Cursor) => "Ask in Cursor",
            _ => "Ask an AI app",
        };
        let copied = self.has_copied("prompt");
        let shape = match first {
            _ if copied => icon(Icon::Check, 14., INK_BODY).into_any_element(),
            Some(app) => app_sign(app, 14.),
            None => icon(Icon::Chat, 14., INK_BODY).into_any_element(),
        };
        let opener = still(button_with("ask-in", shape, if copied { "Copied" } else { label }).child(icon(
            Icon::Down,
            12.,
            INK_QUIET,
        )))
        .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::AskIn, cx)));
        let menu = (self.menu == Some(Menu::AskIn)).then(|| over(self.ask_in_menu(cx)));
        div().relative().child(opener).children(menu).into_any_element()
    }

    /// At the top of a meeting: its link, to paste into an AI app, which reads the meeting by it. `short` of room, only
    /// its sign.
    pub(super) fn copy_link_button(&self, short: bool, cx: &mut Cx) -> AnyElement {
        let copied = self.has_copied("link");
        let shape = if copied { Icon::Check } else { Icon::Link };
        let button = if short {
            sign("copy-link", shape, 28., "Copy link, to paste into an AI app")
        } else {
            plain_button("copy-link", shape, if copied { "Copied" } else { "Copy link" })
        };
        still(button)
            .on_click(cx.listener(|this, _, _, cx| {
                let Some(meeting) = this.shown() else { return };
                let link = link(&this.root, &meeting.path);
                this.copy("link", link, cx);
            }))
            .into_any_element()
    }

    fn ask_in_menu(&self, cx: &mut Cx) -> Div {
        let line = |id: SharedString, shape: AnyElement, label: String| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(8.))
                .text_size(px(14.))
                .text_color(rgb(INK))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(SOFTER)))
                .child(shape)
                .child(div().min_w_0().truncate().child(label))
        };
        let own = |shape: Icon| icon(shape, 15., INK_QUIET).into_any_element();
        let apps: Vec<AnyElement> = self
            .ai
            .connected()
            .map(|app| {
                let says = if app.can_be_asked() { "Ask in" } else { "Copy for" };
                line(format!("ask-in {}", app.name()).into(), app_sign(app, 15.), format!("{says} {}", app.name()))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_in(app, cx)))
                    .into_any_element()
            })
            .collect();
        let none = apps.is_empty().then(|| {
            line("ask-connect".into(), own(Icon::Plug), "Connect an AI app".into()).on_click(cx.listener(
                |this, _, window, cx| {
                    this.menu = None;
                    this.go(Page::AiApps, window, cx);
                },
            ))
        });
        let copy_prompt = line("copy-prompt".into(), own(Icon::Copy), "Copy the question".into()).on_click(
            cx.listener(|this, _, _, cx| {
                this.menu = None;
                let Some(meeting) = this.shown() else { return };
                let prompt = ai_apps::prompt(&meeting.title(), &link(&this.root, &meeting.path));
                this.copy("prompt", prompt, cx);
            }),
        );
        div()
            .absolute()
            .top(px(34.))
            .right_0()
            .child(raised(14.).w(px(230.)).p(px(5.)).children(apps).children(none).child(rule()).child(copy_prompt))
    }
}

/// A line with something to do, set apart.
fn notice(what: &'static str, why: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(14.))
        .border_1()
        .border_color(rgb(CLAY))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().font_weight(FontWeight::MEDIUM).child(what))
                .child(quiet(why).text_size(px(13.))),
        )
}

/// A question to try as it's shown: without "Using Loudpaper, ", which is there for the AI app.
fn shown(question: &str) -> String {
    let rest = question.trim_start_matches("Using Loudpaper, ");
    let mut letters = rest.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}
