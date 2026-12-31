// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The floating status pill at the bottom of the screen, and what opens above it: which microphone it hears, the list
//! to choose another, the latest dictations, and what went wrong.

use crate::{
    deliver::{self, Blocked},
    look::{
        FONT, GOOD, Icon, LIGHT_BODY, LIGHT_QUIET, RED_FILL, VOICE, WARN, bars, dark, icon, light_button, lit,
        load_fonts, round_button,
    },
    mic::{self, Microphone},
    mic_list,
    motion::{self, Motion},
    overlay::Drawn,
};
use gpui::{
    App, Bounds, Context, Div, Entity, Rgba, SharedString, Task, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px, rgb, rgba, size,
};
use std::time::{Duration, Instant};
use voice_core::{
    feedback::Wrong,
    session::{Problem, View},
};

/// Room for the tallest thing that opens above the pill. Where nothing is drawn, clicks go to the app underneath.
const WIDTH: f32 = 340.;
const HEIGHT: f32 = 460.;
/// Between the pill and the bottom of the screen, or the Dock.
const BOTTOM: f32 = 14.;
/// How many bars the sound meter has, an odd number: the newest sound is in the middle.
const BARS: usize = 11;
/// How high each bar goes with a loud voice.
const TALLEST: [f32; BARS] = [6., 9., 12., 12., 14., 10., 14., 12., 12., 9., 6.];
/// How long the bars take to settle from the last of the voice.
const SETTLE: f32 = 0.25;
/// A key held only this long was a slip, or part of a shortcut: nothing shows yet, though it listens already.
const SLIP: Duration = Duration::from_millis(120);
/// How long the pill says which microphone it hears, each time.
const USING_FOR: Duration = Duration::from_millis(2_000);
/// How long the words may take to be seen in the app before the pill says how to paste them by hand.
const ARRIVE_IN: Duration = Duration::from_millis(700);
/// How long it says they were, once they've been seen there.
const TICKED_FOR: Duration = Duration::from_millis(500);
/// How long the pill takes to come and to go, in milliseconds, and how far up it comes.
const COMES: u64 = 160;
const RISES: f32 = 8.;
/// How long the tick, and the name of the microphone, take to come or go.
const FADES: u64 = 120;
/// How many of the latest dictations it lists.
const LISTED: usize = 5;

/// What was clicked, for the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Throw this dictation away.
    Cancel,
    /// That was all of it.
    Finish,
    /// Bring back the one thrown away.
    Undo,
    /// Forget the word just learned.
    Unlearn,
    /// Use this microphone from now on, by name.
    Use(String),
    /// Put this earlier dictation on the clipboard.
    Copy(String),
    AllowMicrophone,
    /// Let Loudpaper press paste, under Accessibility.
    AllowPasting,
    Restart,
    /// That dictation was good, or it wasn't.
    How(bool),
    /// What was wrong with it: they go on on GitHub.
    Report(Wrong),
    Dismiss,
}

impl Ask {
    /// For the log: never what was said.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Cancel => "cancel",
            Self::Finish => "finish",
            Self::Undo => "undo",
            Self::Unlearn => "unlearn",
            Self::Use(_) => "use another microphone",
            Self::Copy(_) => "copy a recent dictation",
            Self::AllowMicrophone => "allow the microphone",
            Self::AllowPasting => "allow pasting",
            Self::Restart => "restart",
            Self::How(true) => "it was good",
            Self::How(false) => "it wasn't good",
            Self::Report(_) => "say what went wrong",
            Self::Dismiss => "dismiss",
        }
    }
}

/// What's open above the pill.
enum Open {
    Microphones(Vec<Microphone>),
    Recent,
}

pub struct Pill {
    view: View,
    since: Instant,
    /// What moves by itself goes by the time since then, so it never jumps when the view changes.
    made: Instant,
    /// Words beside the sound meter until then: "Go ahead" after the wake word.
    prompt: Option<(&'static str, Instant)>,
    /// The latest loudness, newest first, 0 to 1.
    levels: [f32; BARS / 2 + 1],
    /// Listening without a key held: it has buttons to end it.
    hands_free: bool,
    /// The microphone it hears, and when it started to.
    using: Option<(Microphone, Instant)>,
    /// Nothing at all comes from the microphone.
    silent: bool,
    /// They closed the warning about that.
    silent_known: bool,
    /// What was heard and what it's spelled from now on.
    learned: Option<(String, String)>,
    /// The latest dictations, newest first, and when.
    recent: Vec<(String, Instant)>,
    open: Option<Open>,
    asked: Vec<Ask>,
    /// The whole of it, coming and going, and what it goes on showing on its way out.
    motion: Motion,
    last: View,
    /// The words were seen in the app: it says so for a moment before it goes.
    ticked: Option<Instant>,
    drawn: Drawn,
}

/// Opens the window `pill` is drawn in. `None` when there is no screen.
pub fn open(pill: Entity<Pill>, cx: &mut App) -> Option<Task<gpui::Result<WindowHandle<Pill>>>> {
    let screen = cx.primary_display()?.visible_bounds();
    let size = size(px(WIDTH), px(HEIGHT));
    let origin = point(screen.center().x - size.width / 2., screen.bottom() - size.height);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size })),
        titlebar: None,
        // it must never take the cursor out of the app being typed into
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // `overlay::float` shows it, once the frame macOS draws around windows is gone
        // (Windows only puts it in its place when it is shown at once, which leaves the cursor alone)
        show: cfg!(windows),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    Some(cx.open_window(options, |_, _| pill))
}

impl Pill {
    pub fn new(cx: &App) -> Self {
        load_fonts(cx);
        Self {
            view: View::Hidden,
            since: Instant::now(),
            made: Instant::now(),
            prompt: None,
            levels: Default::default(),
            hands_free: false,
            using: None,
            silent: false,
            silent_known: false,
            learned: None,
            recent: Vec::new(),
            open: None,
            asked: Vec::new(),
            motion: Motion::taking(COMES, COMES),
            last: View::Hidden,
            ticked: None,
            drawn: Drawn::default(),
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.view == View::Hidden
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// Hidden, and out of sight: its window can be closed.
    pub fn is_gone(&self) -> bool {
        self.is_hidden() && self.ticked.is_none() && (!self.motion.has_come() || self.motion.is_gone())
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if view != View::Hidden {
            self.ticked = None;
        } else if self.view != View::Hidden && self.motion.has_come() && !self.motion.is_going() {
            self.last = self.view;
            if self.view == View::Pasted && self.is_working() {
                self.ticked = Some(Instant::now());
            } else {
                self.motion.go();
            }
        }
        self.view = view;
        self.since = Instant::now();
        self.prompt = None;
        if view != View::Finishing {
            self.levels = Default::default();
        }
        self.open = None;
        if view == View::Listening {
            self.using = None;
            self.silent = false;
            self.silent_known = false;
        }
        cx.notify();
    }

    /// While listening, `words` beside the sound meter for `for_ms`.
    pub fn prompt(&mut self, words: &'static str, for_ms: u64, cx: &mut Context<Self>) {
        self.prompt = Some((words, Instant::now() + Duration::from_millis(for_ms)));
        cx.notify();
    }

    /// Says for a moment which microphone it hears now.
    pub fn using(&mut self, microphone: Microphone, cx: &mut Context<Self>) {
        self.using = Some((microphone, Instant::now()));
        self.silent = false;
        self.silent_known = false;
        cx.notify();
    }

    pub fn set_hands_free(&mut self, hands_free: bool, cx: &mut Context<Self>) {
        if self.hands_free != hands_free {
            self.hands_free = hands_free;
            cx.notify();
        }
    }

    pub fn set_silent(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.silent != silent {
            self.silent = silent;
            cx.notify();
        }
    }

    /// The word that [`View::Learned`] is about.
    pub fn learned(&mut self, heard: &str, spelled: &str) {
        self.learned = Some((heard.to_string(), spelled.to_string()));
    }

    /// Keeps a dictation for the list of recent ones.
    pub fn remember(&mut self, text: &str) {
        self.recent.insert(0, (text.to_string(), Instant::now()));
        self.recent.truncate(LISTED);
    }

    pub fn heard(&mut self, samples: &[f32], cx: &mut Context<Self>) {
        if samples.is_empty() {
            return;
        }
        let loudness = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
        self.levels.rotate_right(1);
        // the root spreads quiet and loud voices out, as ears do
        self.levels[0] = (loudness * 4.).sqrt().min(1.);
        cx.notify();
    }

    /// Call at every look while its window is open: takes clicks only where something is drawn, and closes what's open
    /// after a click elsewhere. Says whether it's being used, and what was clicked.
    pub fn tend(&mut self, window: &Window, cx: &mut Context<Self>) -> (bool, Vec<Ask>) {
        let mouse = self.drawn.mouse(window);
        if mouse.pressed && !mouse.near && self.open.take().is_some() {
            cx.notify();
        }
        let slip = self.view == View::Listening && !self.hands_free && self.since.elapsed() < SLIP;
        if self.view != View::Hidden && !slip && (!self.motion.has_come() || self.motion.is_going()) {
            self.motion.come();
            cx.notify();
        }
        if self.ticked.take_if(|since| since.elapsed() >= TICKED_FOR).is_some() {
            self.motion.go();
            cx.notify();
        }
        if self.is_working() && (!motion::is_reduced() || self.view == View::Pasted) {
            cx.notify();
        }
        // what's shown only for a while has to be drawn again to go away
        let passed = |since: Instant, length: Duration| since.elapsed() >= length && since.elapsed() < length * 2;
        if self.using.as_ref().is_some_and(|(_, since)| passed(*since, USING_FOR))
            || self.view == View::Pasted && passed(self.since, ARRIVE_IN)
            || self.view == View::Listening && passed(self.since, SLIP)
        {
            cx.notify();
        }
        // on its way out nothing on it can be clicked
        let used = !self.is_hidden() && (mouse.on || self.open.is_some());
        (used, std::mem::take(&mut self.asked))
    }

    /// A new window starts out letting clicks through.
    pub fn opened(&mut self) {
        self.motion = Motion::taking(COMES, COMES);
        self.drawn.reset();
    }

    fn ask(&mut self, ask: Ask, cx: &mut Context<Self>) {
        self.open = None;
        self.asked.push(ask);
        cx.notify();
    }

    fn choose_microphone(&mut self, cx: &mut Context<Self>) {
        self.open = match self.open {
            Some(Open::Microphones(_)) => None,
            _ => Some(Open::Microphones(mic::all())),
        };
        cx.notify();
    }

    fn show_recent(&mut self, cx: &mut Context<Self>) {
        self.open = if matches!(self.open, Some(Open::Recent)) { None } else { Some(Open::Recent) };
        cx.notify();
    }
}

/// How long ago, in as few letters as will do.
fn ago(time: Duration) -> String {
    match time.as_secs() / 60 {
        0 => "now".into(),
        minutes @ 1..60 => format!("{minutes}m ago"),
        minutes => format!("{}h ago", minutes / 60),
    }
}

/// No sound coming in.
fn flat() -> Div {
    bars([(3., rgb(LIGHT_QUIET)); BARS])
}

impl Pill {
    /// Takes clicks where `part` is drawn, unless it's on its way out.
    fn seen(&self, part: Div) -> Div {
        if self.is_hidden() { part } else { self.drawn.seen(part) }
    }

    fn pill(&self) -> Div {
        self.seen(dark(14.)).items_center().gap(px(6.)).h(px(28.)).px(px(12.)).text_size(px(12.)).whitespace_nowrap()
    }

    /// An icon and a few words.
    fn note(&self, shape: Icon, colour: u32, words: &'static str) -> Div {
        self.pill().child(icon(shape, 14., colour)).child(words)
    }

    /// The button for recent dictations, where there are any.
    fn with_recent(&self, note: Div, cx: &mut Context<Self>) -> Div {
        if self.recent.is_empty() {
            return note;
        }
        note.pr(px(3.)).child(
            round_button("recent", Icon::Clock, 22., false)
                .on_click(cx.listener(|this, _, _, cx| this.show_recent(cx))),
        )
    }

    /// What went wrong or changed, with a button to do something about it.
    fn card(
        &self,
        shape: Icon,
        title: SharedString,
        words: &'static str,
        button: Option<gpui::Stateful<Div>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let colour = if matches!(shape, Icon::Warn | Icon::Bad) { WARN } else { GOOD };
        self.seen(dark(16.))
            .flex_col()
            .gap(px(12.))
            .w(px(240.))
            .p(px(11.))
            .text_size(px(13.))
            .line_height(px(17.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .pr(px(18.))
                            .child(icon(shape, 14., colour))
                            .child(div().flex_1().min_w_0().truncate().child(title)),
                    )
                    .child(div().text_color(rgb(LIGHT_BODY)).child(words)),
            )
            .children(button.map(|button| div().flex().justify_end().child(button)))
            .child(
                div().absolute().top(px(5.)).right(px(5.)).child(
                    round_button("dismiss", Icon::Close, 24., false)
                        .on_click(cx.listener(|this, _, _, cx| this.ask(Ask::Dismiss, cx))),
                ),
            )
    }

    fn choose_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        light_button("choose", "Choose microphone", 26.)
            .on_click(cx.listener(|this, _, _, cx| this.choose_microphone(cx)))
    }

    /// How high bar `n` is for the voice heard last.
    fn voice(&self, n: usize) -> f32 {
        3. + (TALLEST[n] - 3.) * self.levels[n.abs_diff(BARS / 2)]
    }

    /// The words are being read, or on their way into the app.
    fn is_working(&self) -> bool {
        self.view == View::Finishing || self.view == View::Pasted && self.since.elapsed() < ARRIVE_IN
    }

    /// The bars keep a voice's shape, and a light runs along them.
    fn working(&self) -> Div {
        let at = motion::beat(self.made);
        let settled = match self.view {
            View::Finishing if !motion::is_reduced() => (self.since.elapsed().as_secs_f32() / SETTLE).min(1.),
            _ => 1.,
        };
        let bars = bars((0..BARS).map(|n| {
            let lit = lit(n, BARS, at);
            let height = self.voice(n) * (1. - settled) + TALLEST[n] * (0.6 + 0.3 * lit) * settled;
            (height, Rgba { a: 1. - 0.7 * (1. - lit) * settled, ..rgb(VOICE) })
        }));
        self.pill().px(px(14.)).child(bars)
    }

    fn listening(&self, cx: &mut Context<Self>) -> Div {
        let now = Instant::now();
        let prompt = self.prompt.filter(|(_, until)| now < *until).map(|(words, _)| words);
        let meter = if self.silent { flat() } else { bars((0..BARS).map(|n| (self.voice(n), rgb(VOICE)))) };
        let ends = self.hands_free && prompt.is_none();
        let pill = self.pill().pl(px(14.)).pr(px(if ends { 3. } else { 14. })).child(
            div()
                .id("meter")
                .flex()
                .items_center()
                .gap(px(6.))
                .h_full()
                .on_click(cx.listener(|this, _, _, cx| this.choose_microphone(cx)))
                .child(meter)
                .children(prompt),
        );
        if !ends {
            return pill;
        }
        pill.gap(px(3.))
            .child(
                round_button("cancel", Icon::Close, 22., false)
                    .ml(px(4.))
                    .on_click(cx.listener(|this, _, _, cx| this.ask(Ask::Cancel, cx))),
            )
            .child(
                round_button("finish", Icon::Check, 22., true)
                    .on_click(cx.listener(|this, _, _, cx| this.ask(Ask::Finish, cx))),
            )
    }

    /// "Using Built-in microphone", which opens the list.
    fn using_label(&self, microphone: &Microphone, cx: &mut Context<Self>) -> Div {
        self.pill().px(px(0.)).child(
            div()
                .id("using")
                .flex()
                .items_center()
                .gap(px(6.))
                .h_full()
                .max_w(px(260.))
                .pl(px(10.))
                .pr(px(9.))
                .on_click(cx.listener(|this, _, _, cx| this.choose_microphone(cx)))
                .child(icon(Icon::Mic, 14., crate::look::LIGHT))
                .child(div().min_w_0().truncate().child(format!("Using {}", microphone.label())))
                .child(icon(Icon::Down, 12., LIGHT_QUIET)),
        )
    }

    fn microphones(&self, microphones: &[Microphone], cx: &mut Context<Self>) -> Div {
        let chosen = match &self.using {
            Some((microphone, _)) => Some(microphone.name.clone()),
            None => crate::settings::load().microphone,
        };
        let level = (self.view == View::Listening).then_some(self.levels[0]);
        let this = cx.entity().downgrade();
        let pick = move |name: String, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.ask(Ask::Use(name), cx));
        };
        self.drawn.seen(mic_list::draw(microphones, chosen.as_deref(), level, pick))
    }

    fn recent(&self, cx: &mut Context<Self>) -> Div {
        self.drawn.seen(dark(16.)).flex_col().w(px(240.)).p(px(4.)).text_size(px(12.)).children(
            self.recent.iter().enumerate().map(|(n, (text, at))| {
                let copied = text.clone();
                div()
                    .id(("recent", n))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(9.))
                    .hover(|style| style.bg(rgba(0xffffff14)))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask(Ask::Copy(copied.clone()), cx)))
                    .child(div().flex_1().min_w_0().truncate().child(text.replace('\n', " ")))
                    .child(div().flex_none().text_color(rgb(LIGHT_QUIET)).child(ago(at.elapsed())))
            }),
        )
    }

    /// Each goes on on GitHub, where there's room to type: the pill never takes the keyboard.
    fn what_went_wrong(&self, cx: &mut Context<Self>) -> Div {
        let card = self.card(
            Icon::Bad,
            "What went wrong?".into(),
            "Opens GitHub, where anyone can read what you post. You need a free account.",
            None,
            cx,
        );
        let choices = Wrong::DICTATION.into_iter().enumerate().map(|(n, wrong)| {
            div()
                .id(("wrong", n))
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(8.))
                .rounded(px(9.))
                .hover(|style| style.bg(rgba(0xffffff14)))
                .on_click(cx.listener(move |this, _, _, cx| this.ask(Ask::Report(wrong), cx)))
                .child(wrong.label())
        });
        card.child(div().flex().flex_col().mx(px(-4.)).mb(px(-4.)).children(choices))
    }

    /// What the pill says now, from top to bottom: a card, or the pill with what belongs above it.
    fn parts(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let warn = |words| self.note(Icon::Warn, WARN, words);
        let leaving = self.is_hidden();
        let main = match if leaving { self.last } else { self.view } {
            View::Hidden => return Vec::new(),
            View::Pasted if let Some(since) = self.ticked => {
                self.note(Icon::Check, GOOD, "Pasted").opacity(motion::come(since, 0, FADES))
            }
            View::Pasted if leaving => self.note(Icon::Check, GOOD, "Pasted"),
            View::Listening if !leaving && !self.hands_free && self.since.elapsed() < SLIP => return Vec::new(),
            View::Listening => self.listening(cx),
            View::Finishing => self.working(),
            // most of the time they arrive, and there's nothing to say
            View::Pasted if self.is_working() => self.working(),
            View::Pasted => self.with_recent(
                self.note(
                    Icon::Check,
                    GOOD,
                    if cfg!(windows) { "Pasted. Not there? Press Ctrl+V" } else { "Pasted. Not there? Press ⌘V" },
                ),
                cx,
            ),
            View::Copied => {
                let note = self.note(
                    Icon::Copy,
                    GOOD,
                    if cfg!(windows) { "Copied. Press Ctrl+V" } else { "Copied. Press ⌘V" },
                );
                // the reason it wasn't pasted, where it's one they can do something about
                let (label, ask) = match deliver::blocked() {
                    Blocked::No => return vec![self.with_recent(note, cx)],
                    Blocked::NotAllowed => ("Let it paste", Ask::AllowPasting),
                    Blocked::UntilRestart => ("Restart to paste", Ask::Restart),
                };
                let button = light_button("allow-pasting", label, 20.)
                    .on_click(cx.listener(move |this, _, _, cx| this.ask(ask.clone(), cx)));
                note.pr(px(3.)).child(button)
            }
            View::Cancelled => self.pill().pr(px(3.)).child("Cancelled").child(
                light_button("undo", "Undo", 20.).on_click(cx.listener(|this, _, _, cx| this.ask(Ask::Undo, cx))),
            ),
            View::Learned => {
                let title = match &self.learned {
                    Some((heard, spelled)) => format!("{heard} → {spelled}").into(),
                    None => "New word".into(),
                };
                let undo = light_button("unlearn", "Undo", 26.)
                    .on_click(cx.listener(|this, _, _, cx| this.ask(Ask::Unlearn, cx)));
                self.card(Icon::Check, title, "Loudpaper will spell it this way from now on.", Some(undo), cx)
            }
            View::Done => self.note(Icon::Check, GOOD, "Done"),
            View::HowWasIt => {
                let thumb = |id, shape, good, cx: &mut Context<Self>| {
                    round_button(id, shape, 22., false)
                        .on_click(cx.listener(move |this, _, _, cx| this.ask(Ask::How(good), cx)))
                };
                let thumbs = [thumb("good", Icon::Good, true, cx), thumb("bad", Icon::Bad, false, cx)];
                self.pill().pr(px(3.)).child("How was that?").child(div().flex().gap(px(2.)).children(thumbs))
            }
            View::WhatWentWrong => self.what_went_wrong(cx),
            View::Thanks => self.note(Icon::Check, GOOD, "Thanks!"),
            View::Awake => self.pill().px(px(14.)).child(flat()).child("Go ahead"),
            View::HeardNothing => self.note(Icon::Mic, WARN, "Didn’t catch that"),
            View::Error(Problem::ReadFailed) => warn("Couldn’t read that. Try again"),
            View::Error(Problem::DiskFull) => warn("Disk nearly full: notes go on, sound isn’t kept"),
            View::Error(Problem::NotesNotSaved) => warn("Meeting notes can’t be saved. Is the disk full?"),
            View::Error(Problem::PasteFailed) => self.with_recent(warn("Couldn’t paste. Try again"), cx),
            View::Error(Problem::MicrophoneTaken) => self
                .pill()
                .bg(rgb(RED_FILL))
                .border_color(rgba(0xffffff26))
                .child(icon(Icon::Warn, 14., 0xffffff))
                .child("Another app is using your mic"),
            View::Error(Problem::MicrophoneBlocked) => {
                let button = light_button("allow", "Open settings", 26.)
                    .on_click(cx.listener(|this, _, _, cx| this.ask(Ask::AllowMicrophone, cx)));
                let title = "Loudpaper can’t use the mic".into();
                self.card(
                    Icon::Warn,
                    title,
                    if cfg!(windows) { "Allow it in Windows Settings." } else { "Allow it in System Settings." },
                    Some(button),
                    cx,
                )
            }
            View::Error(Problem::MicrophoneDevice) => {
                let (title, button) = ("No microphone found".into(), self.choose_button(cx));
                self.card(Icon::Warn, title, "Plug one in, or pick another one.", Some(button), cx)
            }
            View::Error(Problem::LidClosed) => {
                let (title, button) = ("Your laptop lid is closed".into(), self.choose_button(cx));
                self.card(Icon::Warn, title, "The built-in mic can’t be used while it’s closed.", Some(button), cx)
            }
            View::Error(Problem::ModelMissing) => {
                let status = crate::fetch::fetcher().map(crate::fetch::Fetcher::status).unwrap_or_default();
                let (title, said) = match (status.line(), status.failures.first()) {
                    _ if status.offline => {
                        ("No internet".into(), "Your speech models go on downloading once it’s back.")
                    }
                    (Some(line), _) => (format!("Downloading {line}"), "Try again once it’s in."),
                    (None, Some((pack, _))) => (
                        format!("{} couldn’t be downloaded", pack.name()),
                        if cfg!(windows) {
                            "Choose Set up… from its icon by the clock to try again."
                        } else {
                            "Choose Set up… in the menu bar to try again."
                        },
                    ),
                    (None, None) => (
                        "Speech model missing".into(),
                        if cfg!(windows) {
                            "Choose Set up… from its icon by the clock to download it."
                        } else {
                            "Choose Set up… in the menu bar to download it."
                        },
                    ),
                };
                self.card(Icon::Warn, title.into(), said, None, cx)
            }
        };
        let above = match &self.open {
            Some(Open::Microphones(microphones)) => Some(self.microphones(microphones, cx)),
            Some(Open::Recent) => Some(self.recent(cx)),
            None if self.view != View::Listening || leaving => None,
            None if self.silent && !self.silent_known => {
                let (title, button) = ("No audio received".into(), self.choose_button(cx));
                Some(self.card(Icon::Warn, title, "Is the mic muted? You can pick another one.", Some(button), cx))
            }
            None => self.using.as_ref().filter(|(_, since)| since.elapsed() < USING_FOR).map(|(microphone, since)| {
                let left = USING_FOR.saturating_sub(since.elapsed()).as_millis() as f32 / FADES as f32;
                let label = self.using_label(microphone, cx);
                if motion::is_reduced() { label } else { label.opacity(left.min(1.)) }
            }),
        };
        // a card makes room for the list it opens
        let card = matches!(
            self.view,
            View::Error(Problem::MicrophoneDevice | Problem::LidClosed | Problem::MicrophoneBlocked)
        );
        match above {
            Some(above) if card => vec![above],
            Some(above) => vec![above, main],
            None => vec![main],
        }
    }

    /// The warning about a silent microphone was closed: the dictation goes on.
    pub fn dismiss_silent(&mut self, cx: &mut Context<Self>) {
        self.silent_known = true;
        cx.notify();
    }
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn.clear();
        let fades = Duration::from_millis(FADES);
        let naming = self.using.as_ref().map(|(_, since)| since.elapsed());
        if self.motion.moves()
            || self.ticked.is_some_and(|since| motion::is_on(since, FADES))
            || naming.is_some_and(|named| named + fades >= USING_FOR && named < USING_FOR) && !motion::is_reduced()
        {
            window.request_animation_frame();
        }
        let there = self.motion.shown();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .gap(px(10.))
            // up from the edge as it comes, and back down
            .pb(px(BOTTOM - (1. - there) * RISES))
            .opacity(there)
            .font_family(FONT)
            .line_height(px(17.))
            .children(self.parts(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_ago() {
        let after = |seconds| ago(Duration::from_secs(seconds));
        assert_eq!([after(5), after(130), after(3_700)], ["now", "2m ago", "1h ago"]);
    }
}
