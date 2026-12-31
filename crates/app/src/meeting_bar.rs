// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! While meeting notes are taken: a small bar on the right edge of the screen, above other windows. Pointed at, it says
//! how long and which meeting; clicked, it opens to what's being said, the microphone and Stop. It takes clicks, and
//! never the cursor from the call.

use crate::{
    look::{
        DARK, FONT, HAIRLINE, INK, INK_BODY, INK_QUIET, Icon, LIGHT, LIGHT_QUIET, LINE, PAGE, RED, SOFT, VOICE, WARN,
        WARNING, WARNING_INK, YOURS, bars, blend, button, dark, icon, lifted, light_button, lit, mark, quiet_button,
        rgb, rgba,
    },
    meeting,
    meetings_window::notes::{self, Notes, When},
    mic::{self, Microphone},
    mic_list,
    motion::{self, Ease, Glide, Motion, mix},
    overlay::{Drawn, Mouse},
};
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, FontWeight, MouseButton, Rgba, ScrollHandle, SharedString, Task,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*,
    px, size,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};
use voice_core::{Millis, transcript::clock};

/// The window is a strip along the right edge of the screen, as high as it. Where nothing is drawn, clicks go to the
/// app underneath.
const STRIP: f32 = 370.;
const BAR: (f32, f32) = (42., 72.);
const PANEL: (f32, f32) = (320., 430.);
/// From the edge of the screen to the bar, and to the panel.
const BAR_EDGE: f32 = 6.;
const PANEL_EDGE: f32 = 12.;
/// What's left to see of the bar when it's tucked away.
const TUCKED: f32 = 8.;
/// Tucked away after this long with nobody talking.
const TUCK_AFTER: Duration = Duration::from_secs(30);
/// This loud counts as talking: well above a quiet room, below a quiet voice.
const TALKING: f32 = 0.2;
/// How far the bar and the panel slide as they come in and go.
const SLIDE: f32 = 48.;
/// How long it takes to open and to fold, to tuck away and come back out, and the words beside it to come and go.
const OPENS: u64 = 200;
const FOLDS: u64 = 200;
const TUCKS: u64 = 320;
const RETURNS: u64 = 200;
const TELLS: u64 = 160;
const HUSHES: u64 = 120;
/// How high each bar of the sound meter goes with a loud voice, how often they move on, and how long they reach back.
const TALLEST: [f32; 4] = [8., 13., 16., 11.];
const METER_EVERY: Duration = Duration::from_millis(90);
/// How long it says it can't hear you before only the sign stays.
const WARN_FOR: Duration = Duration::from_secs(12);
/// The mouse has to move this far, in points, for a click to be a drag.
const DRAG: f32 = 3.;
/// How often it looks for new words.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// The latest turns shown. The whole meeting is in the Meetings window.
const TURNS: usize = 80;
/// How near its end, in points, scrolled down counts as following the new lines.
const AT_END: f32 = 48.;

/// What was clicked, for the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Stop,
    /// Use this microphone from now on, by name.
    Use(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Listening,
    /// Stopped, with its last sentences still being read.
    Finishing,
}

/// Whether the call's other side is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Others {
    Heard,
    /// macOS's question about it is still on screen.
    Waiting,
    /// System Audio Recording is turned off for Loudpaper.
    Off,
    Failed,
}

impl Others {
    /// What's said when they aren't.
    pub fn problem(self) -> Option<&'static str> {
        match self {
            Self::Heard => None,
            Self::Waiting => Some("Only you are recorded. Click Allow in macOS’s message"),
            Self::Off => Some("Only you are recorded, not the others"),
            Self::Failed => Some("The others can’t be recorded this time"),
        }
    }
}

pub const AUDIO_SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

/// How the meeting is getting on, at every look.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub doing: Doing,
    pub elapsed: Millis,
    /// Whether its sound is kept, and if so whether to listen to again rather than for testing.
    pub keeps_audio: Option<bool>,
    /// Nothing at all comes from the microphone.
    pub silent: bool,
    pub microphone: Option<Microphone>,
    /// "Slack call", when it's one.
    pub call: Option<&'static str>,
    /// Google Meet is behind another tab, so nobody's name can be read.
    pub covered: bool,
    pub others: Others,
}

/// What's said about that, where there's room.
pub const COVERED: &str = "No names while a tab is over Google Meet. Give Meet a window of its own.";

/// Where it was left, for the next meeting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// The middle of the bar, from the top of the screen; None where it starts out.
    y: Option<f32>,
    open: bool,
}

/// What the bar says beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Telling {
    Silent,
    Others(&'static str),
    Covered,
    /// How long and which meeting.
    About,
}

struct Grab {
    mouse: f32,
    y: f32,
}

pub struct MeetingBar {
    file: PathBuf,
    notes: Notes,
    /// The file's length and time when last read: it's read again when they change.
    read_at: Option<(u64, Option<SystemTime>)>,
    /// What each side has said so far of a sentence not yet ended.
    live: [Option<String>; 2],
    now: Now,
    silent_since: Option<Instant>,
    covered_since: Option<Instant>,
    /// Since when the other side isn't recorded, and why not.
    others_since: Option<Instant>,
    /// The latest loudness, newest first, and the loudest since the meter last moved.
    levels: [f32; 4],
    loudest: f32,
    metered: Instant,
    /// Someone last talked, or the mouse was here.
    busy_at: Instant,
    pointed: bool,
    place: Place,
    /// How far it's open, 0 the bar and 1 the panel, and how far the bar is tucked away.
    opened: Glide,
    tucked: Glide,
    /// What it says beside it, or said and is fading, and how much of that is there.
    telling: Option<Telling>,
    told: Glide,
    /// The height of the strip.
    height: f32,
    grab: Option<Grab>,
    dragged: bool,
    list: Option<Vec<Microphone>>,
    asked: Vec<Ask>,
    made: Instant,
    scroll: ScrollHandle,
    /// All of it, coming in and going.
    motion: Motion,
    drawn: Drawn,
}

/// The strip of the screen its window takes.
pub fn strip(cx: &App) -> Option<Bounds<gpui::Pixels>> {
    let screen = cx.primary_display()?.visible_bounds();
    let size = size(px(STRIP), screen.size.height);
    Some(Bounds { origin: point(screen.right() - size.width, screen.top()), size })
}

/// Opens the window `view` is drawn in.
pub fn open(
    view: Entity<MeetingBar>,
    strip: Bounds<gpui::Pixels>,
    cx: &mut App,
) -> Task<gpui::Result<WindowHandle<MeetingBar>>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(strip)),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // `overlay::float` shows it
        // (Windows only puts it in its place when it is shown at once, which leaves the cursor alone)
        show: cfg!(windows),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    cx.open_window(options, |_, _| view)
}

/// The middle of something `tall`, kept on a strip this high.
fn kept_on(y: f32, tall: f32, height: f32) -> f32 {
    let least = tall / 2. + PANEL_EDGE;
    y.min(height - least).max(least)
}

/// What to call the meeting: its own name, or the call's while it only has the date.
fn title(named: Option<&str>, call: Option<&'static str>) -> SharedString {
    match named.map(str::trim).filter(|name| !name.is_empty() && When::from_name(name).is_none()) {
        Some(name) => name.to_string().into(),
        None => call.unwrap_or("Meeting").into(),
    }
}

impl MeetingBar {
    pub fn new(file: PathBuf, place: Place, height: f32, now: Now, cx: &mut Context<Self>) -> Self {
        crate::look::load_fonts(cx);
        cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.look(cx)).is_ok() {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        })
        .detach();
        Self {
            file,
            notes: Notes::default(),
            read_at: None,
            live: [None, None],
            now,
            silent_since: None,
            covered_since: None,
            others_since: None,
            levels: [0.; 4],
            loudest: 0.,
            metered: Instant::now(),
            busy_at: Instant::now(),
            pointed: false,
            place,
            opened: Glide::at(if place.open { 1. } else { 0. }),
            tucked: Glide::at(0.),
            telling: None,
            told: Glide::at(0.),
            height,
            grab: None,
            dragged: false,
            list: None,
            asked: Vec::new(),
            made: Instant::now(),
            scroll: ScrollHandle::new(),
            motion: Motion::default(),
            drawn: Drawn::default(),
        }
    }

    pub fn file(&self) -> &std::path::Path {
        &self.file
    }

    /// Goes out; its window can be closed once it [`Self::is_gone`].
    pub fn go(&mut self, cx: &mut Context<Self>) {
        self.motion.go();
        self.list = None;
        cx.notify();
    }

    pub fn is_gone(&self) -> bool {
        self.motion.is_gone()
    }

    /// The panel is there, or on its way. Once stopped it folds into the bar, and the next meeting's is open again.
    fn is_open(&self) -> bool {
        self.place.open && self.now.doing == Doing::Listening
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// New lines in the notes, and words still being said. Scrolled to its end, it stays there.
    fn look(&mut self, cx: &mut Context<Self>) {
        let live = if meeting::recording(&self.file) { meeting::live_now() } else { [None, None] };
        let about = std::fs::metadata(&self.file).ok().map(|about| (about.len(), about.modified().ok()));
        if live == self.live && about == self.read_at {
            return;
        }
        self.live = live;
        if about != self.read_at {
            self.read_at = about;
            self.notes = notes::parse(&std::fs::read_to_string(&self.file).unwrap_or_default());
        }
        if -self.scroll.offset().y >= self.scroll.max_offset().y - px(AT_END) {
            self.scroll.scroll_to_bottom();
        }
        self.busy_at = Instant::now();
        cx.notify();
    }

    /// How the meeting is getting on, and how loud it was since the last look, 0 to 1. Draws again only for what shows.
    pub fn tell(&mut self, now: Now, level: f32, cx: &mut Context<Self>) {
        let second = |now: &Now| Now { elapsed: now.elapsed / 1_000, ..now.clone() };
        if second(&now) != second(&self.now) {
            // the seconds only show when it's open or pointed at
            let clock_only = Now { elapsed: self.now.elapsed, ..now.clone() } == self.now;
            if now.silent != self.now.silent {
                self.silent_since = now.silent.then(Instant::now);
            }
            // said beside the bar once a meeting: whoever leaves it so has been told
            if now.covered && self.covered_since.is_none() {
                (self.covered_since, self.busy_at) = (Some(Instant::now()), Instant::now());
            }
            if now.others.problem().is_some() && (self.others_since.is_none() || now.others != self.now.others) {
                (self.others_since, self.busy_at) = (Some(Instant::now()), Instant::now());
            }
            self.now = now;
            if !clock_only || self.is_open() || self.pointed {
                cx.notify();
            }
        }
        self.loudest = self.loudest.max(level);
        if self.metered.elapsed() >= METER_EVERY {
            self.metered = Instant::now();
            let loudest = std::mem::take(&mut self.loudest);
            if loudest >= TALKING {
                self.busy_at = Instant::now();
            }
            let before = self.heights();
            self.levels.rotate_right(1);
            self.levels[0] = loudest;
            if before != self.heights() && self.tucked.now() < 1. {
                cx.notify();
            }
        }
    }

    /// Call at every look while its window is open: what was clicked.
    pub fn tend(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<Ask> {
        let mouse = self.drawn.mouse(window);
        if self.motion.is_going() {
            return Vec::new();
        }
        if !self.motion.has_come() {
            self.motion.come();
            cx.notify();
        }
        self.moved(mouse, cx);
        let open = if self.is_open() { 1. } else { 0. };
        if self.opened.to() != open {
            self.opened.go(open, if open == 1. { OPENS } else { FOLDS }, Ease::Out);
            self.list = None;
            cx.notify();
        }
        let tucked = !self.is_open()
            && self.list.is_none()
            && !self.pointed
            // the sign that it can't hear you stays
            && !self.now.silent
            && self.now.doing == Doing::Listening
            && self.busy_at.elapsed() >= TUCK_AFTER;
        if tucked != (self.tucked.to() == 1.) {
            match tucked {
                true => self.tucked.go(1., TUCKS, Ease::InOut),
                false => self.tucked.go(0., RETURNS, Ease::Out),
            }
            cx.notify();
        }
        if self.now.doing != Doing::Listening && !motion::is_reduced() {
            // the light running along the bars
            cx.notify();
        }
        // the words beside the sign have to be drawn again to go away
        let gone = |since: Option<Instant>| {
            since.map(|since| since.elapsed()).is_some_and(|since| since >= WARN_FOR && since < WARN_FOR * 2)
        };
        if gone(self.silent_since) || gone(self.covered_since) || gone(self.others_since) {
            cx.notify();
        }
        std::mem::take(&mut self.asked)
    }

    fn moved(&mut self, mouse: Mouse, cx: &mut Context<Self>) {
        if mouse.pressed && !mouse.near && self.grab.is_none() && self.list.take().is_some() {
            cx.notify();
        }
        if mouse.near {
            self.busy_at = Instant::now();
        }
        if self.pointed != mouse.near {
            self.pointed = mouse.near;
            cx.notify();
        }
        match &self.grab {
            Some(_) if !mouse.pressed => self.grab = None,
            Some(grab) => {
                let by = f32::from(mouse.at.y) - grab.mouse;
                if self.dragged || by.abs() >= DRAG {
                    self.dragged = true;
                    let y = kept_on(grab.y + by, self.tall(), self.height);
                    if self.place.y != Some(y) {
                        self.place.y = Some(y);
                        cx.notify();
                    }
                }
            }
            None => {}
        }
    }

    fn tall(&self) -> f32 {
        if self.is_open() { PANEL.1 } else { BAR.1 }
    }

    /// The middle of the bar, or of the panel, or on its way between.
    fn y(&self) -> f32 {
        let at = |tall| kept_on(self.place.y.unwrap_or(self.height * 0.42), tall, self.height);
        mix(at(BAR.1), at(PANEL.1), self.opened.now())
    }

    /// Whether it says it can't hear you, beside the sign.
    fn warns(&self) -> bool {
        self.silent_since.is_some_and(|since| since.elapsed() < WARN_FOR)
    }

    fn grabbed(&mut self, y: f32) {
        self.grab = Some(Grab { mouse: y, y: self.y() });
        self.dragged = false;
    }

    fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.place.open = open;
        self.list = None;
        if open {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn choose_microphone(&mut self, cx: &mut Context<Self>) {
        self.list = if self.list.is_some() { None } else { Some(mic::all()) };
        cx.notify();
    }

    fn heights(&self) -> [u32; 4] {
        // the newest sound on the second bar, the older ones around it
        let level = |n: usize| self.levels[[1, 0, 2, 3][n]];
        std::array::from_fn(|n| (3. + (TALLEST[n] - 3.) * level(n)).round() as u32)
    }

    /// The sound meter, or a light running along it while the notes are finished.
    fn meter(&self) -> Div {
        if self.now.doing == Doing::Listening {
            return bars(self.heights().map(|height| (height as f32, rgb(VOICE))));
        }
        let at = motion::beat(self.made);
        bars((0..TALLEST.len()).map(|n| {
            let lit = lit(n, TALLEST.len(), at);
            (TALLEST[n] * (0.6 + 0.3 * lit), Rgba { a: 0.3 + 0.7 * lit, ..rgb(VOICE) })
        }))
    }

    fn title(&self) -> SharedString {
        title(self.notes.title.as_deref(), self.now.call)
    }

    /// What it has to say beside it: while pointed at, or when something's wrong.
    fn tells(&self) -> Option<Telling> {
        if self.is_open() || self.tucked.to() == 1. {
            return None;
        }
        let told = |since: Option<Instant>| self.pointed || since.is_some_and(|since| since.elapsed() < WARN_FOR);
        if self.now.doing == Doing::Listening {
            if self.now.silent && (self.warns() || self.pointed) {
                return Some(Telling::Silent);
            }
            if let Some(problem) = self.now.others.problem().filter(|_| told(self.others_since)) {
                return Some(Telling::Others(problem));
            }
            if self.now.covered && told(self.covered_since) {
                return Some(Telling::Covered);
            }
        }
        (self.pointed && self.grab.is_none()).then_some(Telling::About)
    }

    /// The box with that in it.
    fn tip(&self, telling: Telling, cx: &mut Context<Self>) -> Div {
        let tip =
            || dark(14.).items_center().gap(px(6.)).h(px(28.)).max_w(px(290.)).text_size(px(12.)).whitespace_nowrap();
        match telling {
            Telling::Silent => {
                let choose = light_button("choose", "Choose mic", 20.)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_microphone(cx)));
                tip().pl(px(12.)).pr(px(3.)).child("Can’t hear you").child(choose)
            }
            Telling::Others(problem) => {
                let sign = icon(Icon::Warn, 14., WARN);
                let turn_on = (self.now.others == Others::Off).then(|| {
                    light_button("others", "Turn on", 20.)
                        .on_click(|_, _, _| crate::onboarding::open_settings(AUDIO_SETTINGS))
                });
                let tip = tip().max_w(px(380.)).pl(px(12.)).pr(px(if turn_on.is_some() { 3. } else { 12. }));
                tip.child(sign).child(problem).children(turn_on)
            }
            Telling::Covered => {
                let sign = icon(Icon::People, 14., WARN);
                tip().px(px(12.)).child(sign).child("No names: a tab is over Google Meet")
            }
            Telling::About => {
                let words: SharedString = match self.now.doing {
                    Doing::Listening => clock(self.now.elapsed).into(),
                    Doing::Finishing => "Finishing…".into(),
                };
                tip()
                    .px(px(12.))
                    .child(div().flex_none().child(words))
                    .child(div().min_w_0().truncate().text_color(rgb(LIGHT_QUIET)).child(self.title()))
            }
        }
    }

    /// What's on the bar: Loudpaper's sign, and the sound.
    fn face(&self) -> Div {
        let silent = self.now.silent && self.now.doing == Doing::Listening;
        let meter =
            if silent { icon(Icon::Mic, 16., WARN).into_any_element() } else { self.meter().into_any_element() };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(mark(16., LIGHT))
            .child(meter)
    }

    /// The bar. Tucked away it's the same one, slid out of the screen until only its edge is left, until something
    /// happens or it's pointed at.
    fn bar(&self, cx: &mut Context<Self>) -> Div {
        let away = self.tucked.now();
        let pressed = cx.listener(|this, event: &gpui::MouseDownEvent, _, _| this.grabbed(event.position.y.into()));
        let bar = dark(BAR.0 / 2.).w(px(BAR.0)).h(px(BAR.1)).child(
            div()
                .id("bar")
                .size_full()
                .on_mouse_down(MouseButton::Left, pressed)
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.dragged {
                        this.set_open(true, cx);
                    }
                }))
                .child(self.face().opacity(1. - away)),
        );
        let told = self.told.now();
        let tip = self.telling.filter(|_| told > 0.).map(|telling| {
            let tip = self.tip(telling, cx).left(px((1. - told) * 8.)).opacity(told);
            // on its way out there's nothing to point at
            if self.told.to() == 1. { self.drawn.seen(tip) } else { tip }
        });
        div()
            .absolute()
            .right(px(mix(BAR_EDGE, TUCKED - BAR.0, away)))
            .top(px(self.y() - BAR.1 / 2.))
            .h(px(BAR.1))
            .flex()
            .items_center()
            .gap(px(8.))
            .children(tip)
            .child(self.drawn.seen(bar))
    }

    /// On its way from the bar to the panel, or back: one box that grows, with what's on each fading into the other.
    fn between(&self, open: f32, cx: &mut Context<Self>) -> Div {
        let (wide, tall) = (mix(BAR.0, PANEL.0, open), mix(BAR.1, PANEL.1, open));
        let (face, inside) = ((1. - open / 0.4).max(0.), ((open - 0.3) / 0.7).max(0.));
        let part = || div().absolute().top_0().right_0();
        let panel = part().w(px(PANEL.0)).h(px(PANEL.1)).opacity(inside).child(self.inside(cx));
        let shown = div()
            .absolute()
            .right(px(mix(BAR_EDGE, PANEL_EDGE, open)))
            .top(px(self.y() - tall / 2.))
            .w(px(wide))
            .h(px(tall))
            .rounded(px(mix(BAR.0 / 2., 20., open)))
            .overflow_hidden()
            .bg(blend(rgb(DARK), rgb(PAGE), (open * 1.6).min(1.)))
            .border_1()
            .border_color(rgba(LINE))
            .shadow(lifted(16., 36., 0x00000073))
            .child(panel)
            .child(part().w(px(BAR.0)).h(px(BAR.1)).opacity(face).child(self.face()));
        self.drawn.seen(shown)
    }

    fn bubble(&self, who: Option<String>, you: bool, words: &str, quiet: bool) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .when(you, |d| d.items_end())
            .when(!you, |d| d.items_start())
            .children(who.map(|who| div().px(px(4.)).text_size(px(12.)).text_color(rgb(INK_QUIET)).child(who)))
            .child(
                div()
                    .max_w(px(230.))
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(16.))
                    .bg(rgba(if you { YOURS } else { SOFT }))
                    .text_color(rgb(if quiet { INK_QUIET } else { INK }))
                    .line_height(px(20.))
                    .child(words.to_string()),
            )
    }

    fn said(&self) -> AnyElement {
        let quiet =
            self.notes.turns.is_empty() && self.notes.sections.is_empty() && self.live.iter().all(Option::is_none);
        if quiet {
            let words = if self.now.doing == Doing::Listening { "Listening…" } else { "Nothing was said" };
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(INK_QUIET))
                .child(words)
                .into_any_element();
        }
        let left_out = self.notes.turns.len().saturating_sub(TURNS);
        let turns = self.notes.turns.iter().skip(left_out).flat_map(|turn| {
            turn.paragraphs.iter().enumerate().map(|(n, words)| {
                let who = (n == 0).then(|| format!("{} · {}", turn.speaker, clock(turn.at)));
                self.bubble(who, turn.is_you(), words, false)
            })
        });
        // still being said: in grey, until the sentence ends and its words come from the full read
        let live = self
            .live
            .iter()
            .enumerate()
            .filter_map(|(side, said)| said.as_deref().map(|said| self.bubble(None, side == 0, said, true)));
        // as when only the microphone can be heard
        let sections = self.notes.sections.iter().map(|section| {
            div()
                .text_size(px(13.))
                .text_color(rgb(INK_QUIET))
                .child(div().font_weight(FontWeight::MEDIUM).child(section.heading.clone()))
                .children(section.paragraphs.iter().cloned().map(|line| div().child(line)))
        });
        let more = (left_out > 0).then(|| {
            div()
                .text_size(px(12.))
                .text_color(rgb(INK_QUIET))
                .child("What was said before this is in the Meetings window.")
        });
        div()
            .id("said")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(14.))
            .py(px(6.))
            .child(
                // from the bottom up while there's little
                div()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .min_h(px(320.))
                    .gap(px(10.))
                    .children(more)
                    .children(turns)
                    .children(live)
                    .children(sections),
            )
            .into_any_element()
    }

    fn foot(&self, cx: &mut Context<Self>) -> Div {
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(45.))
            .px(px(10.))
            .border_t_1()
            .border_color(rgba(HAIRLINE))
            .text_size(px(13.))
            .text_color(rgb(INK_QUIET));
        let words = match self.now.doing {
            Doing::Finishing => "Finishing…",
            Doing::Listening => {
                let silent = self.now.silent;
                let name = match &self.now.microphone {
                    _ if silent => "Can’t hear you".to_string(),
                    Some(microphone) => microphone.label().to_string(),
                    None => "Microphone".into(),
                };
                let microphone = div()
                    .id("microphone")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded_full()
                    .text_color(rgb(INK_BODY))
                    .hover(|style| style.bg(rgba(SOFT)))
                    .on_click(cx.listener(|this, _, _, cx| this.choose_microphone(cx)))
                    .child(icon(Icon::Mic, 14., if silent { RED } else { INK_BODY }))
                    .child(div().min_w_0().truncate().child(name));
                let stop = button("stop", "Stop", false)
                    .flex_row_reverse()
                    .child(icon(Icon::Stop, 14., INK))
                    .on_click(cx.listener(|this, _, _, _| this.asked.push(Ask::Stop)));
                return foot.child(microphone).child(div().flex_none().child(clock(self.now.elapsed))).child(stop);
            }
        };
        foot.justify_center().text_color(rgb(INK_BODY)).child(words)
    }

    /// What's on the panel.
    fn inside(&self, cx: &mut Context<Self>) -> Div {
        let pressed = cx.listener(|this, event: &gpui::MouseDownEvent, _, _| this.grabbed(event.position.y.into()));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .pb(px(8.))
            .pl(px(16.))
            .pr(px(10.))
            .child(
                div()
                    .id("head")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .on_mouse_down(MouseButton::Left, pressed)
                    .child(self.meter())
                    .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(self.title())),
            )
            .child(
                quiet_button("shrink", Icon::Shrink, 28.)
                    .on_click(cx.listener(|this, _, _, cx| this.set_open(false, cx))),
            );
        let told = |sign: Icon, words: &'static str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .mx(px(10.))
                .mb(px(4.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(10.))
                .bg(rgb(WARNING))
                .text_size(px(13.))
                .line_height(px(17.))
                .text_color(rgb(WARNING_INK))
                .child(icon(sign, 14., WARNING_INK))
                .child(div().flex_1().min_w_0().child(words))
        };
        // nothing's wrong, so it isn't in yellow
        let noted = |words: &'static str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .pb(px(6.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(INK_QUIET))
                .child(icon(Icon::Wave, 14., INK_QUIET))
                .child(div().flex_1().min_w_0().child(words))
        };
        let kept = self.now.keeps_audio.map(|small| match small {
            true => noted("Sound is kept on this Mac. Let the others know."),
            false => noted("Sound is kept for testing. Let the others know."),
        });
        let covered = (self.now.covered && self.now.doing == Doing::Listening).then(|| told(Icon::People, COVERED));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(head)
            .children(kept)
            .children(covered)
            .child(self.said())
            .child(self.foot(cx))
    }

    fn panel(&self, cx: &mut Context<Self>) -> Div {
        self.drawn.seen(
            div()
                .absolute()
                .right(px(PANEL_EDGE))
                .top(px(self.y() - PANEL.1 / 2.))
                .w(px(PANEL.0))
                .h(px(PANEL.1))
                .rounded(px(20.))
                .bg(rgb(PAGE))
                .border_1()
                .border_color(rgba(LINE))
                .shadow(lifted(16., 36., 0x00000073))
                .child(self.inside(cx)),
        )
    }

    /// The list of microphones: beside the bar, or over the panel above its button.
    fn list(&self, microphones: &[Microphone], cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let pick = move |name: String, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.list = None;
                this.asked.push(Ask::Use(name));
                cx.notify();
            });
        };
        let chosen = self.now.microphone.as_ref().map(|microphone| microphone.name.as_str());
        let list = self.drawn.seen(mic_list::draw(microphones, chosen, None, pick));
        let (y, height) = (self.y(), self.height);
        let around = div().absolute();
        match self.is_open() {
            true => around
                .right(px(PANEL_EDGE + PANEL.0 - mic_list::WIDTH - 10.))
                .bottom(px(height - y - PANEL.1 / 2. + 50.)),
            false if y < height / 2. => around.right(px(BAR_EDGE + BAR.0 + 8.)).top(px(y - BAR.1 / 2.)),
            false => around.right(px(BAR_EDGE + BAR.0 + 8.)).bottom(px(height - y - BAR.1 / 2.)),
        }
        .child(list)
    }
}

impl Render for MeetingBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn.clear();
        let tells = self.tells();
        if tells.is_some() != (self.told.to() == 1.) {
            match tells {
                Some(_) => self.told.go(1., TELLS, Ease::Out),
                None => self.told.go(0., HUSHES, Ease::In),
            }
        }
        // what it said stays while it fades
        self.telling = tells.or(self.telling);
        if [self.opened, self.tucked, self.told].iter().any(Glide::moves) || self.motion.moves() {
            window.request_animation_frame();
        }
        let there = self.motion.shown();
        let shown = match self.opened.now() {
            0. => self.bar(cx),
            1. => self.panel(cx),
            open => self.between(open, cx),
        };
        div()
            .size_full()
            .relative()
            .font_family(FONT)
            .text_size(px(14.))
            .line_height(px(18.))
            .text_color(rgb(INK))
            .child(div().absolute().size_full().top_0().left(px((1. - there) * SLIDE)).opacity(there).child(shown))
            .children(self.list.as_ref().map(|microphones| self.list(microphones, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn called_by_its_name_or_the_call_until_it_has_one() {
        assert_eq!(title(Some("Meeting 2026-12-16 21.40"), Some("Slack call")), "Slack call");
        assert_eq!(title(Some("Meeting 2026-12-16 21.40"), None), "Meeting");
        assert_eq!(title(Some("Booking page review"), Some("Slack call")), "Booking page review");
        assert_eq!(title(None, None), "Meeting");
    }

    #[test]
    fn stays_on_the_screen() {
        assert_eq!(kept_on(-50., 72., 900.), 48.);
        assert_eq!(kept_on(2_000., 72., 900.), 852.);
        assert_eq!(kept_on(100., 430., 900.), 227.);
        assert_eq!(kept_on(400., 430., 900.), 400.);
        assert_eq!(kept_on(400., 430., 300.), 227., "on a screen too low for it, its top stays on");
    }
}
