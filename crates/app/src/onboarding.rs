// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The setup window: the two permissions the app needs, the 🌐 key, how long meetings' sound is kept, connecting AI
//! apps, and a first dictation.

use crate::{
    ai_apps::{self, APPS, App as AiApp},
    deliver,
    face::{self, Alive},
    fetch::{self, Pack},
    gemini::{self, Adding},
    kept_audio,
    local_notes::{self, Writer},
    login_item,
    look::{
        self, CARD, CLAY, FONT, HAIRLINE, INK, INK_BODY, INK_QUIET, Icon, LIGHT, LIGHT_QUIET, LINE, LINE_POINTED, PAGE,
        Press, RED, SIDE, SWITCH_OFF, VOICE, YOURS, app_icon, bars, button, dark, icon, rgb, rgba, switch,
    },
    meetings_window::parts::{handle, title},
    mic,
    motion::{self, Ease, Glide, mix},
    own_ai::{self, Trying},
    reply, settings,
    shortcut::recording::{Asking, Look},
};
use gpui::{
    ActivationPolicy, AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent,
    SharedString, Stateful, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    point, prelude::*, px, size,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use voice_core::{
    Language,
    hold::TalkKey,
    onboarding::{Checks, Permission, Step, done, steps},
    settings::{AUDIO_DAYS, OwnAi},
};

const WIDTH: f32 = 880.;
const HEIGHT: f32 = 500.;
/// The picture on the left.
const ART: f32 = 400.;
/// The face in it, at the first step.
const FACE: f32 = 150.;
/// Milliseconds it takes to say a line of the first step, and until the next; the first waits for the face to be one.
const LINE_SAID: u64 = 1_500;
const LINE_EVERY: u64 = 2_600;
const FACE_MADE: u64 = 4_900;
/// After opening Accessibility, how long before offering a restart in case macOS doesn't tell the app it may paste.
const RESTART_AFTER: Duration = Duration::from_secs(12);

/// How long "Allowed" shows before going on by itself.
const SEEN: Duration = Duration::from_millis(1200);

pub const MICROPHONE_SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
pub const ACCESSIBILITY_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
/// From macOS 27.3 Accessibility is called System & App Protection Override (`Privacy_Accessibility` still opens it). Its
/// list has no switches, and macOS neither asks nor adds an app: the person does, with +, and has to choose between every
/// app and some. Before that, everything is as it was.
pub fn is_added_to_a_list() -> bool {
    static IS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS.get_or_init(|| macos_version().is_some_and(|version| adds_to_a_list(&version)))
}

/// Whether that's so on this version of macOS, such as "27.3.1". One that can't be read counts as before.
fn adds_to_a_list(version: &str) -> bool {
    let mut parts = version.trim().split('.').map(|part| part.parse::<u32>().ok());
    let Some(Some(major)) = parts.next() else { return false };
    (major, parts.next().flatten().unwrap_or(0)) >= (27, 3)
}

#[cfg(target_os = "macos")]
fn macos_version() -> Option<String> {
    use std::ffi::{CStr, c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_size: *mut usize,
            new: *mut c_void,
            new_size: usize,
        ) -> c_int;
    }
    let (mut version, none) = ([0u8; 32], std::ptr::null_mut());
    let mut size = version.len();
    // SAFETY: writes at most `size` bytes into `version`, and changes nothing
    let failed =
        unsafe { sysctlbyname(c"kern.osproductversion".as_ptr(), version.as_mut_ptr().cast(), &mut size, none, 0) };
    (failed == 0).then(|| CStr::from_bytes_until_nul(&version).ok()?.to_str().ok().map(str::to_string)).flatten()
}

#[cfg(not(target_os = "macos"))]
fn macos_version() -> Option<String> {
    None
}

/// From Settings or after a dictation that couldn't be pasted: where it's turned on. Where that takes more than a switch,
/// the setup window comes first, with the steps.
pub fn let_it_paste() {
    if is_added_to_a_list() {
        crate::SETUP_WANTED.store(true, Ordering::Relaxed);
    } else {
        deliver::ask_for_accessibility();
    }
}

/// What macOS calls this copy in its lists.
fn called() -> &'static str {
    if settings::is_test_copy() { "Loudpaper Test" } else { "Loudpaper" }
}

pub const KEYBOARD_SETTINGS: &str = "x-apple.systempreferences:com.apple.Keyboard-Settings.extension";

pub struct Onboarding {
    steps: Vec<Step>,
    at: usize,
    checks: Checks,
    /// A permission was just given: goes on to the next step then, once they've seen that it was.
    goes_on: Option<Instant>,
    opened_accessibility: Option<Instant>,
    /// It's been a while, and macOS still says no, or says yes only to a fresh copy.
    offers_restart: bool,
    /// Whether it's to open when the Mac starts, once they finish. None where it does already, or can't.
    at_login: Option<bool>,
    /// What the first dictations said, newest last.
    tried: Vec<String>,
    /// Which of the two ways to talk have been tried: held, and hands-free.
    ways: [bool; 2],
    /// The key held to talk, chosen here, and why Fn isn't the one suggested.
    talk: TalkKey,
    fn_taken: Option<String>,
    /// They're pressing one of their own.
    asking: Option<Asking>,
    /// The ones to choose from, and on Windows whether the right Ctrl is one: only once it was pressed.
    keys: Vec<TalkKey>,
    right_ctrl: bool,
    /// That key was pressed at its step, and heard; and since when it's waited for.
    key_works: bool,
    waits_since: Instant,
    /// It's been a while, and nothing was heard: there's a way to go on without.
    unheard: bool,
    /// AI apps connected here, and the one being connected.
    connected: Vec<AiApp>,
    connecting: Option<AiApp>,
    ai_problem: Option<String>,
    /// Giving their own Gemini key, for the summaries: in place of the choices while they do.
    by_key: bool,
    adding: Adding,
    /// Their own Claude or Codex being tried for the summaries, and which of the two are here.
    trying: Option<Trying>,
    there: [bool; 2],
    /// How far the models have got, as last shown.
    fetching: fetch::Status,
    /// The languages ticked. Kept, and their models fetched, only when they go on: a wrong click downloads nothing.
    speaks: Vec<Language>,
    /// They set Loudpaper up before, and this copy lacks something: it says why it asks again.
    again: bool,
    finished: bool,
    /// When the window opened: the first step's picture goes by it.
    opened: Instant,
    /// How much the face's mouth is a wave, at the last step: while they talk.
    hears: Glide,
    focus: FocusHandle,
}

/// Which line of the first step is being said, of so many, and how much the face hears it.
fn being_said(passed: Duration, lines: usize) -> Option<(usize, f32)> {
    let passed = passed.as_millis() as u64;
    let since = passed.checked_sub(FACE_MADE)?;
    if lines == 0 {
        return None;
    }
    let (n, at) = ((since / LINE_EVERY) as usize % lines, (since % LINE_EVERY) as f32 / LINE_SAID as f32);
    let edge = |part: f32| {
        let part = part.clamp(0., 1.);
        part * part * (3. - 2. * part)
    };
    let hears = edge(at / 0.18) * edge((1. - at) / 0.2);
    (hears > 0.).then_some((n, hears))
}

/// As a voice goes up and down in a line.
fn as_said(clock: f32) -> f32 {
    (0.6 + 0.3 * (clock * 7.3).sin() + 0.2 * (clock * 12.1).sin()).clamp(0.2, 1.)
}

/// How long a key that isn't heard is waited for before there's a way on without it.
const UNHEARD_AFTER: Duration = Duration::from_secs(6);

/// The keys to choose from, to hold to talk.
pub fn talk_keys() -> Vec<TalkKey> {
    TalkKey::suggested(crate::shortcut::right_ctrl_heard(), crate::shortcut::right_alt_types())
}

/// What the Mac allows right now.
pub fn checks() -> Checks {
    Checks {
        microphone: mic::permission(),
        pasting: deliver::may_press_keys(),
        // only Fn is also macOS's: another key held to talk needs nothing freed
        fn_key_free: settings::load().talk_key != TalkKey::Fn || fn_key::free(),
        key_chosen: settings::load().setup_done,
        audio_chosen: settings::load().meeting_audio_days.is_some(),
        ai_asked: settings::load().ai_asked,
        models: fetch::can_read(settings::load().languages()),
        summaries_asked: settings::load().summaries.is_some(),
    }
}

/// The window is open, so the app is in the Dock: it can be found again behind another.
static OPEN: AtomicBool = AtomicBool::new(false);
/// Quit was chosen in the Dock, or Cmd-Q pressed: the window closes, and setup is offered again another time.
static CLOSE: AtomicBool = AtomicBool::new(false);

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

pub fn close() {
    CLOSE.store(is_open(), Ordering::Relaxed);
}

pub fn asked_to_close() -> bool {
    CLOSE.swap(false, Ordering::Relaxed)
}

/// The window is gone. The app leaves the Dock, unless its main window is there.
pub fn closed(cx: &mut App) {
    OPEN.store(false, Ordering::Relaxed);
    if !crate::meetings_window::is_open(cx) {
        cx.set_activation_policy(ActivationPolicy::Accessory);
    }
}

/// Whether setup is to open by itself.
pub fn wanted() -> bool {
    let saved = settings::load();
    voice_core::onboarding::shows_at_launch(saved.setup_done, checks(), saved.without)
}

/// What they once went on without, and have allowed since, is asked for again if it's ever lost.
pub fn note_allowed() {
    let (mut saved, checks) = (settings::load(), checks());
    let before = saved.without;
    saved.without.microphone &= checks.microphone != Permission::Allowed;
    saved.without.pasting &= !checks.pasting;
    if saved.without != before
        && let Err(error) = settings::save(&saved)
    {
        eprintln!("settings: {error}");
    }
}

/// Opens the window, in front of every other app, and puts the app in the Dock while it's open.
pub fn open(onboarding: Entity<Onboarding>, cx: &mut App) -> Task<gpui::Result<WindowHandle<Onboarding>>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx))),
        titlebar: Some(TitlebarOptions {
            title: Some("Set up Loudpaper".into()),
            // Windows draws its own bar, with its own buttons
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(26.), px(26.))),
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    look::load_fonts(cx);
    OPEN.store(true, Ordering::Relaxed);
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
    cx.open_window(options, |window, cx| {
        window.focus(&onboarding.read(cx).focus.clone(), cx);
        onboarding
    })
}

impl Onboarding {
    /// `everything` when opened from the menu: steps already done are shown too.
    pub fn new(everything: bool, cx: &mut Context<Self>) -> Self {
        let checks = checks();
        let steps = steps(checks, everything);
        let (saved, fn_taken) = (settings::load(), fn_key::taken());
        // someone new starts with the one suggested
        let talk = match fn_taken {
            // setup left half way while the right Ctrl was suggested: this keyboard may have none
            _ if cfg!(windows) && !saved.setup_done && saved.talk_key == TalkKey::Fn => TalkKey::default(),
            Some(_) if !saved.setup_done && saved.talk_key == TalkKey::Fn => TalkKey::RightOption,
            _ => saved.talk_key,
        };
        let mut this = Self {
            steps,
            at: 0,
            checks,
            goes_on: None,
            opened_accessibility: None,
            offers_restart: false,
            // offered once, ticked: a menu bar app that isn't there after a restart looks broken
            at_login: (login_item::state() == Some(login_item::State::Off) && !settings::load().setup_done)
                .then_some(true),
            tried: Vec::new(),
            ways: [false; 2],
            talk,
            fn_taken,
            asking: None,
            keys: talk_keys(),
            right_ctrl: crate::shortcut::right_ctrl_heard(),
            key_works: false,
            waits_since: Instant::now(),
            unheard: false,
            connected: Vec::new(),
            connecting: None,
            ai_problem: None,
            by_key: false,
            adding: Adding::No,
            trying: None,
            there: OwnAi::ALL.map(|ai| own_ai::program(ai).is_some()),
            fetching: fetch::Status::default(),
            speaks: settings::load().languages().to_vec(),
            again: !everything && settings::load().setup_done,
            finished: false,
            opened: Instant::now(),
            hears: Glide::at(0.),
            focus: cx.focus_handle(),
        };
        // opened there, as after a restart for Accessibility: the one shown as chosen is the one that's heard
        if this.step() == Step::TalkKey {
            this.talk_with(talk, cx);
        }
        this
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Looks again at what the Mac allows, as the person changes it in System Settings.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let checks = checks();
        let given = matches!(self.step(), Step::Microphone | Step::Pasting)
            && !done(self.step(), self.checks)
            && done(self.step(), checks);
        if given {
            self.goes_on = Some(Instant::now() + SEEN);
            if self.step() == Step::Pasting {
                // System Settings is in front, where it was turned on
                cx.activate(true);
            }
        } else if self.goes_on.is_some_and(|at| Instant::now() >= at) && done(self.step(), checks) {
            self.checks = checks;
            return self.next(cx);
        }
        let offers_restart = !deliver::may_press_keys_here()
            && self.opened_accessibility.is_some_and(|at| at.elapsed() >= RESTART_AFTER);
        let fetching = fetch::fetcher().map(fetch::Fetcher::status).unwrap_or_default();
        let heard = (self.hears.to() > 0.) != reply::is_dictating();
        if self.step() == Step::Summaries {
            // one they got meanwhile
            let there = OwnAi::ALL.map(|ai| own_ai::program(ai).is_some());
            if std::mem::replace(&mut self.there, there) != there {
                cx.notify();
            }
        }
        if checks != self.checks || offers_restart != self.offers_restart || fetching != self.fetching || heard {
            self.checks = checks;
            self.offers_restart = offers_restart;
            self.fetching = fetching;
            cx.notify();
        }
    }

    /// At the try-it step, dictations are shown here instead of pasted: there's nowhere to type in this window.
    pub fn wants_text(&self) -> bool {
        self.step() == Step::TryIt
    }

    /// At the step for the key held to talk, it only shows that it's heard.
    pub fn tries_key(&self) -> bool {
        self.step() == Step::TalkKey
    }

    /// Called often: takes the key they pressed, to talk with from now on.
    pub fn look_at_keys(&mut self, in_front: bool, cx: &mut Context<Self>) {
        let shown = in_front && self.tries_key();
        // pressed for the first time: there is one
        if shown && crate::shortcut::right_ctrl_heard() != self.right_ctrl {
            self.right_ctrl = true;
            self.keys = talk_keys();
            cx.notify();
        }
        let unheard = shown && self.waits_for_key() && self.waits_since.elapsed() >= UNHEARD_AFTER;
        if unheard && !std::mem::replace(&mut self.unheard, true) {
            cx.notify();
        }
        match Asking::look(&mut self.asking, shown) {
            Look::Same => {}
            Look::Changed => cx.notify(),
            Look::Chosen(key) => self.talk_with(key, cx),
        }
    }

    /// From trying it to choosing another key, also when setup had no need to ask for one.
    fn change_key(&mut self, cx: &mut Context<Self>) {
        self.at = self.steps.iter().position(|step| *step == Step::TalkKey).unwrap_or_else(|| {
            self.steps.insert(self.at, Step::TalkKey);
            self.at
        });
        self.ways = [false; 2];
        self.talk_with(self.talk, cx);
    }

    /// On Windows nothing says which keys a keyboard has, so the step waits until the one chosen is heard.
    fn waits_for_key(&self) -> bool {
        cfg!(windows) && self.step() == Step::TalkKey && !self.key_works
    }

    pub fn key_heard(&mut self, cx: &mut Context<Self>) {
        self.key_works = true;
        cx.notify();
    }

    /// Holds this key to talk from now on.
    fn talk_with(&mut self, key: TalkKey, cx: &mut Context<Self>) {
        self.talk = key;
        self.key_works = false;
        (self.waits_since, self.unheard) = (Instant::now(), false);
        crate::shortcut::use_key(key);
        let mut saved = settings::load();
        saved.talk_key = key;
        if let Err(error) = settings::save(&saved) {
            eprintln!("settings: {error}");
        }
        self.checks = checks();
        cx.notify();
    }

    pub fn show_text(&mut self, text: String, hands_free: bool, cx: &mut Context<Self>) {
        self.tried.push(text);
        self.ways[usize::from(hands_free)] = true;
        cx.notify();
    }

    fn step(&self) -> Step {
        self.steps[self.at]
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.step() == Step::Languages {
            let mut saved = settings::load();
            saved.set_languages(&self.speaks);
            if !crate::MEETINGS {
                // nothing is summarized there: with this they've had their say on what's fetched
                saved.summaries = Some(false);
                saved.meeting_audio_days = saved.meeting_audio_days.or(Some(0));
                saved.ai_asked = true;
            }
            if let Err(error) = settings::save(&saved) {
                eprintln!("settings: {error}");
            }
            if let Some(fetcher) = fetch::fetcher() {
                fetch::wanted(&saved).into_iter().for_each(|pack| fetcher.want(pack));
            }
            self.checks = checks();
        }
        if self.step() == Step::AiApps {
            let mut saved = settings::load();
            saved.ai_asked = true;
            if let Err(error) = settings::save(&saved) {
                eprintln!("settings: {error}");
            }
        }
        self.goes_on = None;
        self.adding = Adding::No;
        (self.by_key, self.trying) = (false, None);
        Asking::stop(&mut self.asking);
        if self.at + 1 < self.steps.len() {
            self.at += 1;
            if self.step() == Step::TalkKey {
                // the one shown as chosen is the one that's heard
                self.talk_with(self.talk, cx);
            }
        } else {
            if self.at_login == Some(true)
                && let Err(error) = login_item::set(true)
            {
                eprintln!("login item: {error}");
            }
            self.finished = true;
        }
        cx.notify();
    }

    /// Return is the main button.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // on what Tab came to, Return presses that
        let here = self.focus.is_focused(window) || window.focused(cx).is_none();
        if here && event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() && !event.is_held {
            cx.stop_propagation();
            self.act(cx);
        }
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        Asking::stop(&mut self.asking);
        // from giving a key to the choices it's one of
        self.adding = Adding::No;
        self.trying = None;
        if !std::mem::take(&mut self.by_key) {
            self.at = self.at.saturating_sub(1);
            self.goes_on = None;
        }
        cx.notify();
    }

    /// What this step is about is as it should be.
    fn settled(&self) -> bool {
        match self.step() {
            Step::Languages => !self.speaks.is_empty(),
            Step::Summaries if self.by_key => self.adding == Adding::No && local_notes::writer() == Writer::Gemini,
            Step::Summaries if self.trying.as_ref().is_some_and(|trying| trying.failed.is_none()) => false,
            Step::TalkKey if self.waits_for_key() => false,
            step => done(step, self.checks),
        }
    }

    /// The main button: asks for what's missing, or moves on once it's there.
    fn act(&mut self, cx: &mut Context<Self>) {
        // what was allowed a moment ago counts at once
        self.checks = checks();
        let step = self.step();
        if self.settled() {
            return self.next(cx);
        }
        match step {
            Step::Microphone if self.checks.microphone == Permission::NotAsked => mic::ask(),
            Step::Microphone => open_settings(MICROPHONE_SETTINGS),
            Step::Pasting => {
                // allowed already, and only this running app wasn't told
                if deliver::may_press_keys_now() {
                    return self.refresh(cx);
                }
                deliver::ask_for_accessibility();
                self.opened_accessibility = Some(Instant::now());
            }
            Step::Summaries if !self.by_key || self.adding == Adding::Checking => {}
            // first where to get one, then putting it in
            Step::Summaries if self.adding == Adding::No => self.get_key(),
            Step::Summaries => self.paste_key(cx),
            // one of the choices is clicked first
            Step::Languages | Step::Models | Step::TalkKey | Step::MeetingAudio | Step::AiApps | Step::TryIt => {}
        }
        cx.notify();
    }

    fn speak(&mut self, language: Language, cx: &mut Context<Self>) {
        match self.speaks.iter().position(|l| *l == language) {
            Some(at) => drop(self.speaks.remove(at)),
            None => self.speaks.push(language),
        }
        cx.notify();
    }

    /// The languages, those they speak with a tick, and how much each is to download.
    fn language_choices(&self, cx: &mut Context<Self>) -> Div {
        let choices = Language::ALL.into_iter().enumerate().map(|(n, language)| {
            let on = self.speaks.contains(&language);
            let size = fetch::megabytes(Pack::adds(language, &self.speaks));
            let size = if fetch::can_read(&[language]) {
                if cfg!(windows) { "On this PC" } else { "On this Mac" }.to_string()
            } else if language == Language::English && !on {
                // the wake word and telling voices apart are in it
                format!("{size}, always included")
            } else {
                size
            };
            div()
                .id(("language", n))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(44.))
                .px(px(14.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgba(LINE))
                .when(on, |d| d.bg(rgba(YOURS)).border_color(rgb(CLAY)))
                .press()
                // a box to tick, as more than one can be
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgba(LINE_POINTED))
                        .when(on, |d| d.bg(rgb(CLAY)).border_color(rgb(CLAY)).child(icon(Icon::Check, 12., PAGE))),
                )
                .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(language_name(language)))
                .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(size))
                .on_click(cx.listener(move |this, _, _, cx| this.speak(language, cx)))
        });
        div().flex().flex_col().gap(px(8.)).children(choices)
    }

    /// Whether meetings get summaries by the model on this Mac: yes fetches it, after English.
    fn choose_summaries(&mut self, yes: bool, cx: &mut Context<Self>) {
        let mut saved = settings::load();
        saved.summaries = Some(yes);
        // a key that was given stays, for when they change their mind: Settings throws it away
        (saved.by_gemini, saved.summaries_by, saved.answers_by) = (false, None, None);
        self.trying = None;
        if let Err(error) = settings::save(&saved) {
            eprintln!("settings: {error}");
        }
        if let Some(fetcher) = fetch::fetcher() {
            fetcher.only(&fetch::wanted(&saved));
            if yes {
                fetcher.want(Pack::Summaries);
            }
        }
        self.checks = checks();
        cx.notify();
    }

    /// Has their own Claude or Codex write the summaries and answer questions, once it has shown that it can. One that
    /// isn't here: the page it's got from.
    fn choose_own(&mut self, ai: OwnAi, cx: &mut Context<Self>) {
        if own_ai::program(ai).is_none() {
            return open_settings(own_ai::get(ai));
        }
        if self.trying.as_ref().is_some_and(|trying| trying.failed.is_none()) {
            return;
        }
        self.trying = Some(Trying { ai, failed: None });
        let tried = cx.background_executor().spawn(async move { own_ai::write_with(ai, true) });
        cx.spawn(async move |this, cx| {
            let tried = tried.await;
            let _ = this.update(cx, |this, cx| {
                this.trying = tried.err().map(|why| Trying { ai, failed: Some(why) });
                this.checks = checks();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Who writes the summaries and answers questions: what each needs, and where what's said goes.
    fn writer_choices(&self, cx: &mut Context<Self>) -> Div {
        let checking = self.trying.as_ref().filter(|trying| trying.failed.is_none()).map(|trying| trying.ai);
        let chosen = match settings::load().summaries {
            Some(true) if self.trying.is_none() => Some(local_notes::writer()),
            _ => None,
        };
        let card = |writer: Writer, sign: AnyElement, name: &'static str, note: String| {
            let on = chosen == Some(writer);
            div()
                .id(name)
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h(px(70.))
                .px(px(12.))
                .py(px(9.))
                .gap(px(2.))
                .rounded(px(12.))
                .border_1()
                .border_color(if on { rgb(CLAY) } else { rgba(LINE) })
                .when(on, |d| d.bg(rgba(YOURS)))
                .press()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(sign)
                        .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(name))
                        .children(on.then(|| icon(Icon::Check, 14., CLAY))),
                )
                .child(div().text_size(px(12.)).line_height(px(16.)).text_color(rgb(INK_QUIET)).child(note))
                .on_click(cx.listener(move |this, _, _, cx| match writer {
                    Writer::Own(ai) => this.choose_own(ai, cx),
                    Writer::Gemini => {
                        this.trying = None;
                        this.by_key = true;
                        cx.notify();
                    }
                    Writer::Mac => this.choose_summaries(true, cx),
                }))
        };
        let own = OwnAi::ALL.into_iter().zip(self.there).map(|(ai, there)| {
            let note = match there {
                _ if checking == Some(ai) => format!("Asking {} whether it works…", own_ai::name(ai)),
                true => format!("On your plan. What’s said goes to {}", own_ai::company(ai)),
                false => format!("Needs {} on this Mac. Click to get it", own_ai::program_name(ai)),
            };
            let sign = crate::meetings_window::app_sign(own_ai::app(ai), 15.);
            card(Writer::Own(ai), sign, own_ai::name(ai), note)
        });
        let own: Vec<_> = own.collect();
        let size = match fetch::here(Pack::Summaries) {
            true => "Nothing leaves it",
            false => "Nothing leaves it. A 3.3 GB download",
        };
        let gemini = crate::meetings_window::app_sign(AiApp::Gemini, 15.);
        let others = [
            card(Writer::Gemini, gemini, "Gemini", "With a free key. What’s said goes to Google".into()),
            card(Writer::Mac, app_icon(15.).into_any_element(), "This Mac", size.into()),
        ];
        let failed = self.trying.as_ref().and_then(|trying| trying.failed.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().text_size(px(12.)).text_color(rgb(CLAY)).font_weight(FontWeight::MEDIUM).child("Recommended"))
            .child(div().flex().gap(px(8.)).children(own))
            .child(div().flex().gap(px(8.)).pt(px(2.)).children(others))
            .children(failed.map(|why| div().text_size(px(13.)).text_color(rgb(RED)).child(why)))
    }

    /// What Google gets, and how far adding a key has got.
    fn key_status(&self) -> Div {
        let saved = settings::load();
        let line = |words: String, colour| div().text_size(px(13.)).text_color(rgb(colour)).child(words);
        let said = match &self.adding {
            Adding::Checking => Some(line("Asking Google whether the key works…".into(), INK_QUIET)),
            Adding::Problem(why) => Some(line(why.clone(), RED)),
            Adding::Asked => Some(line("Copied it? Click Paste the key.".into(), INK_BODY)),
            Adding::No if saved.by_gemini => gemini::key().map(|key| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(CLAY))
                    .child(icon(Icon::Check, 16., CLAY))
                    .child(format!("Your key works. It ends in {}", key.tail()))
            }),
            Adding::No => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(line(gemini::WHAT_GOES.into(), INK_QUIET).line_height(px(18.)))
            .children(said)
    }

    /// Opens Google's page for keys. From here on the main button puts in what they copied there.
    fn get_key(&mut self) {
        self.adding = Adding::Asked;
        open_settings(gemini::GET_A_KEY);
    }

    /// The keys that can be held to talk, the suggested one marked, and what macOS does with Fn if that's the one.
    fn key_choices(&self, cx: &mut Context<Self>) -> Div {
        let suggested = if self.fn_taken.is_some() { TalkKey::RightOption } else { TalkKey::default() };
        let own = !self.keys.contains(&self.talk);
        let choice = |n: usize| {
            div()
                .id(("talk-key", n))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(44.))
                .px(px(14.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgba(LINE))
                .press()
        };
        let choices = self.keys.iter().copied().enumerate().map(|(n, talk)| {
            choice(n)
                .child(look::key(talk.name()))
                .when(talk == suggested, |d| {
                    d.child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child("Suggested"))
                })
                .child(div().flex_1())
                .when(talk == self.talk && self.asking.is_none(), picked)
                .on_click(cx.listener(move |this, _, _, cx| {
                    Asking::stop(&mut this.asking);
                    this.talk_with(talk, cx);
                }))
        });
        let small = |words: SharedString| div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(words);
        let hears = crate::shortcut::hears_all();
        let theirs = choice(self.keys.len())
            .map(|d| match &self.asking {
                Some(_) => d
                    .border_color(rgb(CLAY))
                    .child(div().font_weight(FontWeight::MEDIUM).child("Press the key you want"))
                    .child(div().flex_1())
                    .child(small("Esc to cancel".into())),
                None if own => d.child(look::key(self.talk.name())).child(small("Yours. Click to change".into())),
                None => d.child(div().font_weight(FontWeight::MEDIUM).child("Your own key or keys")),
            })
            .when(own && self.asking.is_none(), |d| picked(d.child(div().flex_1())))
            .when(!hears, |d| d.opacity(0.5).cursor_default())
            .when(hears, |d| {
                d.on_click(cx.listener(|this, _, _, cx| {
                    this.asking = Some(Asking::begin());
                    cx.notify();
                }))
            });
        let why = match &self.asking {
            Some(asking) => asking.why.clone(),
            None if !hears => Some("To use your own, let Loudpaper type for you first".into()),
            None => None,
        };
        let without = (self.unheard && self.waits_for_key() && self.asking.is_none()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().child(small("Nothing heard? Pick another key".into())))
                .child(
                    button("without-check", "Go on without checking", false)
                        .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                )
        });
        let why = why.map(|why| small(why.into()));
        let emoji = (!cfg!(windows) && self.talk == TalkKey::Fn && self.asking.is_none() && !self.checks.fn_key_free)
            .then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .text_color(rgb(INK_QUIET))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("If macOS also opens something, set “Press globe key to” to “Do Nothing”."),
                    )
                    .child(
                        button("keyboard", "Keyboard settings", false)
                            .on_click(|_, _, _| open_settings(KEYBOARD_SETTINGS)),
                    )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(choices)
            .child(theirs)
            .children(why)
            .children(without)
            .children(emoji)
    }

    /// Holding the key, and hands-free: each with a tick once it's been tried, the next one marked.
    fn ways_to_talk(&self) -> Div {
        let (key, free) = (crate::shortcut::name(), crate::shortcut::hands_free());
        let next = self.ways.iter().position(|tried| !tried);
        let ways = [
            (key, "Hold it, talk, let go".to_string()),
            (free, format!("Hands-free: press both, let go, talk. Press {key} to stop")),
        ];
        let rows = ways.into_iter().enumerate().map(|(n, (keys, how))| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(48.))
                .px(px(14.))
                .py(px(8.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgba(LINE))
                .when(next == Some(n) && self.checks.models, |d| d.border_color(rgb(CLAY)))
                .child(look::key(keys))
                .child(div().flex_1().min_w_0().text_size(px(13.)).child(how))
                .when(self.ways[n], |d| d.child(icon(Icon::Check, 16., CLAY)))
        });
        div().flex().flex_col().gap(px(8.)).children(rows)
    }

    fn another_key(&self, cx: &mut Context<Self>) -> Div {
        let change =
            button("another-key", "Use another key", false).on_click(cx.listener(|this, _, _, cx| this.change_key(cx)));
        div().flex().child(change)
    }

    /// Whether Loudpaper opens when the Mac starts: it's set once they finish.
    fn login_choice(&self, on: bool, cx: &mut Context<Self>) -> Div {
        let change = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.at_login = Some(!on);
            cx.notify();
        });
        div().flex().items_center().gap(px(10.)).pt(px(8.)).child(switch("at-login", on).on_click(change)).child(
            div().text_size(px(14.)).child(if cfg!(windows) {
                "Open Loudpaper when Windows starts"
            } else {
                "Open Loudpaper when the Mac starts"
            }),
        )
    }

    /// How the models are coming, at the foot of the picture: they download while the steps go on.
    fn coming(&self) -> Option<Div> {
        let words = match self.fetching.line() {
            _ if self.fetching.offline => "No internet. Your models go on downloading once it’s back".to_string(),
            Some(line) => format!("Downloading {line}"),
            None => return None,
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(rgb(INK_QUIET))
            .child(icon(Icon::Download, 14., CLAY))
            .child(words);
        Some(div().absolute().left_0().right_0().bottom(px(16.)).flex().justify_center().child(line))
    }

    /// Tries the key they copied, and keeps it if it works.
    fn paste_key(&mut self, cx: &mut Context<Self>) {
        let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        if self.adding == Adding::Checking {
            return;
        }
        self.adding = Adding::Checking;
        let tried = cx.background_executor().spawn(async move { gemini::add(&copied) });
        cx.spawn(async move |this, cx| {
            let tried = tried.await;
            let _ = this.update(cx, |this, cx| {
                this.adding = tried.err().map_or(Adding::No, Adding::Problem);
                if this.adding == Adding::No {
                    // it answers questions as well
                    let mut saved = settings::load();
                    saved.answers_by = None;
                    if let Err(error) = settings::save(&saved) {
                        eprintln!("settings: {error}");
                    }
                }
                this.checks = checks();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// What went wrong with a download, with a way to try again. How far they are is in the picture.
    fn models_status(&self, cx: &mut Context<Self>) -> Option<Div> {
        let line = |sign, words: String, colour| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(colour))
                .child(icon(sign, 16., colour))
                .child(div().flex_1().min_w_0().child(words))
        };
        if let Some((pack, why)) = self.fetching.failures.first().cloned() {
            let again = button("again", "Try again", false).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(fetcher) = fetch::fetcher() {
                    fetcher.again(pack);
                }
                this.refresh(cx);
            }));
            let said = format!("Couldn’t download {}: {why}", pack.name());
            return Some(
                div().flex().flex_col().gap(px(8.)).child(line(Icon::Warn, said, RED)).child(div().flex().child(again)),
            );
        }
        None
    }

    /// For how many days meetings' sound is kept, from now on.
    fn keep_audio(&mut self, days: u32, cx: &mut Context<Self>) {
        let mut saved = settings::load();
        saved.meeting_audio_days = Some(days);
        if let Err(error) = settings::save(&saved) {
            eprintln!("settings: {error}");
        }
        self.checks = checks();
        cx.notify();
    }

    /// Connects an AI app in one click, as on the AI apps page.
    fn connect(&mut self, app: AiApp, cx: &mut Context<Self>) {
        let (Some(home), Some(server)) = (ai_apps::Home::find(), ai_apps::server()) else { return };
        if self.connecting.is_some() || self.connected.contains(&app) {
            return;
        }
        self.connecting = Some(app);
        self.ai_problem = None;
        let connecting = cx.background_executor().spawn(async move { home.connect(app, &server) });
        cx.spawn(async move |this, cx| {
            let done = connecting.await;
            let _ = this.update(cx, |this, cx| {
                this.connecting = None;
                match done {
                    Ok(()) => {
                        this.connected.push(app);
                        let mut saved = settings::load();
                        (saved.ai_apps, saved.ai_asked) = (true, true);
                        if let Err(error) = settings::save(&saved) {
                            eprintln!("settings: {error}");
                        }
                        eprintln!("ai apps: connected {} in setup", app.name());
                    }
                    Err(error) => this.ai_problem = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The AI apps on this Mac, each connected in a click.
    fn ai_choices(&self, cx: &mut Context<Self>) -> Div {
        let Some(home) = ai_apps::Home::find() else { return div() };
        let server = ai_apps::server();
        let apps = APPS.into_iter().filter(|&app| home.has(app)).enumerate().map(|(n, app)| {
            let done =
                self.connected.contains(&app) || server.as_ref().is_some_and(|server| home.connected(app, server));
            let label = match (done, self.connecting == Some(app)) {
                (true, _) => format!("{} connected", app.name()),
                (_, true) => format!("Connecting {}…", app.name()),
                _ => format!("Connect {}", app.name()),
            };
            div()
                .id(("ai-app", n))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(38.))
                .px(px(16.))
                .rounded_full()
                .border_1()
                .border_color(rgba(LINE))
                .when(done, picked)
                .font_weight(FontWeight::MEDIUM)
                .press()
                .child(crate::meetings_window::app_sign(app, 16.))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.connect(app, cx)))
        });
        let problem = self.ai_problem.clone().map(|why| div().text_size(px(13.)).text_color(rgb(RED)).child(why));
        div().flex().flex_col().gap(px(8.)).child(div().flex().flex_wrap().gap(px(8.)).children(apps)).children(problem)
    }

    /// The choices of how long meetings' sound is kept, the one chosen with a tick.
    fn audio_choices(&self, cx: &mut Context<Self>) -> Div {
        let chosen = settings::load().meeting_audio_days;
        let choices = AUDIO_DAYS.into_iter().map(|days| {
            let on = chosen == Some(days);
            div()
                .id(("audio-days", days as usize))
                .flex()
                .items_center()
                .h(px(38.))
                .px(px(16.))
                .rounded_full()
                .gap(px(6.))
                .border_1()
                .border_color(rgba(LINE))
                .when(on, picked)
                .font_weight(FontWeight::MEDIUM)
                .press()
                .child(kept_audio::days_name(days))
                .on_click(cx.listener(move |this, _, _, cx| this.keep_audio(days, cx)))
        });
        div().flex().gap(px(8.)).children(choices)
    }

    /// The step's heading and what it says, with the key held to talk.
    fn words(&self) -> (&'static str, SharedString) {
        let said: String = match self.step() {
            Step::TryIt if !self.checks.models && !self.fetching.failures.is_empty() => {
                "A speech model is missing. Once it’s in, try both ways to talk here.".into()
            }
            Step::TryIt if !self.checks.models => {
                "Your speech models are still downloading. Once they’re in, try both ways to talk here.".into()
            }
            Step::TryIt if self.ways == [true; 2] => "Both work. Talk in any app, wherever the cursor is.".into(),
            Step::TryIt => "There are two ways to talk. Try each one here.".into(),
            Step::TalkKey => {
                let why = self.fn_taken.as_ref().map(|why| format!("{why}. ")).unwrap_or_default();
                return (
                    "Pick your talk key",
                    format!("Hold it, talk, let go, and it types. {why}").trim().to_string().into(),
                );
            }
            _ => return (self.fixed_words().0, self.fixed_words().1.into()),
        };
        ("Try it", said.into())
    }

    fn fixed_words(&self) -> (&'static str, &'static str) {
        match self.step() {
            Step::Languages => ("Which languages do you speak?", "Tick every one you use. You can change this later."),
            Step::Models => (
                "Getting your languages",
                "This copy of Loudpaper doesn’t have its speech models yet. They’re downloading now, and you can go on \
                 meanwhile. Your meetings and settings are all here.",
            ),
            Step::Summaries if !self.by_key => ("Get call summaries", "And answers about past calls. Who writes them?"),
            Step::Summaries => {
                ("Add your Gemini key", "It writes a summary when a call ends, and answers questions about past calls.")
            }
            Step::Microphone if self.checks.microphone == Permission::Blocked => (
                "Let it hear you",
                if cfg!(windows) {
                    "The microphone is turned off for Loudpaper. Turn it on in Windows Settings, then come back here."
                } else {
                    "The microphone is turned off for Loudpaper. Turn it on in System Settings, then come back here."
                },
            ),
            Step::Microphone => (
                "Let it hear you",
                "You talk, and it types. Your voice never leaves this Mac. At your first meeting, allow system audio too, \
                 so notes include the other side.",
            ),
            // one line, so the steps fit
            Step::Pasting if is_added_to_a_list() => (
                "Let it type for you",
                "So your words land where the cursor is. macOS calls this System & App Protection Override.",
            ),
            Step::Pasting if self.again && !self.settled() => (
                "Let it type for you again",
                "macOS asks once more for each new version. Turn on Loudpaper under Accessibility, and this goes on by \
                 itself.",
            ),
            Step::Pasting => (
                "Let it type for you",
                "Turn on Loudpaper under Accessibility, so your words land where the cursor is.",
            ),
            // in words()
            Step::TalkKey => ("Pick your talk key", ""),
            Step::MeetingAudio => (
                "Keep the sound of meetings?",
                "To listen again when a line reads wrong. It stays on this Mac, then it’s deleted. Let the others in \
                 the call know. You can change it in Settings.",
            ),
            Step::AiApps => (
                "Use your meetings in AI apps?",
                "Ask Claude, Codex or Cursor about any meeting. They read one only when you ask, and what they read \
                 goes to the company that runs them.",
            ),
            // in words()
            Step::TryIt => ("Try it", ""),
        }
    }

    fn button(&self) -> &'static str {
        match self.step() {
            _ if self.settled() && self.at + 1 == self.steps.len() => "Finish",
            _ if self.settled() => "Continue",
            Step::TalkKey if self.asking.is_none() => "Hold it to go on",
            Step::Summaries if !self.by_key => "Continue",
            Step::Summaries if self.adding == Adding::No => "Get a key",
            Step::Summaries if self.adding == Adding::Checking => "Checking…",
            Step::Summaries => "Paste the key",
            Step::Microphone if self.checks.microphone == Permission::NotAsked => "Allow the microphone",
            Step::Microphone | Step::Pasting if cfg!(windows) => "Open Settings",
            Step::Microphone | Step::Pasting => "Open System Settings",
            Step::Languages | Step::Models | Step::TalkKey | Step::TryIt | Step::MeetingAudio | Step::AiApps => {
                "Continue"
            }
        }
    }

    /// Whether the step's picture is the face, which moves.
    fn has_face(&self) -> bool {
        matches!(self.step(), Step::Languages | Step::Microphone | Step::TryIt)
    }

    /// The face, hearing what's being said: `hears` from 0 to 1, and how loud it is.
    fn face(&self, hears: f32, loud: f32, high: f32) -> impl IntoElement {
        let clock = motion::beat(self.opened);
        let blink = if motion::is_reduced() { 0. } else { face::blinks(clock) };
        face::listening_face(Alive { hears, loud, clock, blink }, high)
    }

    /// What the step is about, drawn.
    fn art(&self) -> Div {
        let pill = |height: f32| dark(height / 2.).h(px(height)).items_center();
        let voice = |scale: f32| {
            let heights = [5., 8., 11., 14., 10., 16., 12., 15., 9., 11., 6.];
            bars(heights.map(|height| (height * scale, rgb(VOICE)))).h(px(16. * scale))
        };
        let part = match self.step() {
            Step::Languages => {
                // "See you tomorrow", in each
                let said = [
                    (Language::English, "See you tomorrow"),
                    (Language::Bangla, "কাল দেখা হবে"),
                    (Language::Hindi, "कल मिलते हैं"),
                ];
                // the face hears those they ticked, one after another
                let ticked: Vec<_> = said.iter().map(|(language, _)| *language).collect();
                let ticked: Vec<_> = ticked.into_iter().filter(|language| self.speaks.contains(language)).collect();
                let now = if motion::is_reduced() { None } else { being_said(self.opened.elapsed(), ticked.len()) };
                let clock = motion::beat(self.opened);
                let lines = said.into_iter().map(|(language, words)| {
                    let on = self.speaks.contains(&language);
                    let hears = now.filter(|(n, _)| ticked[*n] == language).map_or(0., |(_, hears)| hears);
                    let voice = [6., 11., 14., 8.].into_iter().enumerate().map(|(n, height)| {
                        let sways = 9. + 6. * (clock * 11. + n as f32 * 1.9).sin();
                        (mix(height, sways, hears), rgb(CLAY))
                    });
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .h(px(48.))
                        .px(px(16.))
                        .when(!on, |d| d.opacity(0.35))
                        .child(bars(voice))
                        .child(div().text_size(px(15.)).child(words))
                });
                let sheet = self.sheet(290.).py(px(6.)).children(lines);
                let face = match face::moves(self.opened) {
                    true => face::voice_to_face(self.opened, FACE).into_any_element(),
                    false => self.face(now.map_or(0., |(_, hears)| hears), as_said(clock), FACE).into_any_element(),
                };
                div().flex().flex_col().items_center().gap(px(28.)).child(face).child(sheet)
            }
            Step::Summaries if !self.by_key => {
                // what they get, by whoever is chosen
                let writer = local_notes::writer();
                let sign = match (settings::load().summaries, &self.trying, writer) {
                    (_, Some(trying), _) => crate::meetings_window::app_sign(own_ai::app(trying.ai), 14.),
                    (Some(true), _, Writer::Own(ai)) => crate::meetings_window::app_sign(own_ai::app(ai), 14.),
                    (Some(true), _, Writer::Gemini) => crate::meetings_window::app_sign(AiApp::Gemini, 14.),
                    _ => app_icon(14.).into_any_element(),
                };
                let part = |heading: &'static str, lines: &[&'static str], ticks: bool| {
                    let lines = lines.iter().map(|line| {
                        let mark = match ticks {
                            true => div().size(px(13.)).rounded(px(4.)).border_1().border_color(rgba(LINE_POINTED)),
                            false => div().size(px(4.)).mx(px(4.5)).rounded_full().bg(rgb(CLAY)),
                        };
                        div().flex().items_center().gap(px(9.)).child(mark.flex_none()).child(*line)
                    });
                    let lines: Vec<_> = lines.collect();
                    let heading = div().font_weight(FontWeight::MEDIUM).child(heading);
                    div().flex().flex_col().gap(px(7.)).child(heading).children(lines)
                };
                let top = div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(title("Booking page review", 19.)))
                    .child(sign);
                self.sheet(300.)
                    .gap(px(18.))
                    .p(px(20.))
                    .child(top)
                    .child(part("Decided", &["It ships on Friday", "The budget stays at 12%"], false))
                    .child(part("For you", &["Send Riley the numbers", "Write the release note"], true))
            }
            Step::Summaries => {
                // what to do on Google's page, in order
                let steps = [
                    ("Get a key", "Opens Google AI Studio. Sign in"),
                    ("Create it", "Click Create API key, then copy it"),
                    ("Come back here", "Click Paste the key. That’s all"),
                ];
                let now = match self.adding {
                    _ if self.settled() => 3,
                    Adding::No => 0,
                    _ => 2,
                };
                let rows = steps.into_iter().enumerate().map(|(n, (what, how))| {
                    let number = div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .rounded_full()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM);
                    let number = match n.cmp(&now) {
                        std::cmp::Ordering::Less => number.bg(rgba(YOURS)).child(icon(Icon::Check, 13., CLAY)),
                        std::cmp::Ordering::Equal => {
                            number.bg(rgb(INK)).text_color(rgb(PAGE)).child((n + 1).to_string())
                        }
                        std::cmp::Ordering::Greater => number.bg(rgba(LINE)).child((n + 1).to_string()),
                    };
                    let words = div()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::MEDIUM).child(what))
                        .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(how));
                    div().flex().items_center().gap(px(12.)).child(number).child(words)
                });
                self.sheet(300.).gap(px(18.)).p(px(18.)).children(rows)
            }
            Step::Models => {
                let wanted = fetch::wanted(&settings::load());
                let all_here = wanted.iter().all(|pack| fetch::here(*pack));
                let rows = wanted.into_iter().map(|pack| {
                    let total = pack.size();
                    let here = fetch::here(pack);
                    let done = match self.fetching.fetching {
                        _ if here => total,
                        Some((now, done, _)) if now == pack => done.min(total),
                        _ => 0,
                    };
                    let share = done as f32 / total.max(1) as f32;
                    let size = match self.fetching.fetching {
                        Some((now, ..)) if !here && now == pack => {
                            format!("{}% of {}", (share * 100.) as u32, fetch::megabytes(total))
                        }
                        _ => fetch::megabytes(total),
                    };
                    let bar = div()
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgba(LINE))
                        .child(div().h_full().w(px(258. * share)).rounded_full().bg(rgb(CLAY)));
                    let name = div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(icon(if here { Icon::Check } else { Icon::Download }, 16., INK))
                        .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(pack.name()))
                        .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(size));
                    div().flex().flex_col().gap(px(10.)).child(name).child(bar)
                });
                let rows: Vec<_> = rows.collect();
                let how = if all_here { "Downloaded, and ready to use" } else { "Downloading while you go on" };
                self.sheet(290.)
                    .gap(px(16.))
                    .p(px(16.))
                    .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(how))
                    .children(rows)
            }
            Step::Microphone => {
                // before it may hear, it shows how it will
                let shows = !self.settled() && !motion::is_reduced();
                let hears = being_said(self.opened.elapsed() + Duration::from_millis(FACE_MADE), 1);
                let hears = hears.filter(|_| shows).map_or(0., |(_, hears)| hears);
                let using = pill(40.)
                    .gap(px(8.))
                    .px(px(15.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(icon(Icon::Mic, 18., LIGHT))
                    .child("Using Built-in microphone")
                    .child(icon(Icon::Down, 15., LIGHT_QUIET));
                let face = self.face(hears, as_said(motion::beat(self.opened)), FACE);
                div().flex().flex_col().items_center().gap(px(24.)).child(face).child(using)
            }
            Step::Pasting if is_added_to_a_list() => self.list_to_add_to(),
            Step::Pasting => {
                let row = |ours: bool| {
                    let square = div().flex_none().size(px(30.)).rounded(px(8.));
                    let line = div().flex().items_center().gap(px(12.)).px(px(14.)).py(px(12.));
                    if ours {
                        let on = self.checks.pasting || self.opened_accessibility.is_none();
                        let name = div().flex_1().font_weight(FontWeight::MEDIUM).child("Loudpaper");
                        return line.child(app_icon(30.)).child(name).child(switch("drawn", on).cursor_default());
                    }
                    line.child(square.bg(rgb(SIDE)).border_1().border_color(rgba(HAIRLINE)))
                        .child(div().flex_1().child(div().w(px(80.)).h(px(7.)).rounded_full().bg(rgba(LINE))))
                        .child(div().w(px(34.)).h(px(20.)).rounded_full().bg(rgb(SWITCH_OFF)).opacity(0.35))
                };
                let line = || div().h(px(1.)).bg(rgba(HAIRLINE));
                self.sheet(290.).child(row(false)).child(line()).child(row(true)).child(line()).child(row(false))
            }
            Step::TalkKey => {
                let cap = self
                    .sheet(104.)
                    .h(px(104.))
                    .rounded(px(20.))
                    .border_b(px(5.))
                    .when(self.key_works, |d| d.border_color(rgb(CLAY)).bg(rgba(YOURS)))
                    .p(px(14.))
                    .justify_between()
                    .text_size(px(20.))
                    .line_height(px(24.));
                let cap = match self.talk {
                    TalkKey::Own(_) => {
                        cap.w_auto().min_w(px(104.)).px(px(22.)).items_center().justify_center().child(self.talk.name())
                    }
                    talk if cfg!(windows) => {
                        let (sign, word) = match talk {
                            TalkKey::RightOption => ("Alt", "right"),
                            TalkKey::RightCommand => ("F9", ""),
                            _ => ("Ctrl", "right"),
                        };
                        cap.child(div().flex().justify_end().child(sign)).child(div().text_size(px(15.)).child(word))
                    }
                    TalkKey::Fn => cap.child(div().flex().justify_end().child("fn")).child(icon(Icon::Globe, 24., INK)),
                    TalkKey::RightOption => {
                        cap.child(div().flex().justify_end().child("⌥")).child(div().text_size(px(15.)).child("option"))
                    }
                    TalkKey::RightCommand => cap
                        .child(div().flex().justify_end().child("⌘"))
                        .child(div().text_size(px(15.)).child("command")),
                    TalkKey::RightControl => cap
                        .child(div().flex().justify_end().child("⌃"))
                        .child(div().text_size(px(15.)).child("control")),
                };
                let where_it_is = match self.talk {
                    _ if self.asking.is_some() => "One key, or a few together",
                    talk if cfg!(windows) && talk == TalkKey::default() => "At the bottom left of the keyboard",
                    TalkKey::Own(_) => "The key you chose",
                    TalkKey::RightCommand if cfg!(windows) => "In the top row of the keyboard",
                    TalkKey::Fn if !cfg!(windows) => "Bottom left of the keyboard",
                    _ => "On the right of the space bar",
                };
                let said = if self.asking.is_some() {
                    "Listening for your key"
                } else if self.key_works {
                    "Heard it. This key works"
                } else {
                    if cfg!(windows) { "Hold it now to check" } else { "Press it now to check" }
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.))
                    .child(cap)
                    .child(div().font_weight(FontWeight::MEDIUM).child(said))
                    .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(where_it_is))
            }
            Step::MeetingAudio => {
                let chosen = settings::load().meeting_audio_days;
                let when = match chosen {
                    None => "Kept for as long as you choose".to_string(),
                    Some(0) => "Not kept".to_string(),
                    Some(days) => format!("Deleted after {days} days"),
                };
                let line = |words: &'static str, ink| div().text_size(px(13.)).text_color(rgb(ink)).child(words);
                self.sheet(290.)
                    .gap(px(10.))
                    .p(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(icon(Icon::Speaker, 16., INK))
                            .child(pill(30.).px(px(12.)).child(voice(0.9))),
                    )
                    .child(line("Meeting, today", INK))
                    .child(div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(when))
            }
            Step::AiApps => {
                let asked = div()
                    .self_end()
                    .max_w(px(220.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .bg(rgba(LINE))
                    .text_size(px(13.))
                    .child("What did I agree to do this week?");
                let reading = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(INK_QUIET))
                    .child(icon(Icon::Sparkles, 13., CLAY))
                    .child("Read 3 meetings in Loudpaper");
                let answer = |width: f32| div().w(px(width)).h(px(7.)).rounded_full().bg(rgba(LINE));
                self.sheet(290.).gap(px(12.)).p(px(16.)).child(asked).child(reading).child(
                    div().flex().flex_col().gap(px(7.)).child(answer(230.)).child(answer(200.)).child(answer(140.)),
                )
            }
            Step::TryIt => {
                let (text, colour): (SharedString, _) = match self.tried.last() {
                    Some(text) => (text.clone().into(), INK),
                    None => ("Your words will appear here".into(), INK_QUIET),
                };
                let words = div()
                    .id("tried")
                    .min_h(px(96.))
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .px(px(16.))
                    .py(px(14.))
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .text_color(rgb(colour))
                    .child(text);
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(20.))
                    .child(self.face(self.hears.now(), reply::level(), 120.))
                    .child(self.sheet(300.).child(words))
            }
        };
        div()
            .w(px(ART))
            .h_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(14.))
            .bg(rgb(SIDE))
            .border_1()
            .border_color(rgba(HAIRLINE))
            .relative()
            .child(part)
            // that step's picture says it itself
            .children(self.coming().filter(|_| self.step() != Step::Models))
    }

    /// macOS 27.3's list, with the + that adds to it and what that opens. Once it's allowed, with Loudpaper in it.
    fn list_to_add_to(&self) -> Div {
        let ours = |size: f32| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .child(app_icon(size))
                .child(called())
        };
        let line = || div().h(px(1.)).bg(rgba(HAIRLINE));
        let other = |width: f32| {
            let square = div().flex_none().size(px(26.)).rounded(px(7.)).bg(rgb(SIDE));
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(14.))
                .h(px(48.))
                .child(square.border_1().border_color(rgba(HAIRLINE)))
                .child(div().w(px(width)).h(px(7.)).rounded_full().bg(rgba(LINE)))
        };
        let there = self.settled();
        let added = there.then(|| {
            let row = div().flex().items_center().justify_between().px(px(14.)).h(px(48.));
            div().child(row.child(ours(26.)).child(icon(Icon::Check, 16., CLAY))).child(line())
        });
        let plus = div().flex().items_center().justify_center().size(px(26.)).rounded(px(7.));
        let plus = plus.when(!there, |d| d.bg(rgba(YOURS)).border_1().border_color(rgb(CLAY))).child(icon(
            Icon::Plus,
            15.,
            if there { INK_QUIET } else { INK },
        ));
        let minus = div().w(px(10.)).h(px(1.5)).rounded_full().bg(rgb(INK_QUIET));
        let foot = div().flex().items_center().gap(px(12.)).px(px(10.)).h(px(40.)).child(plus).child(minus);
        let list = self.sheet(290.).child(other(96.)).child(line()).children(added).child(other(70.)).child(line());
        let menu = (!there).then(|| {
            let quiet =
                |words: &'static str| div().px(px(10.)).text_size(px(12.)).text_color(rgb(INK_QUIET)).child(words);
            self.sheet(214.)
                .ml(px(10.))
                .p(px(6.))
                .gap(px(5.))
                .child(quiet("Recently Requested"))
                .child(div().px(px(10.)).py(px(7.)).rounded(px(8.)).bg(rgba(YOURS)).child(ours(20.)))
                .child(line())
                .child(div().px(px(10.)).pb(px(3.)).text_size(px(13.)).child("Choose App…"))
        });
        div().flex().flex_col().gap(px(8.)).child(list.child(foot)).children(menu)
    }

    /// What to click on macOS 27.3's page, in its own words.
    fn how_to_add(&self) -> Option<Div> {
        let wanted = self.step() == Step::Pasting && is_added_to_a_list() && !self.settled();
        let steps = [
            (format!("Click +, then {}", called()), "Not there? Click Choose App… and find it."),
            ("Click Override System Protections".into(), "Choose Apps lets it type only in the ones you pick."),
            ("Click OK on each warning, then Allow".into(), "macOS warns like this about every app that types."),
        ];
        wanted.then(|| {
            div().flex().flex_col().gap(px(10.)).children(steps.into_iter().enumerate().map(|(n, (what, more))| {
                let number = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(22.))
                    .rounded_full()
                    .bg(rgba(YOURS))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child((n + 1).to_string());
                let more = div().text_size(px(13.)).text_color(rgb(INK_QUIET)).child(more);
                let words = div().flex_1().min_w_0().pt(px(2.)).flex().flex_col().gap(px(1.));
                div()
                    .flex()
                    .gap(px(10.))
                    .child(number)
                    .child(words.child(div().font_weight(FontWeight::MEDIUM).child(what)).child(more))
            }))
        })
    }

    fn sheet(&self, width: f32) -> Div {
        div()
            .flex()
            .flex_col()
            .w(px(width))
            .rounded(px(14.))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgba(LINE))
            .overflow_hidden()
    }
}

/// Opens a file, a folder or an address with whatever it's for.
pub const OPENER: &str = if cfg!(windows) { "explorer.exe" } else { "open" };

pub fn open_settings(pane: &str) {
    if let Err(error) = std::process::Command::new(crate::onboarding::OPENER).arg(pane).status() {
        eprintln!("settings: {error}");
    }
}

/// A button of the setup window: filled in, or only words.
fn big(id: &'static str, label: &'static str, main: bool) -> Stateful<Div> {
    let button = button(id, label, main).h(px(38.)).px(px(16.)).text_size(px(14.));
    if main { button } else { button.bg(gpui::transparent_black()) }
}

/// A language as it's shown.
pub fn language_name(language: Language) -> &'static str {
    match language {
        Language::English => "English",
        Language::Bangla => "Bangla",
        Language::Hindi => "Hindi",
    }
}

/// A choice that's made: not filled in, as the button that goes on is.
fn picked(choice: Stateful<Div>) -> Stateful<Div> {
    choice.bg(rgba(YOURS)).border_color(rgb(CLAY)).child(icon(Icon::Check, 14., CLAY))
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let listens = if reply::is_dictating() { 1. } else { 0. };
        if self.hears.to() != listens {
            self.hears.go(listens, 260, Ease::InOut);
        }
        // not while another window is in front
        if self.has_face() && !motion::is_reduced() && window.is_window_active() {
            window.request_animation_frame();
        }
        let step = self.step();
        let (heading, body) = self.words();
        let dots = (0..self.steps.len()).map(|n| {
            let here = n == self.at;
            let dot = div().w(px(if here { 16. } else { 6. })).h(px(6.)).rounded_full();
            if here { dot.bg(rgb(CLAY)) } else { dot.bg(rgba(LINE)) }
        });
        let fetching = matches!(step, Step::Models | Step::TryIt).then(|| self.models_status(cx)).flatten();
        let status = match step {
            Step::Microphone | Step::Pasting if self.settled() => Some(("Allowed", CLAY)),
            Step::Microphone if self.checks.microphone == Permission::Blocked => Some(("Turned off", RED)),
            _ => None,
        };
        let status = status.map(|(words, colour)| {
            let sign = if colour == RED { Icon::Warn } else { Icon::Check };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(colour))
                .child(icon(sign, 16., colour))
                .child(words)
        });
        // why the button doesn't work yet
        let hint = match step {
            _ if self.settled() => None,
            Step::Languages => Some("Pick at least one"),
            Step::MeetingAudio => Some("Pick one to go on"),
            _ => None,
        };
        let hint = hint.map(|hint| div().ml(px(4.)).text_size(px(13.)).text_color(rgb(INK_QUIET)).child(hint));
        let restart = (step == Step::Pasting && self.offers_restart).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(rgb(INK_QUIET))
                .child(match is_added_to_a_list() {
                    true => "Added it and nothing changed?",
                    false => "Turned it on and nothing changed?",
                })
                .child(button("restart", "Restart Loudpaper", false).on_click(|_, _, _| crate::quitting::restart()))
        });
        // how long meetings' sound is kept, and whether there are summaries, are theirs to choose: not put off
        let chosen_here = matches!(step, Step::Languages | Step::MeetingAudio | Step::TalkKey)
            || step == Step::Summaries && !self.by_key;
        // the other half of adding a key, whichever the main button isn't
        let other = (step == Step::Summaries && (!self.by_key || !self.settled())).then(|| match self.adding {
            _ if !self.by_key => big("no-summaries", "No summaries", false).on_click(cx.listener(|this, _, _, cx| {
                this.choose_summaries(false, cx);
                this.next(cx);
            })),
            Adding::No => big("paste-key", "I have one: paste it", false)
                .on_click(cx.listener(|this, _, _, cx| this.paste_key(cx))),
            _ => big("get-key", "Get a key", false).on_click(cx.listener(|this, _, _, _| this.get_key())),
        });
        let skip = (!self.settled() && !chosen_here && step != Step::Summaries)
            .then(|| big("skip", "Not now", false).on_click(cx.listener(|this, _, _, cx| this.next(cx))));
        let back = (self.at > 0 || self.by_key)
            .then(|| big("back", "Back", false).on_click(cx.listener(|this, _, _, cx| this.back(cx))));
        let act = big("act", self.button(), true)
            .when(self.adding == Adding::Checking, |d| d.opacity(0.4).cursor_default())
            .when(!self.settled(), |d| d.when(chosen_here, |d| d.opacity(0.4).cursor_default()))
            .on_click(cx.listener(|this, _, _, cx| this.act(cx)));
        let choices = match step {
            Step::Languages => Some(self.language_choices(cx)),
            Step::Summaries => Some(if self.by_key { self.key_status() } else { self.writer_choices(cx) }),
            Step::TalkKey => Some(self.key_choices(cx)),
            Step::TryIt => Some(
                self.ways_to_talk()
                    .child(self.another_key(cx))
                    .children(self.at_login.map(|on| self.login_choice(on, cx))),
            ),
            Step::MeetingAudio => Some(self.audio_choices(cx)),
            Step::AiApps => Some(self.ai_choices(cx)),
            Step::Pasting => self.how_to_add(),
            _ => None,
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(|_: &crate::menus::NextField, window, cx| window.focus_next(cx))
            .on_action(|_: &crate::menus::PreviousField, window, cx| window.focus_prev(cx))
            .size_full()
            .relative()
            .flex()
            .p(px(12.))
            .bg(rgb(PAGE))
            .font_family(FONT)
            .text_color(rgb(INK))
            .text_size(px(14.))
            .line_height(px(18.))
            .child(self.art())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .pt(px(44.))
                    .px(px(44.))
                    .pb(px(32.))
                    .child(div().flex().gap(px(5.)).children(dots))
                    .child(div().flex_1())
                    .child(title(heading, 32.))
                    .child(div().text_size(px(16.)).line_height(px(24.)).text_color(rgb(INK_BODY)).child(body))
                    .children(fetching)
                    .children(status)
                    .children(choices)
                    .children(restart)
                    .child(div().flex_1())
                    // at the bottom, in the same place at every step
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .pt(px(6.))
                            .gap(px(8.))
                            .child(act)
                            .children(other)
                            .children(skip)
                            .children(back)
                            .children(hint),
                    ),
            )
            .child(handle(div()).absolute().top_0().left_0().right_0().h(px(40.)))
    }
}

/// The app this runs from. A bare binary has none.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // there an app is a folder with its program in it
    if cfg!(windows) {
        return exe.parent().filter(|_| !cfg!(debug_assertions)).map(PathBuf::from);
    }
    exe.ancestors().nth(3).filter(|path| path.extension().is_some_and(|e| e == "app")).map(PathBuf::from)
}

/// What macOS does with the 🌐 key by itself.
#[cfg(target_os = "macos")]
pub mod fn_key {
    use core_foundation::{
        base::{CFType, TCFType},
        number::CFNumber,
        string::{CFString, CFStringRef},
    };
    use std::ffi::c_void;

    unsafe extern "C" {
        fn CFPreferencesCopyAppValue(key: CFStringRef, app: CFStringRef) -> *const c_void;
        fn CFPreferencesAppSynchronize(app: CFStringRef) -> bool;
    }

    /// "Press 🌐 key to" in Keyboard settings is "Do Nothing". It's unset on a new Mac, where it isn't.
    pub fn free() -> bool {
        used_for() == Some(0)
    }

    fn used_for() -> Option<i64> {
        let (app, key) = (CFString::new("com.apple.HIToolbox"), CFString::new("AppleFnUsageType"));
        // SAFETY: CFString arguments; the value comes back owned, or null when unset
        let value = unsafe {
            CFPreferencesAppSynchronize(app.as_concrete_TypeRef());
            CFPreferencesCopyAppValue(key.as_concrete_TypeRef(), app.as_concrete_TypeRef())
        };
        if value.is_null() {
            return None;
        }
        // SAFETY: a Copy function's result, so ours to release
        let value = unsafe { CFType::wrap_under_create_rule(value) };
        value.downcast::<CFNumber>().and_then(|n| n.to_i64())
    }

    /// Dictation apps that are held to talk with Fn too, unless changed. macOS doesn't say which keys an app uses.
    const USE_FN: [&str; 2] = ["Wispr Flow", "Willow Voice"];

    /// What else uses Fn on this Mac, as far as can be told: another key is suggested, then.
    pub fn taken() -> Option<String> {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let folders = [Some("/Applications".into()), home.map(|home| home.join("Applications"))];
        let here = |app: &&&str| folders.iter().flatten().any(|folder| folder.join(format!("{app}.app")).exists());
        if let Some(app) = USE_FN.iter().find(here) {
            return Some(format!("{app} is on this Mac, and uses Fn too unless you changed it"));
        }
        // chosen in Keyboard settings: on a new Mac it's unset
        (used_for()? != 0).then(|| "Your Mac already uses Fn for something else".into())
    }
}

#[cfg(not(target_os = "macos"))]
pub mod fn_key {
    pub fn free() -> bool {
        true
    }

    pub fn taken() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_from_macos_27_3_is_the_app_added_to_a_list() {
        for before in ["14.7", "15.6.1", "26.0", "26.4.1", "27", "27.0", "27.2.1", "", "?", "27.x"] {
            assert!(!adds_to_a_list(before), "{before}");
        }
        for since in ["27.3", "27.3.1\n", "27.10", "28", "28.0"] {
            assert!(adds_to_a_list(since), "{since}");
        }
        assert!(!cfg!(target_os = "macos") || macos_version().is_some_and(|version| version.contains('.')));
    }

    #[test]
    fn the_face_hears_each_language_they_ticked_in_turn() {
        let at = |ms: u64, lines| being_said(Duration::from_millis(ms), lines);
        assert_eq!(at(2_000, 3), None, "it isn't a face yet");
        for (n, line) in [0, 1, 2, 0].into_iter().enumerate() {
            let begun = FACE_MADE + LINE_EVERY * n as u64;
            assert_eq!(at(begun + LINE_SAID / 2, 3), Some((line, 1.)));
            assert_eq!(at(begun + LINE_SAID + 100, 3), None, "it smiles in between");
        }
        assert_eq!(at(FACE_MADE + 500, 0), None, "none is ticked");
    }
}
