// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The main window: every meeting by day and by folder, one meeting with its summary and what was said, the one going
//! on now, questions about them, and what was dictated. Here is what it holds and does; `pages` draws it.

mod action_items;
mod ai;
mod ask;
mod coming_up;
mod days;
mod fetch_card;
pub(crate) mod field;
pub mod folders;
mod gemini_card;
mod how_was_it;
pub(crate) mod notes;
mod own_ai;
mod pages;
pub(crate) mod parts;
mod say;
mod series;
mod suggested;
mod tick;
mod to_do;
mod trash;
mod update_card;
mod weave;
mod who_answers;

use crate::calendar::Event;
use crate::{
    dictations::{self, Dictation},
    look, meeting, meeting_bar, menus,
    mic::Microphone,
    motion::{self, Ease, Glide},
    overlay,
    preferences::{self, Preferences},
    settings,
};
pub use ai::app_sign;
use coming_up::ComingUp;
use field::TextField;
use folders::Folder;
use gpui::{
    ActivationPolicy, App, Bounds, ClipboardItem, Context, Entity, FocusHandle, Focusable, Global, KeyDownEvent,
    Pixels, Point, ScrollHandle, Subscription, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, point, prelude::*, px, size,
};
use notes::{Meeting, When};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
pub use to_do::{ask_about_to_dos, listen_for_done, to_dos_in};
use trash::Gone;

/// How often the meeting being recorded is looked at for new lines, and how often while it's the page shown: the sound
/// meter moves then.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);
const METER_EVERY: Duration = Duration::from_millis(100);
/// A summary is begun this long after the last words at most.
const BEGUN_WITHIN: Duration = Duration::from_millis(1_500);
/// How often it's drawn while a light runs over the page, as when a summary is being written.
const LIGHT_EVERY: Duration = Duration::from_millis(33);
/// How long a page takes to come, and the notes when a meeting ends; and the box to search in, to open and to close.
const PAGE_COMES: u64 = 160;
const NOTES_COME: u64 = 200;
const SEARCH_OPENS: u64 = 140;
const SEARCH_CLOSES: u64 = 120;
/// How often a summary is looked for.
const SUMMARY_EVERY: Duration = Duration::from_secs(1);
/// How long after the last change what the person writes is saved.
const SAVE_AFTER: Duration = Duration::from_millis(800);
/// How near its end, in points, a list scrolled down counts as following the new lines.
const AT_END: f32 = 48.;
/// How long "Copied" stays.
const COPIED_FOR: Duration = Duration::from_millis(1_500);
const WIDTH: f32 = 1200.;
const HEIGHT: f32 = 800.;
/// Said out loud, one can be long.
const LONGEST_QUESTION: usize = 2_000;
const LONGEST_SEARCH: usize = 200;
const LONGEST_TITLE: usize = 200;
const LONGEST_NAME: usize = 60;
const LONGEST_NOTES: usize = 20_000;
/// How many meetings a search shows.
const FOUND: usize = 7;
/// And how many dictations, under them.
const FOUND_SAID: usize = 3;
/// And the most settings.
const FOUND_SET: usize = 6;

/// What a question is asked about. Each carries where to look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// One meeting's notes file.
    Meeting(PathBuf),
    /// Every meeting in this folder and the folders inside it.
    Folder(PathBuf),
    /// Every meeting, under the meetings folder.
    All(PathBuf),
}

/// Answers questions about meetings: the answer, and the notes files it came from.
pub trait AskBackend: Send + Sync {
    /// Takes as long as it needs: it runs off the app's own thread. An error is shown to the person as it is.
    /// `before`: the questions this one goes on from, with their answers.
    /// `so_far` is told what's written so far, each time there's more, by those that say.
    fn ask(
        &self,
        question: &str,
        before: &[(String, String)],
        scope: Scope,
        so_far: &dyn Fn(&str),
    ) -> Result<(String, Vec<PathBuf>), String>;
}

/// What was clicked here for the app itself to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Take meeting notes.
    Start,
    Stop,
    /// Go on taking notes in this file.
    GoOn(PathBuf),
    /// Take notes of this one in the calendar, whose call was just joined.
    Take(Event),
    /// Listen for words to put in a text box of this window, not to type.
    Say,
    /// What's said for this window has been said, or it's thrown away.
    EndReply {
        keep: bool,
    },
    /// Use this microphone from now on, by name, or the Mac's own choice.
    Use(Option<String>),
}

/// Notes changed no longer ago than this can be gone on with from their page: the same meeting, after a break.
const GO_ON_WITHIN: Duration = Duration::from_secs(12 * 60 * 60);

static WISHES: Mutex<Vec<Wish>> = Mutex::new(Vec::new());

/// What was clicked since the last look.
pub fn wishes() -> Vec<Wish> {
    WISHES.lock().map(|mut wishes| std::mem::take(&mut *wishes)).unwrap_or_default()
}

pub(crate) fn wish(wish: Wish) {
    if let Ok(mut wishes) = WISHES.lock() {
        wishes.push(wish);
    }
}

/// How the meeting going on is getting on, with its notes' file and the loudest it was since this was last taken.
static GOING: Mutex<Option<(PathBuf, meeting_bar::Now, f32)>> = Mutex::new(None);

/// Tells the window how the meeting going on is getting on, at every look; None when there's none.
pub fn tell(now: Option<(&Path, &meeting_bar::Now)>, level: f32) {
    let Ok(mut going) = GOING.lock() else { return };
    let loudest = going.as_ref().map_or(0., |(.., before)| before.max(level));
    *going = now.map(|(file, now)| (file.to_path_buf(), now.clone(), loudest));
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Ask,
    ActionItems,
    /// By its path from the meetings folder.
    Folder(String),
    /// By its notes' file: the list may be read again meanwhile.
    Meeting(PathBuf),
    Dictation,
    Trash,
    /// Connecting AI apps to read the meetings: one of the pages of Settings.
    AiApps,
    /// All of the window, with a side of its own.
    Settings,
}

/// What the window opens at.
const FIRST: Page = if crate::MEETINGS { Page::Home } else { Page::Dictation };

/// A small list of things to do, open over the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    /// The three dots, of a meeting or a folder.
    More,
    /// Which folder the meeting goes in.
    Folder,
    Microphone,
    /// Asking about the meeting in an AI app.
    AskIn,
    /// Who answers what's asked.
    Who,
}

/// A box in the middle, with everything else waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Dialog {
    Delete(PathBuf),
    /// With the meeting to put in it, if it's made for one.
    NewFolder(Option<PathBuf>),
    RenameFolder(String),
    ClearDictations,
    /// Everything one speaker said goes under a name that's in the meeting already.
    Join {
        meeting: PathBuf,
        from: String,
        to: String,
    },
}

/// What a meeting's page shows of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Summary,
    Said,
    Mine,
}

/// Where a search looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LookIn {
    Everywhere,
    Titles,
    Said,
}

/// Something a search found, as its place in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Meeting(usize),
    Dictation(usize),
    /// One of [`preferences::SETTINGS`].
    Setting(usize),
}

/// What's still to come of the shown meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Awaiting {
    /// Its last sentences are being read.
    Words,
    Summary,
}

/// Where a page comes from as it's shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    Nowhere,
    Below,
}

pub struct MeetingsWindow {
    root: PathBuf,
    /// Newest first.
    meetings: Vec<Meeting>,
    folders: Vec<Folder>,
    trashed: Vec<Gone>,
    dictations: Vec<Dictation>,
    coming_up: ComingUp,
    to_do: to_do::ToDo,
    /// Only the calls in this app are shown on Home.
    only: Option<voice_core::calls::CallPlace>,
    filing: series::Filing,
    /// The last line of the to dos, to type another.
    new_to_do: Entity<TextField>,
    /// The reply being said to somebody they owe something, and its message.
    reply: Option<action_items::Reply>,
    /// The box being spoken into.
    mic: Option<say::Say>,
    /// When that last ended.
    mic_ended: Option<Instant>,
    message: Entity<TextField>,
    ai: ai::Ai,
    slack: own_ai::Slack,
    /// A new version to say on Home is out.
    new_version: Option<voice_core::versions::Version>,
    /// They went to get it: Home says how to put it in place.
    getting_update: bool,
    /// They closed the offer on Home to use their Gemini key.
    gemini_card_closed: bool,
    news: crate::updates::News,
    /// How the models are coming, as last shown.
    fetching: crate::fetch::Status,
    /// Now, as of when the folder was last read.
    today: Option<When>,
    page: Page,
    /// Where the arrow on a meeting's page goes back to.
    back: Page,
    /// How far down that page was.
    back_at: Point<Pixels>,
    /// Where Settings goes back to.
    before_settings: Page,
    settings: Entity<Preferences>,
    /// The side is folded away.
    folded: bool,
    /// How high the window was when last drawn: what floats over a page has to fit in it.
    height: f32,
    menu: Option<Menu>,
    dialog: Option<Dialog>,
    /// The part of a meeting they chose to see; None for what there is.
    tab: Option<Tab>,
    /// The lines heard twice are shown, in place of what was said.
    twice: bool,
    /// Asking about the meeting or the folder, beside its page.
    asking: bool,
    asking_shown: Glide,
    /// The Ask field has the cursor.
    about_to_ask: bool,
    /// What's being said is put away, during a call.
    live_hidden: bool,
    /// How much of the page is there, and where it comes from.
    page_shown: Glide,
    page_from: From,
    /// Looking for a meeting: which of those found is chosen.
    searching: Option<usize>,
    search_shown: Glide,
    look_in: LookIn,

    /// The shown meeting's.
    summary: Option<String>,
    /// It's being written.
    summary_coming: bool,
    /// What the page waits for, and since when: what it says fades in.
    awaiting: Option<(Awaiting, Instant)>,
    /// The summary was written while they looked: it flows in from then, unless they did something since.
    written_at: Option<Instant>,
    /// The last words of the meeting shown came in then, and nothing is known yet of its summary.
    words_in: Option<Instant>,
    all_there: bool,
    /// How far down the page was as it began to.
    flows_from: Point<Pixels>,
    /// What runs over and over goes by the time since then.
    made: Instant,
    /// How far the shown meeting is with being transcribed again, when last looked.
    again_seen: Option<f32>,
    /// When a turn was asked to play from the kept sound: shown as playing until it ends.
    hearing: Option<Instant>,
    looked_for_summary: Instant,
    /// The shown meeting's own notes are being written, and whose they are; not yet saved since when.
    pad: Entity<TextField>,
    pad_of: Option<PathBuf>,
    unsaved: Option<Instant>,

    question: Entity<TextField>,
    search: Entity<TextField>,
    /// Finding words in what was said.
    find: Entity<TextField>,
    finding: bool,
    /// The shown meeting's title, while it's being typed.
    title: Entity<TextField>,
    renaming: Option<PathBuf>,
    /// A speaker's name, while it's being typed.
    speaker: Entity<TextField>,
    /// The speaker being given one: their meeting's file, the turn it's typed in, and what they're called now.
    naming: Option<(PathBuf, usize, String)>,
    /// The name in a dialog about a folder.
    folder_name: Entity<TextField>,
    /// Why something asked for didn't happen.
    problem: Option<String>,
    /// What was last copied, and when: it says so for a moment.
    copied: Option<(String, Instant)>,
    rating: how_was_it::Rating,

    answers: ask::Answers,
    backend: Arc<dyn AskBackend>,

    /// The meeting being recorded, and its file's length and time when last read: it's read again when they change.
    following: Option<(PathBuf, u64, Option<SystemTime>)>,
    /// What each side of it has said so far of a sentence not yet ended, shown in grey.
    live: [Option<String>; 2],
    going: Option<(PathBuf, meeting_bar::Now)>,
    /// The latest loudness, newest first.
    levels: [f32; 4],
    /// Notes were asked for here: their page opens once they've started.
    starting: Option<Instant>,
    microphones: Vec<Microphone>,

    focus: FocusHandle,
    scroll: ScrollHandle,
    said_scroll: ScrollHandle,
    answers_scroll: ScrollHandle,
    _watching: Vec<Subscription>,
}

/// The window, while it's open.
#[derive(Default)]
struct Open {
    window: Option<WindowHandle<MeetingsWindow>>,
    opening: bool,
}

impl Global for Open {}

/// `LOUDPAPER_MEETINGS`, or the Meetings folder beside the settings, where meeting notes are saved.
pub fn folder() -> Option<PathBuf> {
    match std::env::var_os("LOUDPAPER_MEETINGS") {
        Some(path) => Some(path.into()),
        None => Some(settings::folder()?.join("Meetings")),
    }
}

/// What the window opens at.
enum At {
    AsItWas,
    /// The meeting in this file.
    Meeting(PathBuf),
    Settings(preferences::Page),
}

/// Opens the window, or brings it forward and looks for new meetings.
pub fn open(cx: &mut App) {
    open_at(At::AsItWas, cx);
}

/// At the meeting in `file`, as when one ends.
pub fn open_meeting(file: PathBuf, cx: &mut App) {
    open_at(At::Meeting(file), cx);
}

/// The notes in `file` are finished: read again, if the window is open. Whatever it shows by now stays.
pub fn finished(cx: &mut App) {
    if let Some(window) = cx.try_global::<Open>().and_then(|open| open.window) {
        let _ = window.update(cx, |this, _, cx| this.rescan(cx));
    }
}

/// Whether the meeting in `file` is what they're looking at.
pub fn shows(file: &Path, cx: &mut App) -> bool {
    let Some(window) = cx.try_global::<Open>().and_then(|open| open.window) else { return false };
    let shown = |this: &mut MeetingsWindow, window: &mut Window, _: &mut Context<MeetingsWindow>| {
        window.is_window_active() && this.page == Page::Meeting(file.to_path_buf()) && this.tab() == Tab::Summary
    };
    window.update(cx, shown).unwrap_or(false)
}

pub fn open_settings(page: preferences::Page, cx: &mut App) {
    open_at(At::Settings(page), cx);
}

fn open_at(at: At, cx: &mut App) {
    let open = cx.default_global::<Open>();
    if open.opening {
        return;
    }
    if let Some(window) = open.window {
        let shown = window.update(cx, |this, window, cx| {
            window.activate_window();
            this.rescan(cx);
            this.start_at(&at, window, cx);
        });
        if shown.is_ok() {
            cx.activate(true);
            return;
        }
    }
    let Some(root) = folder() else {
        eprintln!("meetings: no folder");
        return;
    };
    let room = cx.primary_display().map_or(size(px(WIDTH), px(HEIGHT)), |display| display.bounds().size);
    // clear of the menu bar and the Dock on a small screen
    let fits = size(px(WIDTH).min(room.width - px(40.)), px(HEIGHT).min(room.height - px(140.)));
    let place = WindowBounds::Windowed(Bounds::centered(None, fits, cx));
    #[cfg(not(target_os = "macos"))]
    let place = crate::window_place::last(cx).unwrap_or(place);
    let options = WindowOptions {
        window_bounds: Some(place),
        titlebar: Some(TitlebarOptions {
            title: Some("Loudpaper".into()),
            // Windows draws its own bar, with its own buttons
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(18.), px(18.))),
        }),
        focus: true,
        // once it's where they left it
        show: false,
        kind: WindowKind::Normal,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(720.), px(480.))),
        ..Default::default()
    };
    look::load_fonts(cx);
    // in the Dock, and among the apps Cmd-Tab goes through, for as long as it's open
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
    let opening = cx.open_window(options, move |window, cx| {
        cx.new(|cx| {
            let mut this = MeetingsWindow::new(root, window, cx);
            this.start_at(&at, window, cx);
            this
        })
    });
    cx.global_mut::<Open>().opening = true;
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let open = cx.global_mut::<Open>();
            open.opening = false;
            match opened {
                Ok(window) => {
                    open.window = Some(window);
                    // where and as big as they left it
                    let keep = window.update(cx, |_, window, _| overlay::keep_place(window));
                    cx.defer(move |cx| {
                        if let Ok(keep) = keep {
                            keep();
                        }
                        let _ = window.update(cx, |_, window, _| window.activate_window());
                    });
                }
                Err(error) => {
                    eprintln!("meetings window: {error}");
                    leave_the_dock(cx);
                }
            }
        })
    })
    .detach();
}

/// Whether the window is open, or about to be.
pub fn is_open(cx: &mut App) -> bool {
    let Some((window, opening)) = cx.try_global::<Open>().map(|open| (open.window, open.opening)) else { return false };
    opening || window.is_some_and(|window| window.update(cx, |_, _, _| ()).is_ok())
}

/// The window is gone. The app leaves the Dock, unless it's being set up.
fn leave_the_dock(cx: &mut App) {
    if !crate::onboarding::is_open() {
        cx.set_activation_policy(ActivationPolicy::Accessory);
    }
}

/// Closes the window, if it's open: the app goes on in the menu bar.
pub fn close(cx: &mut App) {
    // after the key or click that asked, which the window may be in the middle of
    cx.defer(|cx| {
        if let Some(window) = cx.try_global::<Open>().and_then(|open| open.window) {
            // gone already, when it was closed before
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
}

/// The keys an input method has, or that are somebody else's.
fn is_plain(field: &Entity<TextField>, event: &KeyDownEvent, window: &Window, cx: &App) -> bool {
    let held = &event.keystroke.modifiers;
    // on a button beside it, Return presses the button
    let in_it = field.read(cx).focus_handle(cx).is_focused(window);
    in_it && !field.read(cx).is_composing() && !held.platform && !held.control && !held.alt
}

impl MeetingsWindow {
    fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let question = cx.new(|cx| TextField::lines(LONGEST_QUESTION, "", cx));
        let (mut asked_at, mut written_at) = (field::Place::default(), field::Place::default());
        let search = cx.new(|cx| TextField::bare(LONGEST_SEARCH, "Search meetings and settings", cx));
        let find = cx.new(|cx| TextField::bare(LONGEST_SEARCH, "Find in what was said", cx));
        let title = cx.new(|cx| TextField::new(LONGEST_TITLE, cx));
        let speaker = cx.new(|cx| TextField::new(LONGEST_NAME, cx));
        let new_to_do = cx.new(|cx| TextField::bare(to_do::LONGEST, "What do you need to do?", cx));
        let message = cx.new(|cx| TextField::lines(LONGEST_NOTES, "", cx));
        let folder_name = cx.new(|cx| TextField::new(LONGEST_NAME, cx));
        let pad = cx.new(|cx| TextField::lines(LONGEST_NOTES, "Type anything. It goes into the summary.", cx));
        let settings = cx.new(|cx| Preferences::new(window, cx));
        let watching = vec![
            // new meetings show up when the window comes forward
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.coming_up.read_soon();
                    this.rescan(cx);
                }
            }),
            #[cfg(not(target_os = "macos"))]
            cx.observe_window_bounds(window, |_, window, _| {
                if window.is_window_active() {
                    crate::window_place::keep(window.window_bounds(), false);
                }
            }),
            // what's found follows what's typed
            cx.observe(&search, |this, _, cx| {
                if let Some(chosen) = &mut this.searching {
                    *chosen = 0;
                }
                cx.notify();
            }),
            cx.observe(&find, |_, _, cx| cx.notify()),
            // what had the keys is gone, as when a menu closes: the window has them again
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.observe(&question, move |this, question, cx| {
                if asked_at.came_to_end(question.read(cx).place()) {
                    this.answers.question_scroll.scroll_to_bottom();
                }
                cx.notify();
            }),
            cx.observe(&pad, move |this, pad, cx| {
                let written = this.pad_of.as_ref().and_then(|path| this.meeting_in(path));
                let same = written.is_some_and(|meeting| meeting.notes.mine == written_lines(pad.read(cx).text()));
                if !same && this.unsaved.is_none() {
                    this.unsaved = Some(Instant::now());
                }
                if written_at.came_to_end(pad.read(cx).place()) && this.following_end(&this.scroll) {
                    this.scroll.scroll_to_bottom();
                }
                cx.notify();
            }),
            cx.subscribe_in(&settings, window, |this, _, went: &preferences::Went, window, cx| match went {
                preferences::Went::Back => this.go_back(window, cx),
                preferences::Went::Here => this.go(Page::Settings, window, cx),
                preferences::Went::ToAiApps => this.go(Page::AiApps, window, cx),
            }),
            // what was still being written is kept when the window closes
            cx.on_release(|this, cx| {
                this.drop_reply();
                this.drop_mic();
                this.save_pad(cx);
                if let Some(path) = this.renaming.take() {
                    this.save_title(&path, cx);
                }
                if let Some((path, _, from)) = this.naming.take() {
                    this.save_name(&path, &from, cx);
                }
                leave_the_dock(cx);
            }),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            root,
            meetings: Vec::new(),
            folders: Vec::new(),
            trashed: Vec::new(),
            dictations: Vec::new(),
            coming_up: ComingUp::new(),
            to_do: to_do::ToDo::new(),
            only: None,
            filing: series::Filing::read(),
            new_to_do,
            reply: None,
            mic: None,
            mic_ended: None,
            message,
            ai: ai::Ai::new(),
            slack: own_ai::Slack::default(),
            new_version: None,
            getting_update: false,
            gemini_card_closed: crate::settings::load().gemini_card_closed,
            news: crate::updates::News::Unknown,
            fetching: crate::fetch::Status::default(),
            today: None,
            page: FIRST,
            back: FIRST,
            back_at: Point::default(),
            before_settings: FIRST,
            settings,
            folded: false,
            height: HEIGHT,
            menu: None,
            dialog: None,
            tab: None,
            twice: false,
            asking: false,
            asking_shown: Glide::at(0.),
            about_to_ask: false,
            live_hidden: false,
            page_shown: Glide::at(1.),
            page_from: From::Nowhere,
            searching: None,
            search_shown: Glide::at(0.),
            look_in: LookIn::Everywhere,
            summary: None,
            summary_coming: false,
            awaiting: None,
            written_at: None,
            words_in: None,
            all_there: false,
            flows_from: Point::default(),
            made: Instant::now(),
            again_seen: None,
            hearing: None,
            looked_for_summary: Instant::now(),
            pad,
            pad_of: None,
            unsaved: None,
            question,
            search,
            find,
            finding: false,
            title,
            renaming: None,
            speaker,
            naming: None,
            folder_name,
            problem: None,
            copied: None,
            rating: how_was_it::Rating::default(),
            answers: ask::Answers::new(),
            backend: Arc::new(crate::own_ai::Chosen),
            following: None,
            live: [None, None],
            going: None,
            levels: [0.; 4],
            starting: None,
            microphones: Vec::new(),
            focus,
            scroll: ScrollHandle::new(),
            said_scroll: ScrollHandle::new(),
            answers_scroll: ScrollHandle::new(),
            _watching: watching,
        };
        this.rescan(cx);
        // a meeting being recorded shows its lines as they're written; a summary, written in the background after a
        // meeting ends, shows when it's there
        cx.spawn_in(window, async move |this, cx| {
            let mut next = FOLLOW_EVERY;
            let mut look_at = Instant::now();
            let mut dressed = None;
            loop {
                let dark = look::is_dark();
                if dressed.replace(dark) != Some(dark)
                    && let Ok(dress) = cx.update(|window, _| overlay::dress(window, dark))
                {
                    dress();
                }
                cx.background_executor().timer(next).await;
                let looked = this.update_in(cx, |this, window, cx| {
                    // where it was let go of
                    #[cfg(not(target_os = "macos"))]
                    if window.is_window_active() {
                        crate::window_place::keep(window.window_bounds(), true);
                    }
                    if Instant::now() >= look_at {
                        this.look(window, cx);
                        look_at = Instant::now()
                            + if this.is_live() || this.mic.is_some() { METER_EVERY } else { FOLLOW_EVERY };
                    }
                    let left = look_at.saturating_duration_since(Instant::now());
                    // written: shown at once, not at the next look
                    if matches!(this.awaiting, Some((Awaiting::Summary, _))) {
                        if matches!(&this.page, Page::Meeting(path) if !crate::local_notes::is_writing(path)) {
                            this.look_for_summary(cx);
                            this.await_more(cx);
                        }
                        if !this.has_light() {
                            return left.min(METER_EVERY);
                        }
                    }
                    if this.has_light() {
                        cx.notify();
                        return left.min(LIGHT_EVERY);
                    }
                    left
                });
                match looked {
                    Ok(wait) => next = wait,
                    Err(_) => break,
                }
            }
        })
        .detach();
        this
    }

    fn start_at(&mut self, at: &At, window: &mut Window, cx: &mut Context<Self>) {
        match at {
            At::AsItWas => {}
            At::Meeting(file) => {
                // just stopped: no longer the one going on
                self.follow_recording(cx);
                self.show(file, window, cx);
                self.come_from(From::Below);
            }
            At::Settings(page) => self.show_settings(*page, window, cx),
        }
    }

    /// Looks at what changes by itself: the meeting going on, a summary being written, what's not yet saved.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_recording(cx);
        // gone on with from its own page: its box for notes has those it had, before anything is typed over them
        if self.is_live()
            && self.renaming.is_none()
            && self.shown().is_some_and(|m| self.pad_of.as_ref() != Some(&m.path))
        {
            self.open_pad(window, cx);
        }
        self.await_more(cx);
        if let Some(since) = self.starting {
            if let Some(file) = meeting::recording_now() {
                self.starting = None;
                self.show(&file, window, cx);
            } else if since.elapsed() > Duration::from_secs(5) {
                // the pill says why not
                self.starting = None;
            }
        }
        if self.looked_for_summary.elapsed() >= SUMMARY_EVERY {
            self.looked_for_summary = Instant::now();
            self.look_for_summary(cx);
        }
        self.look_at_calendar(cx);
        self.look_at_ai(cx);
        self.look_at_updates(cx);
        self.look_at_models(cx);
        if self.page == Page::Settings {
            self.settings.update(cx, |settings, cx| settings.look(window, cx));
        }
        if self.unsaved.is_some_and(|since| since.elapsed() >= SAVE_AFTER) {
            self.save_pad(cx);
        }
        // a turn played from the kept sound: its sign goes back to play once it ends
        if let Some(asked) = self.hearing {
            cx.notify();
            let playing = crate::hear::is_on();
            // a small copy takes a moment to make ready before it plays
            if !playing && asked.elapsed() > Duration::from_secs(10) {
                self.hearing = None;
            }
        }
        if self.copied.take_if(|(_, at)| at.elapsed() >= COPIED_FOR).is_some() || self.rating.fades() {
            cx.notify();
        }
        self.tend_mic(window, cx);
        if self.page == Page::ActionItems && crate::hear::shape_came() {
            cx.notify();
        }
        // without a light, for how long it has taken
        if self.is_working() && motion::is_reduced() {
            cx.notify();
        }
        if self.answers.sweep() || self.to_do.sweep() || self.to_do.look(&self.meetings) {
            cx.notify();
        }
    }

    /// The meeting being recorded: in the list from when it starts, and read again each time its file changes; scrolled
    /// to the end of what was said, it stays there as lines come in.
    fn follow_recording(&mut self, cx: &mut Context<Self>) {
        let going = GOING.lock().ok().and_then(|mut going| {
            let (file, now, level) = going.as_mut()?;
            Some((file.clone(), now.clone(), std::mem::take(level)))
        });
        let seconds = |going: &Option<(PathBuf, meeting_bar::Now)>| {
            going.clone().map(|(file, now)| (file, meeting_bar::Now { elapsed: now.elapsed / 1_000, ..now }))
        };
        let level = going.as_ref().map_or(0., |(.., level)| *level);
        let going = going.map(|(file, now, _)| (file, now));
        let moved = self.is_live() && (level > 0.02 || self.levels[0] > 0.02);
        if moved || seconds(&going) != seconds(&self.going) {
            cx.notify();
        }
        self.going = going;
        self.levels.rotate_right(1);
        self.levels[0] = level;

        let at_end = self.following_end(&self.said_scroll);
        let live = meeting::live_now();
        if live != self.live {
            self.live = live;
            cx.notify();
            if at_end && self.is_live() {
                self.said_scroll.scroll_to_bottom();
            }
        }
        let Some(file) = meeting::recording_now() else {
            if self.following.take().is_some() {
                // over: its last lines, and whether a summary is coming
                self.rescan(cx);
            }
            return;
        };
        let Ok(about) = std::fs::metadata(&file) else { return };
        let stamp = (file.clone(), about.len(), about.modified().ok());
        if self.following.as_ref() == Some(&stamp) {
            return;
        }
        self.following = Some(stamp);
        let Some(n) = self.meetings.iter().position(|m| m.path == file) else {
            // started since the folder was read
            self.rescan(cx);
            return;
        };
        let folder = self.meetings[n].folder.clone();
        self.meetings[n] = Meeting::read(&file, folder);
        if at_end && self.page == Page::Meeting(file) {
            self.said_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn following_end(&self, scroll: &ScrollHandle) -> bool {
        -scroll.offset().y >= scroll.max_offset().y - px(AT_END)
    }

    /// The shown meeting's summary, if it has been written since, or written again.
    fn look_for_summary(&mut self, cx: &mut Context<Self>) {
        let Page::Meeting(path) = &self.page else { return };
        let path = path.clone();
        // transcribed again: how far, and once done, its new words
        let again = crate::again::progress(&path);
        if again != self.again_seen {
            if again.is_none() {
                self.read_again(&path);
            }
            self.again_seen = again;
            cx.notify();
        }
        if self.summary.is_some() && !self.summary_coming && again.is_none() {
            return;
        }
        // asked before it's read: written in between, it's read the next time; written again once transcribed again
        let coming = crate::local_notes::is_writing(&path) || again.is_some();
        let before = self.summary.clone();
        self.read_summary();
        if self.summary != before {
            // what it was about may be its title now
            self.read_again(&path);
        }
        if self.summary != before && self.summary.is_some() && self.summary_coming {
            (self.written_at, self.all_there) = (Some(Instant::now()), false);
            self.flows_from = self.scroll.offset();
        }
        if self.summary != before || coming != self.summary_coming {
            self.summary_coming = coming;
            cx.notify();
        }
    }

    /// Has the shown meeting's summary written from what was said, also when it has one.
    fn write_summary(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        let Page::Meeting(path) = &self.page else { return };
        if crate::settings::load().summaries == Some(false) {
            self.problem = Some("Summaries are off. You can turn them on in Settings, under Meetings.".into());
            return;
        }
        if !is_busy(path) {
            crate::local_notes::summarize_later(path.clone());
            self.summary_coming = true;
            // where it will be
            self.tab = None;
            self.scroll.set_offset(Point::default());
        }
    }

    /// Goes on with the shown meeting's notes.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        if let Page::Meeting(path) = &self.page {
            wish(Wish::GoOn(path.clone()));
        }
    }

    /// Whether the notes in this file can be gone on with: they're from today's meetings, and nothing is being done
    /// with them or recorded.
    fn can_go_on(path: &Path) -> bool {
        let recent = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < GO_ON_WITHIN));
        recent && !is_busy(path) && meeting::recording_now().is_none()
    }

    /// Has the shown meeting transcribed again from its kept sound, and then its summary written again.
    fn transcribe_again(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        let Page::Meeting(path) = &self.page else { return };
        if !is_busy(path) {
            crate::again::ask(path.clone());
            self.again_seen = Some(0.);
            self.summary_coming = true;
        }
    }

    fn read_summary(&mut self) {
        self.summary = self.shown().and_then(Meeting::summary);
    }

    /// Reads one meeting's file again, in its place in the list.
    fn read_again(&mut self, path: &Path) {
        if let Some(meeting) = self.meetings.iter_mut().find(|m| m.path == path) {
            *meeting = Meeting::read(path, meeting.folder.clone());
        }
    }

    /// Reads everything again, staying on the same page if it's still there.
    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.today = When::now();
        // only those changed since are read again: with hundreds, this happens each time the window comes forward
        self.meetings = notes::list_again(&self.root, std::mem::take(&mut self.meetings));
        if self.file_by_itself() {
            self.meetings = notes::list_again(&self.root, std::mem::take(&mut self.meetings));
        }
        self.folders = folders::list(&self.root);
        self.trashed = trash::list();
        self.dictations = dictations::load();
        self.to_do.read(&self.meetings);
        let has_meeting = |path: &PathBuf| self.meetings.iter().any(|m| &m.path == path);
        let has = |page: &Page| match page {
            Page::Meeting(path) => has_meeting(path),
            Page::Folder(name) => self.folders.iter().any(|folder| &folder.name == name),
            _ => true,
        };
        let (gone, back_gone, before_gone) = (!has(&self.page), !has(&self.back), !has(&self.before_settings));
        // a file that's gone can't be renamed or deleted
        if self.renaming.as_ref().is_some_and(|path| !has_meeting(path)) {
            self.renaming = None;
        }
        if matches!(&self.dialog, Some(Dialog::Delete(path)) if !has_meeting(path)) {
            self.dialog = None;
        }
        if back_gone {
            self.back = Page::Home;
        }
        if before_gone {
            self.before_settings = Page::Home;
        }
        if gone {
            self.page = self.back.clone();
            (self.tab, self.asking) = (None, false);
            self.answers.chat = self.chat_for_page();
        }
        self.read_summary();
        cx.notify();
    }

    fn meeting_in(&self, path: &Path) -> Option<&Meeting> {
        self.meetings.iter().find(|m| m.path == path)
    }

    /// The meeting on the page.
    fn shown(&self) -> Option<&Meeting> {
        match &self.page {
            Page::Meeting(path) => self.meeting_in(path),
            _ => None,
        }
    }

    /// The meeting on the page is the one going on.
    fn is_live(&self) -> bool {
        matches!(&self.page, Page::Meeting(path) if meeting::recording(path) && self.is_listening(path))
    }

    /// Notes are still being taken of it, and not only its last sentences read.
    fn is_listening(&self, path: &Path) -> bool {
        matches!(&self.going, Some((file, now)) if file == path && now.doing == meeting_bar::Doing::Listening)
    }

    /// The part of the shown meeting on its page: the one chosen, or its summary; what was said while it has none.
    fn tab(&self) -> Tab {
        let none = || {
            self.summary.is_none()
                && !self.is_waiting()
                && self.shown().is_some_and(|meeting| {
                    let said = !meeting.notes.turns.is_empty() || !meeting.notes.before.is_empty();
                    said && !is_busy(&meeting.path)
                })
        };
        self.tab.unwrap_or_else(|| if none() { Tab::Said } else { Tab::Summary })
    }

    fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.end_naming(true, window, cx);
        self.save_pad(cx);
        self.menu = None;
        (self.finding, self.twice) = (false, false);
        self.tab = Some(tab);
        // from its beginning: under the tabs, if they're at the top already
        self.scroll.set_offset(self.under_tabs());
        if tab == Tab::Mine {
            // read again: they may have changed since
            self.pad_of = None;
            self.open_pad(window, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Keeps up with what the shown meeting waits for: its last sentences, then its summary.
    fn await_more(&mut self, cx: &mut Context<Self>) {
        let was = self.awaiting.map(|(what, _)| what);
        if was == Some(Awaiting::Summary) {
            // read before the page stops waiting for it, or it would say there's none
            self.look_for_summary(cx);
        }
        let now = match &self.page {
            Page::Meeting(path) if self.is_live() || self.summary.is_some() || self.meeting_in(path).is_none() => None,
            Page::Meeting(path) if meeting::recording(path) => Some(Awaiting::Words),
            Page::Meeting(path) if crate::local_notes::is_writing(path) => Some(Awaiting::Summary),
            _ => None,
        };
        // its summary is begun a moment after the last words are in
        let has_ended = was == Some(Awaiting::Words) && now.is_none() && self.summary.is_none();
        self.words_in = has_ended.then(|| self.words_in.unwrap_or_else(Instant::now));
        if self.words_in.is_some_and(|since| since.elapsed() < BEGUN_WITHIN) {
            return;
        }
        if now != was {
            self.awaiting = now.map(|what| (what, Instant::now()));
            cx.notify();
        }
    }

    /// The page only says what it's waiting for.
    fn is_waiting(&self) -> bool {
        self.awaiting.is_some()
    }

    /// A light runs over what's shown, so it's drawn again and again.
    fn has_light(&self) -> bool {
        self.is_working() && !motion::is_reduced()
    }

    /// Something shown is being worked on: a summary, or an answer.
    fn is_working(&self) -> bool {
        self.is_waiting() && self.tab() == Tab::Summary
            || self.answers.is_answering()
            || matches!(self.page, Page::Home | Page::Folder(_)) && self.meetings.iter().any(pages::is_being_written)
    }

    /// Has the page come in, from there.
    fn come_from(&mut self, from: From) {
        self.page_from = from;
        self.page_shown = Glide::at(0.);
        self.page_shown.go(1., if from == From::Below { NOTES_COME } else { PAGE_COMES }, Ease::Out);
    }

    fn close_search(&mut self) {
        if self.searching.take().is_some() {
            self.search_shown.go(0., SEARCH_CLOSES, Ease::In);
        }
    }

    fn open_asking(&mut self) {
        if !self.asking {
            self.asking = true;
            self.asking_shown = Glide::at(0.);
            self.asking_shown.go(1., PAGE_COMES, Ease::Out);
        }
    }

    /// What a page is called, on the way back to it.
    fn page_name(&self, page: &Page) -> String {
        match page {
            Page::Home => "Home".into(),
            Page::Ask => "Ask".into(),
            Page::ActionItems => "Action items".into(),
            Page::Folder(name) => name.rsplit('/').next().unwrap_or(name).to_string(),
            Page::Meeting(_) => "the meeting".into(),
            Page::Dictation => "Dictation".into(),
            Page::Trash => "Trash".into(),
            Page::AiApps | Page::Settings => "Settings".into(),
        }
    }

    /// Goes to a page, keeping what was being typed on the one before.
    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.end_naming(true, window, cx);
        // joining two people is only done when it was asked about and answered
        self.dialog = self.dialog.take().filter(|dialog| !matches!(dialog, Dialog::Join { .. }));
        self.end_rename(true, window, cx);
        self.save_pad(cx);
        self.menu = None;
        self.close_search();
        if page == Page::Ask && self.page == Page::Ask {
            // from one chat, to all of them
            return self.show_chat(None, window, cx);
        }
        if page != self.page {
            self.problem = None;
            self.drop_reply();
            self.drop_mic();
            self.come_from(From::Nowhere);
            match (&page, &self.page) {
                (Page::Settings | Page::AiApps, Page::Settings | Page::AiApps) => {}
                (Page::Settings | Page::AiApps, before) => {
                    self.before_settings = before.clone();
                    let name = self.page_name(before);
                    self.settings.update(cx, |settings, _| settings.goes_back_to(name));
                }
                (Page::Meeting(_), Page::Meeting(_) | Page::Settings | Page::AiApps) => {}
                (Page::Meeting(_), before) => {
                    self.back = before.clone();
                    self.back_at = self.scroll.offset();
                }
                _ => {}
            }
            if self.page == Page::Ask {
                self.answers.left = self.answers.chat;
            }
            self.page = page;
            self.answers.chat = self.chat_for_page();
            (self.tab, self.twice, self.asking, self.finding) = (None, false, false, false);
            (self.awaiting, self.written_at) = (None, None);
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.question.update(cx, |field, cx| field.clear(window, cx));
        }
        match self.page {
            Page::Trash => self.trashed = trash::list(),
            Page::Dictation => self.dictations = dictations::load(),
            Page::AiApps | Page::Home | Page::Ask | Page::ActionItems => self.read_ai_now(),
            _ => {}
        }
        self.summary_coming = matches!(&self.page, Page::Meeting(path) if crate::local_notes::is_writing(path));
        self.read_summary();
        self.await_more(cx);
        if self.is_live() {
            self.open_pad(window, cx);
            self.said_scroll.scroll_to_bottom();
        } else if self.page == Page::Ask && self.can_ask() {
            // it's what the page is for
            window.focus(&self.question.read(cx).focus_handle(cx), cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Shows a page of Settings.
    fn show_settings(&mut self, page: preferences::Page, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Page::Settings, window, cx);
        self.settings.update(cx, |settings, cx| settings.go(page, window, cx));
    }

    /// Shows one of [`preferences::SETTINGS`].
    fn show_setting(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.go(if preferences::SETTINGS[n].page.is_some() { Page::Settings } else { Page::AiApps }, window, cx);
        self.settings.update(cx, |settings, cx| settings.show(n, window, cx));
    }

    /// Shows the meeting in this file.
    fn show(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.meeting_in(path).is_none() {
            self.rescan(cx);
        }
        // a title being typed as its last sentences came in: left to finish
        if self.renaming.as_deref() == Some(path) && self.page == Page::Meeting(path.to_path_buf()) {
            self.summary_coming = crate::local_notes::is_writing(path);
            self.read_summary();
            return cx.notify();
        }
        if self.meeting_in(path).is_some() {
            self.go(Page::Meeting(path.to_path_buf()), window, cx);
        }
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = match self.page {
            Page::Ask if self.answers.chat.is_some() => return self.show_chat(None, window, cx),
            Page::Meeting(_) => self.back.clone(),
            Page::Settings if self.settings.update(cx, |settings, cx| settings.step_back(window, cx)) => return,
            Page::Settings | Page::AiApps => self.before_settings.clone(),
            _ => return,
        };
        let from_meeting = matches!(self.page, Page::Meeting(_));
        self.go(back, window, cx);
        if from_meeting {
            if self.page == Page::Ask {
                self.answers.chat = self.answers.left.take();
            }
            self.scroll.set_offset(self.back_at);
        }
    }

    /// Starts writing in the shown meeting's own notes.
    fn open_pad(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meeting) = self.shown() else { return };
        let (path, mine) = (meeting.path.clone(), meeting.notes.mine.join("\n"));
        if self.pad_of.as_ref() != Some(&path) {
            self.save_pad(cx);
            self.pad_of = Some(path);
            self.pad.update(cx, |pad, cx| pad.set_text(&mine, window, cx));
            self.unsaved = None;
        }
        window.focus(&self.pad.read(cx).focus_handle(cx), cx);
    }

    /// Keeps what's written so far with the meeting it's about.
    fn save_pad(&mut self, cx: &mut App) {
        let (Some(_), Some(path)) = (self.unsaved.take(), self.pad_of.clone()) else { return };
        let lines = written_lines(self.pad.read(cx).text());
        // still being recorded: the recording writes its notes itself, or it would write over these
        if meeting::recording(&path) {
            meeting::change(&path, meeting::Change::Mine(lines));
        } else if let Some(meeting) = self.meeting_in(&path) {
            if let Err(error) = meeting.write_mine(&lines) {
                self.problem = Some(format!("Couldn’t save your notes: {error}"));
            }
            self.read_again(&path);
        } else {
            self.problem = Some("Couldn’t save your notes: the meeting isn’t there any more.".into());
        }
    }

    /// Starts typing the shown meeting's title, in place of it.
    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let Some(meeting) = self.shown() else { return };
        if self.renaming.as_ref() == Some(&meeting.path) {
            window.focus(&self.title.read(cx).focus_handle(cx), cx);
            return;
        }
        let (path, named) = (meeting.path.clone(), meeting.named().unwrap_or_default().to_string());
        // what it's called with no title
        let plain = meeting.title();
        self.problem = None;
        self.renaming = Some(path);
        self.title.update(cx, |field, cx| {
            field.set_placeholder(plain);
            field.set_text(&named, window, cx);
        });
        window.focus(&self.title.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// Stops typing a title, keeping it or not.
    fn end_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.renaming.take() else { return };
        if keep {
            self.save_title(&path, cx);
        }
        self.let_go(&self.title.clone(), window, cx);
        cx.notify();
    }

    /// Takes the keys from a field that's going away.
    fn let_go(&self, field: &Entity<TextField>, window: &mut Window, cx: &mut Context<Self>) {
        if field.read(cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
    }

    /// Writes the typed title into the meeting's file, if it changed.
    fn save_title(&mut self, path: &Path, cx: &App) {
        let typed = notes::one_line(self.title.read(cx).text());
        let Some(meeting) = self.meeting_in(path) else { return };
        if typed == meeting.named().unwrap_or_default() {
            return;
        }
        // still being recorded: the recording writes the new title itself, or it would write over this one. It's shown
        // once it has, on its next tick.
        if meeting::recording(path) {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let title = if typed.is_empty() { stem } else { typed };
            meeting::change(path, meeting::Change::Title(title));
            return;
        }
        self.problem = meeting.rename(&typed).err().map(|error| format!("Couldn’t rename it: {error}"));
        self.read_again(path);
    }

    /// Starts typing a speaker's name, in place of what they're called in this turn.
    fn start_naming(&mut self, turn: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.end_rename(true, window, cx);
        self.end_naming(true, window, cx);
        let Some(meeting) = self.shown() else { return };
        let Some(from) = meeting.notes.turns.get(turn).map(|turn| turn.speaker.clone()) else { return };
        let path = meeting.path.clone();
        // still being written, it would write over the name
        if is_busy(&path) {
            self.problem = Some("Names can be changed once its notes and summary are finished.".into());
            return cx.notify();
        }
        self.problem = None;
        self.speaker.update(cx, |field, cx| {
            field.set_placeholder(from.clone());
            field.set_text("", window, cx);
        });
        self.naming = Some((path, turn, from));
        window.focus(&self.speaker.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// Opens a call whose one other person has no name yet, to type it where they first speak.
    fn who_was_it(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.show(path, window, cx);
        if let Some(turn) = self.shown().filter(|meeting| meeting.path == path).and_then(|m| m.notes.unknown()) {
            self.set_tab(Tab::Said, window, cx);
            self.start_naming(turn, window, cx);
            self.speaker.update(cx, |field, _| field.set_placeholder("Their name"));
        }
    }

    /// Stops typing a speaker's name; kept, it goes on all their turns. Nothing typed changes nothing.
    fn end_naming(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _, from)) = self.naming.take() else { return };
        if keep {
            let to = notes::one_line(self.speaker.read(cx).text());
            // two people made one can't be told apart again: that's asked first
            match self.meeting_in(&path).and_then(|meeting| meeting.notes.other_speaker(&from, &to)) {
                Some(to) => self.dialog = Some(Dialog::Join { meeting: path, from, to }),
                None => self.save_name(&path, &from, cx),
            }
        }
        self.let_go(&self.speaker.clone(), window, cx);
        cx.notify();
    }

    /// Gives the speaker called `from` the name typed for them, everywhere in the meeting.
    fn save_name(&mut self, path: &Path, from: &str, cx: &App) {
        let typed = notes::one_line(self.speaker.read(cx).text());
        // the window is closing, with nobody to ask whether they're one person
        if self.meeting_in(path).is_none_or(|meeting| meeting.notes.other_speaker(from, &typed).is_none()) {
            self.name_speaker(path, from, &typed);
        }
    }

    fn name_speaker(&mut self, path: &Path, from: &str, typed: &str) {
        if is_busy(path) {
            self.problem = Some("Names can be changed once its notes and summary are finished.".into());
        } else if !typed.is_empty()
            && typed != from
            && let Some(meeting) = self.meeting_in(path)
        {
            let named = meeting.name_speaker(from, typed);
            if named.is_ok()
                && let Err(error) = crate::voices::named(path, from, typed)
            {
                eprintln!("voices: not remembered: {error}");
            }
            self.problem = named.err().map(|error| format!("Couldn’t change the name: {error}"));
            self.read_again(path);
            self.read_summary();
        }
    }

    /// Opens a box in the middle, with a name to type if it asks for one.
    fn ask_first(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.end_rename(true, window, cx);
        self.menu = None;
        self.problem = None;
        let name = match &dialog {
            Dialog::NewFolder(_) => Some(""),
            Dialog::RenameFolder(folder) => Some(folder.rsplit('/').next().unwrap_or(folder)),
            _ => None,
        };
        match name {
            Some(name) => {
                self.folder_name.update(cx, |field, cx| {
                    field.set_placeholder("Folder name");
                    field.set_text(name, window, cx);
                });
                window.focus(&self.folder_name.read(cx).focus_handle(cx), cx);
            }
            None => window.focus(&self.focus, cx),
        }
        self.dialog = Some(dialog);
        cx.notify();
    }

    /// Does what the box in the middle asked about. Where it can't, the box stays, and says why.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.clone() else { return };
        let typed = self.folder_name.read(cx).text().to_string();
        let done = match dialog {
            Dialog::Delete(path) => self.delete(&path, window, cx),
            Dialog::NewFolder(meeting) => folders::make(&self.root, &typed).map(|name| {
                self.rescan(cx);
                match meeting {
                    Some(path) => self.put(&path, Some(name), window, cx),
                    None => self.go(Page::Folder(name), window, cx),
                }
            }),
            Dialog::RenameFolder(folder) if self.is_busy(&folder) => {
                Err(std::io::Error::other(format!("wait until the notes in “{folder}” are finished")))
            }
            Dialog::RenameFolder(folder) => folders::rename(&self.root, &folder, &typed).map(|name| {
                self.filing.renamed(&folder, &name);
                if let Err(error) = self.answers.chats.renamed(&folder, &name) {
                    eprintln!("chats: {error}");
                }
                self.page = Page::Folder(name);
                self.rescan(cx);
            }),
            Dialog::ClearDictations => dictations::clear().map(|()| self.dictations.clear()),
            Dialog::Join { meeting, from, to } => {
                self.name_speaker(&meeting, &from, &to);
                Ok(())
            }
        };
        match done {
            Ok(()) => {
                self.dialog = None;
                window.focus(&self.focus, cx);
            }
            Err(error) => {
                self.problem = Some(format!("That didn’t work: {}.", error.to_string().trim_end_matches('.')))
            }
        }
        cx.notify();
    }

    /// A meeting in this folder is being recorded, or its summary written: its file can't move.
    fn is_busy(&self, folder: &str) -> bool {
        let inside = self.meetings.iter().filter(|m| folders::holds(folder, m.folder.as_deref()));
        inside.into_iter().any(|m| is_busy(&m.path))
    }

    /// Moves a meeting to the Trash, with its summary and any sound kept of it.
    fn delete(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> std::io::Result<()> {
        let Some(meeting) = self.meeting_in(path) else { return Ok(()) };
        // still being recorded: it stops writing its notes, or they'd come back
        let live = meeting::recording(path);
        if live {
            meeting::change(path, meeting::Change::Deleted);
        }
        let deleted = trash::delete(meeting.title(), trash::files(path, &meeting.summary_path()));
        self.unsaved = None;
        if deleted.is_ok() {
            // and stops listening, as was said when it was asked about
            if live {
                wish(Wish::Stop);
            }
            // from a list, they stay there
            if self.page == Page::Meeting(path.to_path_buf()) {
                let back = self.back.clone();
                self.go(back, window, cx);
            }
        }
        self.rescan(cx);
        deleted
    }

    fn put_back(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(gone) = self.trashed.get(n) else { return };
        self.problem = trash::put_back(gone).err().map(|error| format!("Couldn’t put it back: {error}"));
        self.rescan(cx);
    }

    /// Moves a meeting to a folder, or out of them all.
    fn put(&mut self, path: &Path, folder: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        // a title or a name being typed is kept before it moves, as what's written in its notes is
        self.end_rename(true, window, cx);
        self.end_naming(true, window, cx);
        self.save_pad(cx);
        cx.notify();
        if is_busy(path) {
            self.problem = Some("It can move once its notes and summary are finished.".into());
            return;
        }
        let Some(meeting) = self.meeting_in(path) else { return };
        let name = folders::called(meeting);
        match folders::put(&self.root, meeting, folder.as_deref()) {
            Ok(to) => {
                self.filing.moved(name, folder.as_deref());
                self.problem = None;
                self.filing.just_put = Some(to.clone());
                // what's typed in its notes from here on goes to where it is now
                if self.pad_of.as_deref() == Some(path) {
                    self.pad_of = Some(to.clone());
                }
                let shown = self.page == Page::Meeting(path.to_path_buf());
                if shown {
                    self.page = Page::Meeting(to);
                }
                self.rescan(cx);
                window.focus(&self.focus, cx);
            }
            Err(error) => self.problem = Some(format!("Couldn’t move it: {error}")),
        }
    }

    /// Makes a folder and moves these to it, but for any whose notes are still being written.
    fn put_all(&mut self, name: &str, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        match folders::make(&self.root, name) {
            Ok(folder) => {
                self.rescan(cx);
                for path in paths.iter().filter(|path| !is_busy(path)) {
                    self.put(path, Some(folder.clone()), window, cx);
                    if self.problem.is_some() {
                        break;
                    }
                }
            }
            Err(error) => self.problem = Some(format!("Couldn’t make the folder: {error}")),
        }
        cx.notify();
    }

    /// Takes away a folder with nothing in it.
    fn remove_folder(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        // only Finder's own file may be in it
        let dir = self.root.join(name);
        let _ = std::fs::remove_file(dir.join(".DS_Store"));
        match std::fs::remove_dir(&dir) {
            Ok(()) => {
                self.go(Page::Home, window, cx);
                self.rescan(cx);
            }
            Err(error) => self.problem = Some(format!("Couldn’t remove it: {error}")),
        }
        cx.notify();
    }

    /// Brings back what was asked here before, above the field.
    fn show_answers(&mut self, cx: &mut Context<Self>) {
        let beside = matches!(self.page, Page::Meeting(_) | Page::Folder(_));
        if beside && !self.asking && self.answers.chat.is_some() {
            self.open_asking();
            cx.notify();
        }
    }

    fn to_last_answer(&self) {
        match self.page {
            Page::Ask => self.scroll.scroll_to_bottom(),
            _ => self.answers_scroll.scroll_to_bottom(),
        }
    }

    fn copy(&mut self, what: &str, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some((what.into(), Instant::now()));
        cx.notify();
    }

    fn has_copied(&self, what: &str) -> bool {
        self.copied.as_ref().is_some_and(|(copied, _)| copied == what)
    }

    fn start_notes(&mut self, cx: &mut Context<Self>) {
        if self.starting.is_none() && self.going.is_none() {
            self.starting = Some(Instant::now());
            wish(Wish::Start);
            cx.notify();
        }
    }

    /// Starts notes named after this one in the calendar.
    fn take_notes_of(&mut self, event: Event, cx: &mut Context<Self>) {
        if self.starting.is_none() && self.going.is_none() {
            self.starting = Some(Instant::now());
            wish(Wish::Take(event));
            cx.notify();
        }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.end_rename(true, window, cx);
        self.search.update(cx, |field, cx| field.clear(window, cx));
        self.searching = Some(0);
        self.look_in = LookIn::Everywhere;
        self.search_shown.go(1., SEARCH_OPENS, Ease::Out);
        window.focus(&self.search.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// What a search finds, newest first, the dictations after the meetings; the latest meetings while nothing's typed.
    /// And how many there are in all.
    fn found(&self, cx: &App) -> (Vec<Found>, usize) {
        let typed = self.search.read(cx).text().trim().to_string();
        let mut meetings = notes::matching(&self.meetings, &typed);
        let words = notes::fold(&typed);
        let has = |text: &str| {
            let text = notes::fold(text);
            words.split_whitespace().all(|word| text.contains(word))
        };
        match self.look_in {
            LookIn::Everywhere => {}
            LookIn::Titles => meetings.retain(|&n| has(&self.meetings[n].title())),
            LookIn::Said if typed.is_empty() => {}
            LookIn::Said => meetings.retain(|&n| self.meetings[n].was_said(&typed)),
        }
        let said = self.look_in == LookIn::Everywhere && !typed.is_empty();
        let dictations = self.dictations.iter().enumerate().filter(|(_, said_then)| said && has(&said_then.text));
        let dictations: Vec<Found> = dictations.map(|(n, _)| Found::Dictation(n)).collect();
        let everywhere = self.look_in == LookIn::Everywhere;
        let settings = if everywhere { preferences::matching(&typed) } else { Vec::new() };
        let all = meetings.len() + dictations.len() + settings.len();
        // a meeting of that name is what's meant; one where the word was only said comes after the settings
        let named = meetings.iter().any(|&n| has(&self.meetings[n].title()));
        let meetings: Vec<Found> = meetings.into_iter().take(FOUND).map(Found::Meeting).collect();
        let settings: Vec<Found> = settings.into_iter().take(FOUND_SET).map(Found::Setting).collect();
        let dictations: Vec<Found> = dictations.into_iter().take(FOUND_SAID).collect();
        let found = if named { [meetings, settings, dictations] } else { [settings, meetings, dictations] };
        (found.concat(), all)
    }

    /// Goes to the chosen one of those found; the last line asks about all of them instead.
    fn open_found(&mut self, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (found, typed) = (self.found(cx).0, self.search.read(cx).text().trim().to_string());
        match self.searching.and_then(|n| found.get(n)).filter(|_| !ask) {
            Some(Found::Meeting(n)) => self.open_hit(&self.meetings[*n].path.clone(), &typed, window, cx),
            Some(Found::Dictation(_)) => self.go(Page::Dictation, window, cx),
            Some(Found::Setting(n)) => self.show_setting(*n, window, cx),
            None if typed.is_empty() => {}
            None => {
                self.go(Page::Ask, window, cx);
                self.answers.by_loudpaper();
                self.ask(&typed, window, cx);
            }
        }
    }

    /// Shows a meeting that was found, at the words when they're only in what was said.
    fn open_hit(&mut self, path: &Path, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show(path, window, cx);
        let sought = typed.to_lowercase();
        let said = self.shown().is_some_and(|meeting| {
            let named = meeting.title().to_lowercase().contains(&sought);
            let summary = self.summary.as_ref().is_some_and(|text| text.to_lowercase().contains(&sought));
            let mut said = meeting.notes.turns.iter().flat_map(|turn| &turn.paragraphs);
            !named && !summary && said.any(|text| text.to_lowercase().contains(&sought))
        });
        if said && !sought.is_empty() && !self.is_live() {
            self.open_find(window, cx);
            self.find.update(cx, |field, cx| field.set_text(typed, window, cx));
        }
    }

    fn search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "enter" && field::command_held(&event.keystroke.modifiers) {
            self.open_found(true, window, cx);
            return cx.stop_propagation();
        }
        if !is_plain(&self.search, event, window, cx) {
            return;
        }
        let Some(chosen) = self.searching else { return };
        let last = (self.found(cx).0.len() + usize::from(!self.search.read(cx).text().trim().is_empty())).max(1) - 1;
        match key {
            "up" => self.searching = Some(chosen.saturating_sub(1)),
            "down" => self.searching = Some((chosen + 1).min(last)),
            "enter" => self.open_found(false, window, cx),
            "escape" => {
                self.close_search();
                window.focus(&self.focus, cx);
            }
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }

    /// Puts the cursor in the question.
    fn focus_question(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.question.read(cx).focus_handle(cx), cx);
    }

    /// The keys the question field leaves to the window.
    fn question_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !is_plain(&self.question, event, window, cx) {
            return;
        }
        if self.mic_key(&event.keystroke.key, cx) {
            return cx.stop_propagation();
        }
        match event.keystroke.key.as_str() {
            // the list of who answers first, not what's typed
            "escape" if self.menu.is_some() => {
                self.menu = None;
                cx.notify();
            }
            "enter" => self.ask_typed(window, cx),
            "escape" if !self.question.read(cx).text().is_empty() => {
                self.question.update(cx, |field, cx| field.clear(window, cx));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn adding_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.mic_key(&event.keystroke.key, cx) {
            return cx.stop_propagation();
        }
        if !is_plain(&self.new_to_do, event, window, cx) {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.add_to_do(window, cx),
            "escape" => {
                self.new_to_do.update(cx, |field, cx| field.clear(window, cx));
                window.focus(&self.focus, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Return keeps what's typed for a title or a speaker's name, Escape doesn't.
    fn name_key(&mut self, title: bool, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !is_plain(if title { &self.title } else { &self.speaker }, event, window, cx) {
            return;
        }
        let keep = match event.keystroke.key.as_str() {
            "enter" => true,
            "escape" => false,
            _ => return,
        };
        if title {
            self.end_rename(keep, window, cx)
        } else {
            self.end_naming(keep, window, cx)
        }
        cx.stop_propagation();
    }

    /// The keys that work anywhere in the window, once whatever has the cursor has left them.
    /// What the menus and their keys do here: only what can be done now, so the rest is grey.
    fn with_actions<E: InteractiveElement + FluentBuilder>(&self, on: E, cx: &mut Context<Self>) -> E {
        let free = self.dialog.is_none();
        let live = meeting::recording_now().is_some();
        let on = on
            .on_action(|_: &menus::CloseWindow, window, _| window.remove_window())
            .on_action(|_: &menus::Minimize, window, _| window.minimize_window())
            .on_action(|_: &menus::Zoom, window, _| window.zoom_window())
            .on_action(|_: &menus::ShowWindow, window, _| window.activate_window())
            .on_action(cx.listener(|this, _: &menus::NextField, window, cx| this.tab_to(true, window, cx)))
            .on_action(cx.listener(|this, _: &menus::PreviousField, window, cx| this.tab_to(false, window, cx)));
        if !free {
            return on;
        }
        macro_rules! goes {
            ($to:expr, $action:ty, $page:expr) => {
                $to.on_action(cx.listener(|this, _: &$action, window, cx| this.go($page, window, cx)))
            };
        }
        let on = goes!(on, menus::GoDictation, Page::Dictation);
        let on = on
            .when(self.can_go_back(), |on| {
                on.on_action(cx.listener(|this, _: &menus::GoBack, window, cx| this.go_back(window, cx)))
            })
            .when(!matches!(self.page, Page::Settings | Page::AiApps), |on| {
                on.on_action(cx.listener(|this, _: &menus::ToggleSide, _, cx| this.fold(cx)))
            });
        if !crate::MEETINGS {
            return on;
        }
        let on = goes!(on, menus::GoHome, Page::Home);
        let on = goes!(on, menus::GoAsk, Page::Ask);
        let on = goes!(on, menus::GoActionItems, Page::ActionItems);
        on.on_action(cx.listener(|this, _: &menus::FindMeetings, window, cx| this.open_search(window, cx)))
            .on_action(cx.listener(|this, _: &menus::NewFolder, window, cx| {
                this.ask_first(Dialog::NewFolder(None), window, cx);
            }))
            .when(!live, |on| on.on_action(cx.listener(|this, _: &menus::StartNotes, _, cx| this.start_notes(cx))))
            .when(live, |on| on.on_action(|_: &menus::StopNotes, _, _| wish(Wish::Stop)))
            .when(self.can_ask(), |on| {
                on.on_action(cx.listener(|this, _: &menus::AskHere, window, cx| {
                    window.focus(&this.question.read(cx).focus_handle(cx), cx);
                    this.show_answers(cx);
                }))
            })
            .when(self.shown().is_some() && !self.is_live(), |on| {
                on.on_action(cx.listener(|this, _: &menus::FindHere, window, cx| this.open_find(window, cx)))
            })
    }

    /// To the next thing that can be pressed or typed in, or the one before; not to a field under what's open.
    fn tab_to(&self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let over = |(field, _): &(&Entity<TextField>, bool)| match (&self.dialog, self.searching) {
            (Some(_), _) => **field == self.folder_name,
            (None, Some(_)) => **field == self.search,
            (None, None) => self.menu.is_none(),
        };
        let under = self.fields().into_iter().filter(|field| !over(field));
        let under: Vec<_> = under.map(|(field, _)| field.read(cx).focus_handle(cx)).collect();
        // each field once at most
        for _ in 0..=under.len() {
            if next {
                window.focus_next(cx)
            } else {
                window.focus_prev(cx)
            }
            if !under.iter().any(|field| field.is_focused(window)) {
                break;
            }
        }
    }

    /// Tab or the arrows have come to something that can be pressed.
    fn on_a_button(&self, window: &Window, cx: &App) -> bool {
        let typing = self.fields().iter().any(|(field, _)| field.read(cx).focus_handle(cx).is_focused(window));
        !typing && !self.focus.is_focused(window) && window.focused(cx).is_some()
    }

    /// What the arrows and the page keys do with nothing else to do: scroll the page.
    fn scroll_by(&mut self, key: &str, back: bool, cx: &mut Context<Self>) {
        let page = if self.is_live() { &self.said_scroll } else { &self.scroll };
        let (at, most) = (page.offset(), page.max_offset().y);
        // the last line stays in view, to go on reading from
        let screen = (page.bounds().size.height - px(40.)).max(px(40.));
        let to = match key {
            "up" => at.y + px(40.),
            "down" => at.y - px(40.),
            "pageup" => at.y + screen,
            "space" if back => at.y + screen,
            "home" => px(0.),
            "end" => -most,
            _ => at.y - screen,
        };
        page.set_offset(point(at.x, to.clamp(-most, px(0.))));
        cx.notify();
    }

    fn can_go_back(&self) -> bool {
        match self.page {
            Page::Ask => self.answers.chat.is_some(),
            Page::Meeting(_) | Page::Settings | Page::AiApps => true,
            _ => false,
        }
    }

    /// Folds the side away, or out again.
    fn fold(&mut self, cx: &mut Context<Self>) {
        self.folded = !self.folded;
        menus::show(!self.folded, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let held = &keys.modifiers;
        let composing = self.fields().iter().any(|(field, _)| field.read(cx).is_composing());
        if composing || held.control || held.alt || held.platform {
            return;
        }
        if self.mic_key(&keys.key, cx) {
            return cx.stop_propagation();
        }
        match keys.key.as_str() {
            // what Tab came to is pressed instead
            "enter" | "space" if self.on_a_button(window, cx) => return,
            // what can't be taken back is clicked, or come to with Tab
            "enter" if matches!(self.dialog, Some(Dialog::ClearDictations | Dialog::Join { .. })) => {}
            "enter" if self.dialog.is_some() => self.confirm(window, cx),
            "up" | "down" if self.menu.is_some() || self.on_a_button(window, cx) => {
                self.tab_to(keys.key == "down", window, cx);
            }
            "up" | "down" | "pageup" | "pagedown" | "home" | "end" | "space" if self.dialog.is_none() => {
                self.scroll_by(&keys.key, held.shift, cx);
            }
            "escape" => self.close_top(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The text fields, and whether each is on the window now.
    fn fields(&self) -> [(&Entity<TextField>, bool); 9] {
        let named = matches!(self.dialog, Some(Dialog::NewFolder(_) | Dialog::RenameFolder(_)));
        let shown = self.shown().map(|meeting| &meeting.path);
        [
            (&self.question, self.can_ask() && !self.is_waiting()),
            (&self.search, self.searching.is_some()),
            (&self.find, self.finding && shown.is_some() && self.tab() == Tab::Said),
            (&self.title, shown.is_some() && self.renaming.as_ref() == shown),
            (&self.speaker, self.naming.is_some() && self.tab() == Tab::Said),
            (&self.folder_name, named),
            (&self.new_to_do, self.page == Page::ActionItems || self.page == Page::Home && !self.meetings.is_empty()),
            (&self.message, self.page == Page::ActionItems && self.has_message()),
            (&self.pad, self.is_live() || (shown.is_some() && self.tab() == Tab::Mine)),
        ]
    }

    /// Takes the keys back from a field that's gone from the window, as when the call ends: they'd go nowhere.
    fn keep_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = |(field, on): &(&Entity<TextField>, bool)| !on && field.read(cx).focus_handle(cx).is_focused(window);
        if self.fields().iter().any(gone) {
            window.focus(&self.focus, cx);
        }
    }

    /// The Ask field is on this page: there's something to ask about.
    fn can_ask(&self) -> bool {
        match &self.page {
            Page::Home => !self.meetings.is_empty(),
            Page::Ask => self.can_go_on_chatting(),
            Page::Folder(name) => self.meetings.iter().any(|m| folders::holds(name, m.folder.as_deref())),
            Page::Meeting(path) => {
                !meeting::recording(path)
                    && self.meeting_in(path).is_some_and(|m| !m.notes.turns.is_empty() || !m.notes.before.is_empty())
            }
            Page::ActionItems | Page::Dictation | Page::Trash | Page::AiApps | Page::Settings => false,
        }
    }

    /// Closes whatever is on top.
    fn close_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.take().is_some() || self.menu.take().is_some() {
        } else if self.searching.is_some() {
            self.close_search();
        } else if std::mem::take(&mut self.finding) {
            self.find.update(cx, |field, cx| field.clear(window, cx));
        } else if std::mem::take(&mut self.asking) {
        } else if self.shown().is_some() && self.pad.read(cx).focus_handle(cx).is_focused(window) {
            self.save_pad(cx);
        } else if matches!(self.page, Page::Settings | Page::AiApps) {
            return self.go_back(window, cx);
        } else {
            return;
        }
        self.problem = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Finding words in what was said.
    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab() != Tab::Said {
            self.set_tab(Tab::Said, window, cx);
        }
        self.twice = false;
        self.finding = !self.finding;
        self.find.update(cx, |field, cx| field.clear(window, cx));
        let to = if self.finding { self.find.read(cx).focus_handle(cx) } else { self.focus.clone() };
        window.focus(&to, cx);
        cx.notify();
    }

    fn toggle(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        if self.menu == Some(Menu::Microphone) {
            self.microphones = crate::mic::all();
        }
        cx.notify();
    }

    fn open_in_editor(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        let Some(meeting) = self.shown() else { return };
        if let Err(error) = std::process::Command::new(crate::onboarding::OPENER).arg(&meeting.path).status() {
            eprintln!("meetings: {error}");
        }
    }
}

/// Its last sentences are being read, or its summary written, or it's transcribed again: its file is still being written.
fn is_busy(path: &Path) -> bool {
    meeting::recording(path) || crate::local_notes::is_writing(path) || crate::again::progress(path).is_some()
}

/// What's written, a line each, without the empty ones.
fn written_lines(text: &str) -> Vec<String> {
    text.lines().map(notes::one_line).filter(|line| !line.is_empty()).collect()
}
