// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Menu bar app: hold the key, talk, let go, and the words go into the app in front.

// no black window behind it
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod again;
mod ai_apps;
mod app_log;
mod calendar;
mod call_names;
mod call_watch;
mod card;
mod chats;
mod context_menu;
mod deliver;
mod dictations;
mod face;
mod feedback;
mod fetch;
mod gemini;
mod hear;
mod kept_audio;
mod local_notes;
mod login_item;
mod look;
mod meeting;
mod meeting_bar;
mod meetings_window;
mod menus;
mod mic;
mod mic_list;
mod motion;
mod onboarding;
mod overlay;
mod own_ai;
mod pause;
mod pill;
mod preferences;
mod quieter;
mod quitting;
mod reader;
mod reply;
mod safety_copy;
mod scroll_bar;
mod settings;
mod shortcut;
mod sounds;
mod speed_test;
mod store;
mod system_audio;
mod text_box;
mod tidy;
mod updates;
mod voices;
mod wake;
// the Mac keeps the window's place itself, and only tries this one
#[cfg(any(not(target_os = "macos"), test))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod window_place;
mod word_list;

use call_watch::CallWatch;
use card::Card;
use gpui::{App, Context, Entity, WindowHandle, prelude::*};
use meeting::{Meeting, NotStarted};
use meeting_bar::{Doing, MeetingBar};
use meetings_window::{Wish, notes::When};
use mic::Mic;
use onboarding::Onboarding;
use pill::{Ask, Pill};
use reader::Reader;
use safety_copy::{CutOff, SafetyCopy};
use shortcut::Shortcut;
use sounds::Sound;
use std::{
    error::Error,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use text_box::Watcher;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};
use updates::{News, place};
use voice_core::{
    Language, Millis,
    ahead::{Ahead, Next},
    calendar::{REMIND_LATE, counting_down, to_remind},
    calls::{ASKED_MS, CallApp, Calls, Event, Notes},
    clean,
    hold::Hold,
    lang::{has_bangla, has_devanagari},
    onboarding::Permission,
    output::{Format, Outputs},
    router::{AppCatalog, Command},
    session::{Delivery, Effect, PASTED_MS, Problem, ReadError, SAMPLE_RATE, Session, TakeId, View},
    settings::{English, Settings, Tidy},
    silent_mic::SilentMic,
    words::{all_hints, spell_meeting},
};
use voice_speech::Models;
use wake::Wake;

/// How often the app looks for keys, sound and finished text while a dictation is on...
const TICK: Duration = Duration::from_millis(16);
/// ...and the rest of the day, when only the shortcut matters.
const IDLE_TICK: Duration = Duration::from_millis(25);
/// A wait the person would notice.
const SLOW: Duration = Duration::from_millis(400);
/// What the pill says after the wake word, before its sound meter takes over.
const GO_AHEAD: &str = "Go ahead";
const GO_AHEAD_MS: u64 = 1_500;
/// What's on the pill stays this long after the mouse leaves it.
const HELD_MS: Millis = 1_000;
const START_MEETING: &str = "Take meeting notes";
const STOP_MEETING: &str = "Stop meeting notes";
const FINISHING_MEETING: &str = "Finishing meeting notes…";
/// How long the offer to take notes of a call stays up.
const OFFER_MS: Millis = 15_000;
/// A call seen this soon after notes start, 10 s, was on already: it takes a few seconds to tell.
const CALL_WAS_ON_MS: Millis = 10_000;
/// Notes started from a meeting's reminder are of the call that comes within this, 10 minutes: its link opens a
/// waiting room first, or an app that takes a while.
const REMINDED_CALL_WITHIN_MS: Millis = 10 * 60_000;
/// Nobody has talked for this long, 10 minutes: whether the meeting is over is asked, and for how long.
const QUIET_MS: Millis = 10 * 60_000;
const QUIET_ASKED_MS: Millis = 60_000;
/// How long it asks whether to go on with notes the app closed during, and how long it waits with their summary.
const GO_ON_ASKED_MS: Millis = 60_000;
/// How long it asks about a dictation cut off.
const CUT_OFF_ASKED_MS: Millis = 60_000;
/// How often the ones older than a day are looked for.
const CUT_OFF_CLEARED_EVERY: Duration = Duration::from_secs(15 * 60);
const GO_ON_MS: Millis = 10 * 60_000;
/// How long it asks whether to stop the notes and quit.
const QUIT_ASKED_MS: Millis = 30_000;
/// How long quitting waits for a dictation to be read and typed.
const READ_WITHIN_MS: Millis = 10_000;
/// How long quitting waits for the notes and their summary.
/// How long the box about a summary's to-dos stays.
const TO_DOS_MS: Millis = 20_000;
const QUIT_WITHIN_MS: Millis = 3 * 60_000;
/// How long after the words Return is pressed to send them.
const SEND_AFTER_MS: Millis = 150;
/// How long after a dictation was typed it asks how it was, when it does.
const ASK_HOW_MS: Millis = 2_500;
/// How long the pill says there's no speech model yet.
const NO_MODEL_MS: Millis = 8_500;
/// How long after the wake word's listening couldn't start it's tried again.
const WAKE_AGAIN: Duration = Duration::from_secs(30);
/// How long a stopped meeting waits for its last sentences to be read.
const MEETING_WAIT: Duration = Duration::from_secs(60);
/// How long a meeting that's over waits for its notes to be written, when the disk won't take them.
const SAVE_WAIT: Duration = Duration::from_secs(10 * 60);

/// How many dictations the recent list keeps, until the app quits.
const RECENT: usize = 50;

/// How often the Mac is asked whether it's light or dark.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How often it's looked whether a meeting is about to start.
const REMINDERS_EVERY: Duration = Duration::from_secs(1);

/// How often the calendar is read, for meetings to remind them of.
const READ_CALENDAR_EVERY: Duration = Duration::from_secs(60);

/// How often the sound of meetings is looked at, to delete what's been kept long enough.
const FORGET_EVERY: Duration = Duration::from_secs(60 * 60);

struct VoiceApp {
    started: Instant,
    /// When the sound of meetings was last looked at.
    forgot_at: Instant,
    /// The calendar's coming week, for reminders, as last read: when that was, and whether it's being read now. Kept
    /// only here, and never logged.
    events: Vec<calendar::Event>,
    /// When the Mac's look, light or dark, was last asked.
    look_at: Instant,
    /// When it was last looked whether a meeting is about to start.
    reminders_at: Option<Instant>,
    events_read: Option<Instant>,
    reading_events: bool,
    /// Meetings reminded of already, by their title and start.
    reminded: Vec<(String, i64)>,
    /// The meeting the box reminds them of.
    reminding: Option<calendar::Event>,
    /// The app in front when a dictation began: if another is by the time its words are ready, they're not pasted
    /// there, nor sent.
    fronts: Vec<(TakeId, Option<i32>)>,
    /// Meetings cut short when the app closed, whose summaries wait for no meeting to be recorded.
    cut_short: Vec<PathBuf>,
    /// When to look for those once more, and the ones found first: one that stopped only just now, the app opened again
    /// at once, could still have been going in another copy.
    cut_short_again: Option<(Instant, Vec<PathBuf>)>,
    /// Notes the app closed during a moment ago, to be offered to go on with: until then they get no summary.
    unfinished: Option<Unfinished>,
    /// The sound of the dictation going on, in case the app closes before its words are typed.
    safety_copy: Option<SafetyCopy>,
    /// Dictations cut off when the app closed: to ask about, asked about now, to be read once there's no other, and being
    /// read, with whether it was.
    cut_off: Vec<CutOff>,
    cut_off_asked: Option<CutOff>,
    cut_off_wanted: Option<CutOff>,
    cut_off_read: Option<(TakeId, CutOff, bool)>,
    /// When those nobody wanted were last looked for, to delete.
    cut_off_cleared: Instant,
    /// Notes to go on with, and the call they're of, once the box about them has gone.
    going_on: Option<(PathBuf, Option<CallApp>)>,
    /// The summary model has just come: the summaries that waited for it are written once no meeting is recorded.
    summaries_wait: bool,
    /// The meeting they chose to join from its reminder: the notes about to start are named after it.
    notes_for: Option<calendar::Event>,
    /// They chose to join a meeting and take notes: the notes start once the box has gone.
    start_reminded: bool,
    /// The notes of a meeting stopped a moment ago, to open at once: its last sentences and its summary show there as
    /// they come.
    just_stopped: Option<PathBuf>,
    session: Session,
    /// Which letters Bangla and Hindi are typed in, app by app.
    output: Outputs,
    /// The app last typed into, and when: where an app won't say what is before the cursor, a dictation soon after
    /// another in the same app goes after it with a space.
    /// The app last typed in, when, and how many times Return had been pressed by then.
    last_typed: Option<(String, std::time::Instant, u64)>,
    reader: Reader,
    mic: Option<Mic>,
    /// Whether that microphone sends anything at all.
    silent: Option<SilentMic>,
    pill: Entity<Pill>,
    window: PillWindow,
    recent: Vec<String>,
    /// None in a demo, or when the shortcut is taken.
    shortcut: Option<Shortcut>,
    /// Sees corrections to what was just pasted.
    watcher: Watcher,
    /// The last word learned that way, while it can be taken back.
    learned: Option<word_list::Added>,
    paster: deliver::Paster,
    /// Says a new version is out, once one is.
    update_item: Option<MenuItem>,
    copy_last: MenuItem,
    edit_words: MenuId,
    set_up: MenuId,
    open_settings: MenuId,
    open_meetings: MenuId,
    /// The settings as last acted on, and `settings::saved()` then.
    saved: Settings,
    acted_on: u64,
    menu: Menu,
    /// The microphones in the menu, by the name each stands for.
    microphones: Vec<(CheckMenuItem, String)>,
    /// Ticked while the app listens for the wake word.
    listen_for: CheckMenuItem,
    /// Listening for the wake word, when it's on.
    wake: Option<Wake>,
    /// Another microphone was chosen: it listens on that one once the dictation is over.
    wake_moves: bool,
    /// How many dictations were typed since the app opened, and when to ask how the last one went.
    typed: u32,
    ask_how_at: Option<Millis>,
    /// When to press Return for words just typed, and the app they went to.
    send_at: Option<(Millis, Option<i32>)>,
    /// When the pill showing what the wake word did goes away, while it's up.
    wake_pill: Option<(View, Millis)>,
    /// A dictation the wake word started, which ends when they stop talking.
    ends_on_pause: Option<pause::EndOnPause>,
    /// Taking meeting notes, while it is.
    meeting: Option<Meeting>,
    /// Stopped, with its last sentences still being read: opened once they're in, or after a minute.
    closing: Option<(Meeting, Instant)>,
    /// Meetings transcribed again from their kept sound.
    again: again::Again,
    /// The models fetched so far, and when what's wanted was last looked at.
    fetched: (Vec<fetch::Pack>, Instant),
    meeting_item: MenuItem,
    /// Ticked while the app offers to take notes of calls.
    offer_notes: CheckMenuItem,
    keep_audio: CheckMenuItem,
    /// Looking for calls: while it offers notes, or takes notes of one.
    call_watch: Option<CallWatch>,
    calls: Calls,
    /// The bar for the meeting being recorded or finished, the part of the screen it has, and where the last one was.
    bar: Option<(Window<MeetingBar>, gpui::Bounds<gpui::Pixels>)>,
    bar_place: meeting_bar::Place,
    /// Bars on their way out.
    bars_going: Vec<WindowHandle<MeetingBar>>,
    /// The box on screen about a call, what it's about, and when it goes away.
    card: Option<(Window<Card>, About, Millis)>,
    /// A call to take notes of once the box that asked is out: opening the microphone holds the app up for a moment.
    starting: Option<CallApp>,
    /// Boxes on their way out.
    cards_going: Vec<WindowHandle<Card>>,
    /// How long that box stays up in all, for the ring around its sign.
    card_for: Millis,
    /// Meetings whose summaries were just written, and the one the box on screen is about.
    ready: Vec<PathBuf>,
    to_dos_of: Option<PathBuf>,
    /// The dictation that's a reply said on the Action items page, not to be typed.
    replying: Option<TakeId>,
    /// The last ones said for the app's own window, also those since let go of: none is ever typed into an app.
    own: Vec<TakeId>,
    /// The call the notes are of, if one was on when they started: they end with it,
    notes_of: Option<CallApp>,
    /// The notes going on were started from a meeting's reminder: the call they're of may come a while later.
    notes_reminded: bool,
    /// When to try listening for the wake word again, after it couldn't start.
    wake_again_at: Option<std::time::Instant>,
    /// unless they said to keep going when it ended.
    keep_going: bool,
    /// When someone was last heard in the notes going on, or it was last asked whether the meeting is over.
    quiet_since: Millis,
    /// Quit Completely was chosen: the app ends once the notes are written, and by then at the latest.
    quit_by: Option<Millis>,
    /// The last dictation was hands-free, by the key and Space.
    was_free: bool,
    /// A speech model for a language they speak is here.
    reads: bool,
    /// What the notes are called while they only have the date: "Slack call".
    notes_call: Option<&'static str>,
    /// The calendar's link for the notes being taken goes to Google Meet.
    notes_in_meet: bool,
    /// What's wrong with the microphone for the notes, to say on the pill; and that the pill says so now: choosing
    /// another there is for the notes, not for a dictation.
    notes_problem: Option<Problem>,
    pill_for_notes: bool,
    quit: MenuId,
    /// The setup window, while it's open.
    setup: Option<Setup>,
    demo: Option<Demo>,
    /// Dictations read in pieces while they're being said.
    ahead: Ahead,
    /// The last dictation that ended, when, and how long it was: the log says how long its words took.
    ended: Option<(TakeId, std::time::Instant, usize)>,
    /// The sound of the last two dictations not yet read, and whether each was read again: one the speech helper fails
    /// on (it crashed) is read once more, not lost, even when the next dictation has started meanwhile.
    unread: Vec<(TakeId, Vec<f32>, bool)>,
    /// The dictation whose words are being tidied before they're typed.
    tidying: Option<tidy::Tidying>,
    /// The last one read, and the language it was read in.
    read_in: Option<(TakeId, Language)>,
    /// `--keep FOLDER`: every recording is also saved there, to compare models on. Never on by default.
    keep: Option<PathBuf>,
    // goes away when dropped
    tray: TrayIcon,
    /// What the menu bar counts down to, the words beside its icon, and its line in the menu.
    counting: Option<(calendar::Event, String, MenuItem)>,
}

/// A window of the app's own, which GPUI opens in its own time.
struct Window<T: 'static> {
    view: Entity<T>,
    /// None until GPUI has opened it.
    handle: Option<WindowHandle<T>>,
}

struct Unfinished {
    file: PathBuf,
    title: String,
    /// It's been asked, as the app opened.
    asked: bool,
}

/// What the box on screen is about.
#[derive(Clone, Copy, Debug, PartialEq)]
enum About {
    /// A call began: take notes?
    Call(CallApp),
    /// The app closed during a meeting: go on with its notes? And the call that just began, if that's why it's asked.
    GoOn(Option<CallApp>),
    /// The meeting in the calendar starting at this minute is about to: join it and take notes?
    Coming(i64),
    /// It seems to have ended: the notes stop by themselves, then.
    Ending(CallApp),
    /// Nobody has talked for a long while: is it over?
    Quiet,
    /// Quit Completely, while notes are being taken: stop them and quit?
    Quitting,
    /// Quitting once the notes are written: quit now?
    Finishing,
    /// The app closed in the middle of a dictation: type it out?
    CutOff,
    /// A meeting's summary is ready, with to-dos for them: look at those?
    ToDos,
}

/// GPUI opens windows in its own time, so the pill can be told to hide before its window is there.
enum PillWindow {
    Closed,
    Opening,
    Open(WindowHandle<Pill>),
}

struct Setup {
    onboarding: Entity<Onboarding>,
    /// None until GPUI has opened it.
    window: Option<WindowHandle<Onboarding>>,
    looked_at: Instant,
}

/// How often the setup window looks again at what System Settings allows.
const SETUP_LOOK: Duration = Duration::from_millis(500);
/// How often what the settings want fetched is looked at again.
const FETCH_LOOK: Duration = Duration::from_secs(2);

/// `--demo FILE.wav`: a recording in place of the microphone, and the text printed instead of typed.
struct Demo {
    samples: Vec<f32>,
    played: usize,
    done_at: Option<Millis>,
}

impl VoiceApp {
    fn new(
        demo: Option<Demo>,
        keep: Option<PathBuf>,
        everything: bool,
        cx: &mut Context<Self>,
    ) -> Result<Self, Box<dyn Error>> {
        // the models still to come, fetched in the background once they've said which: English first
        quieter::start();
        let fetcher = fetch::start(models_folder());
        let fetched = fetch::ALL.into_iter().filter(|pack| fetch::ready(fetcher.root(), *pack)).collect();
        if demo.is_none() && settings::load().may_fetch() {
            if settings::load().setup_done {
                fetch::clear_unchosen(fetcher.root(), settings::load().languages());
            }
            fetch::wanted(&settings::load()).into_iter().for_each(|pack| fetcher.want(pack));
        }
        let setup = demo.is_none()
            && (everything || {
                onboarding::note_allowed();
                onboarding::wanted()
            });
        shortcut::use_key(settings::load().talk_key);
        let shortcut = match Shortcut::new() {
            _ if demo.is_some() => None,
            Ok(shortcut) => Some(shortcut),
            Err(error) => {
                eprintln!("shortcut: {error}");
                None
            }
        };

        let copy_last = MenuItem::new("Copy last dictation", false, None);
        let edit_words = MenuItem::new("Names and words…", true, None);
        let set_up = MenuItem::new("Set up…", true, None);
        let open_settings = MenuItem::new("Settings…", true, None);
        let open_meetings = MenuItem::new("Open Loudpaper", true, None);
        let meeting_item = MenuItem::new(START_MEETING, demo.is_none(), None);
        let saved = settings::load();
        let listen_for = CheckMenuItem::new(format!("Listen for “{}”", saved.wake_word), demo.is_none(), false, None);
        let offer_notes = CheckMenuItem::new("Offer notes for calls", demo.is_none(), saved.offer_notes, None);
        let kept = saved.keep_meeting_audio;
        let keep_audio = CheckMenuItem::new(keep_audio_text(kept), demo.is_none(), kept > 0, None);
        let quit = MenuItem::new("Quit Completely", true, None);
        let line = PredefinedMenuItem::separator;
        let menu = Menu::with_items(&[
            &meeting_item,
            &open_meetings,
            &line(),
            // the microphones go here, once they're known
            &line(),
            &copy_last,
            &listen_for,
            &offer_notes,
            &line(),
            &edit_words,
            &open_settings,
            &set_up,
            &quit,
        ])?;
        if !MEETINGS {
            menu.remove(&meeting_item)?;
            menu.remove(&offer_notes)?;
        }
        // for testing: in builds for development only
        if cfg!(debug_assertions)
            && let Some(at) = menu.items().iter().position(|item| item.id() == offer_notes.id())
        {
            menu.insert(&keep_audio, at + 1)?;
        }
        if keep.is_some() {
            menu.prepend_items(&[&MenuItem::new("Voice test: saving your recordings", false, None), &line()])?;
        }
        // on Windows a click opens the app, and a right click its menu
        let tray = TrayIconBuilder::new().with_menu(Box::new(menu.clone())).with_menu_on_left_click(!cfg!(windows));
        #[cfg(windows)]
        let tray = tray.with_tooltip("Loudpaper");
        #[cfg(windows)]
        context_menu::follow_windows();
        #[cfg(target_os = "macos")]
        let tray = tray.with_icon_templated(icon()?).build()?;
        #[cfg(not(target_os = "macos"))]
        let tray = tray.with_icon(icon()?).build()?;

        cx.spawn(async move |this, cx| {
            let mut next = TICK;
            loop {
                let due = Instant::now() + next;
                cx.background_executor().timer(next).await;
                // while the app does something else, its windows don't answer and no key is heard: in the log, so it's
                // known what was in the way
                let late = due.elapsed();
                if late >= SLOW {
                    eprintln!("slow: {} ms until its turn", late.as_millis());
                }
                let idle = this.update(cx, |app, cx| {
                    let (began, opened) = (Instant::now(), app.started.elapsed());
                    app.tick(cx);
                    if began.elapsed() >= SLOW {
                        let took = began.elapsed().as_millis();
                        eprintln!("slow: a turn took {took} ms, {:.1} s after it was opened", opened.as_secs_f32());
                    }
                    app.demo.is_none()
                        && matches!(app.window, PillWindow::Closed)
                        && !app.shortcut.as_ref().is_some_and(Shortcut::is_busy)
                });
                let Ok(idle) = idle else { return };
                next = if idle { IDLE_TICK } else { TICK };
            }
        })
        .detach();

        if demo.is_none() && saved.wake_word_on {
            cx.spawn(async move |this, cx| this.update(cx, |app, _| app.listen_for_wake_word(true))).detach();
        }
        look::follow(saved.look, cx);
        if setup {
            // once the app exists: its window belongs to it
            cx.spawn(async move |this, cx| this.update(cx, |app, cx| app.open_setup(everything, cx))).detach();
        }
        kept_audio::forget_old(kept_audio::days_kept(&saved), true);
        // a meeting the app closed during gets the summary it would have had, once none is being recorded
        let cut_short = match (demo.is_none(), meetings_window::folder()) {
            (true, Some(meetings)) => local_notes::cut_short_now(&meetings),
            _ => Vec::new(),
        };
        if demo.is_none() {
            meetings_window::ask_about_to_dos();
        }
        let unfinished = meetings_window::folder().filter(|_| demo.is_none()).and_then(|meetings| {
            let file = local_notes::to_go_on(&meetings)?;
            let notes = meetings_window::notes::parse(&std::fs::read_to_string(&file).ok()?);
            eprintln!("meeting: the app closed during one a moment ago");
            Some(Unfinished { file, title: notes.title.unwrap_or_default(), asked: false })
        });
        let copies = safety_copy::folder().filter(|_| demo.is_none());
        let cut_off = copies.as_deref().map(|folder| safety_copy::cut_off(folder, SystemTime::now()));
        let cut_off = cut_off.unwrap_or_default();
        if !cut_off.is_empty() {
            eprintln!("dictation: {} cut off when the app closed", cut_off.len());
        }
        Ok(Self {
            unfinished,
            safety_copy: copies.map(SafetyCopy::new),
            cut_off,
            cut_off_asked: None,
            cut_off_wanted: None,
            cut_off_read: None,
            cut_off_cleared: Instant::now(),
            going_on: None,
            started: Instant::now(),
            forgot_at: Instant::now(),
            events: Vec::new(),
            look_at: Instant::now(),
            reminders_at: None,
            events_read: None,
            reading_events: false,
            reminded: Vec::new(),
            reminding: None,
            fronts: Vec::new(),
            cut_short_again: demo
                .is_none()
                .then(|| (Instant::now() + local_notes::STILL_GOING + Duration::from_secs(20), cut_short.clone())),
            cut_short,
            summaries_wait: false,
            notes_for: None,
            start_reminded: false,
            just_stopped: None,
            output: saved.output.clone(),
            last_typed: None,
            session: {
                let mut session = Session::new(saved.language(), Vec::new());
                session.set_languages(saved.languages());
                session
            },
            reader: Reader::start(),
            mic: None,
            silent: None,
            pill: cx.new(|cx| Pill::new(cx)),
            window: PillWindow::Closed,
            recent: Vec::new(),
            shortcut,
            watcher: Watcher::new(),
            learned: None,
            paster: deliver::Paster::default(),
            update_item: None,
            copy_last,
            edit_words: edit_words.id().clone(),
            set_up: set_up.id().clone(),
            open_settings: open_settings.id().clone(),
            open_meetings: open_meetings.id().clone(),
            acted_on: settings::saved(),
            saved: saved.clone(),
            menu,
            microphones: Vec::new(),
            listen_for,
            wake: None,
            wake_moves: false,
            typed: 0,
            ask_how_at: None,
            send_at: None,
            wake_pill: None,
            ends_on_pause: None,
            meeting: None,
            closing: None,
            again: again::Again::default(),
            fetched: (fetched, Instant::now()),
            meeting_item,
            offer_notes,
            keep_audio,
            call_watch: (MEETINGS && demo.is_none() && saved.offer_notes).then(CallWatch::start),
            calls: Calls::default(),
            card: None,
            starting: None,
            cards_going: Vec::new(),
            card_for: OFFER_MS,
            ready: Vec::new(),
            to_dos_of: None,
            replying: None,
            own: Vec::new(),
            bar: None,
            bar_place: Default::default(),
            bars_going: Vec::new(),
            keep_going: false,
            quiet_since: 0,
            quit_by: None,
            was_free: false,
            reads: false,
            notes_call: None,
            notes_in_meet: false,
            notes_problem: None,
            pill_for_notes: false,
            notes_of: None,
            notes_reminded: false,
            wake_again_at: None,
            setup: None,
            quit: quit.id().clone(),
            demo,
            ahead: Ahead::default(),
            ended: None,
            unread: Vec::new(),
            tidying: None,
            read_in: None,
            keep,
            tray,
            counting: None,
        })
    }

    /// Starts or stops listening for the wake word, and remembers it. The menu tick shows whether it's on.
    fn listen_for_wake_word(&mut self, on: bool) {
        self.wake = None;
        if on {
            let wake_word = settings::load().wake_word;
            let apps = AppCatalog::new(deliver::installed_apps());
            match Wake::start(&models(), &wake_word, word_list::load(), apps, self.now()) {
                Ok(wake) => {
                    eprintln!("listening for {:?}", wake.wake_word());
                    self.reader.warm();
                    self.wake = Some(wake);
                }
                Err(error) => {
                    // the microphone busy, or the lid shut: tried again in a while, and still on
                    eprintln!("wake word: {error}; trying again in {} s", WAKE_AGAIN.as_secs());
                    self.wake_again_at = Some(std::time::Instant::now() + WAKE_AGAIN);
                }
            }
        } else {
            self.wake_again_at = None;
        }
        self.listen_for.set_checked(self.wake.is_some());
        let mut saved = settings::load();
        self.listen_for.set_text(format!("Listen for “{}”", saved.wake_word));
        // what they chose, not whether it could start this time
        if saved.wake_word_on != on {
            saved.wake_word_on = on;
            if let Err(error) = settings::save(&saved) {
                eprintln!("settings: {error}");
            }
        }
    }

    /// Starts taking meeting notes, or stops and opens them once the last sentences are in.
    fn toggle_meeting(&mut self) {
        if self.closing.is_some() {
            return;
        }
        if let Some(mut meeting) = self.meeting.take() {
            self.notes_of = None;
            self.notes_reminded = false;
            let length = meeting.elapsed(self.now());
            eprintln!("meeting: stopped after {} s", length / 1_000);
            for (take, samples) in meeting.finish() {
                let spoken = meeting.spoken(take);
                self.reader.read_meeting(
                    take,
                    samples,
                    all_hints(self.session.words()),
                    self.session.reading(),
                    spoken,
                );
            }
            self.meeting_item.set_text(FINISHING_MEETING);
            self.meeting_item.set_enabled(false);
            // a try of the app isn't one of the meetings to check
            let pretend = std::env::var_os("LOUDPAPER_PRETEND_CALL").is_some();
            let kept = match meeting.keeps_audio() {
                // to listen to again: any real meeting
                Some(true) => !pretend,
                Some(false) => length >= kept_audio::LEAST_MS && !pretend,
                None => true,
            };
            if !kept {
                meeting.end_audio(false);
            }
            self.just_stopped = Some(meeting.file().to_path_buf());
            self.closing = Some((meeting, Instant::now()));
            return;
        }
        self.start_notes(None);
    }

    /// Starts taking meeting notes: new ones, or going on with those in this file.
    fn start_notes(&mut self, go_on: Option<&Path>) {
        let Some(folder) = meetings_window::folder() else { return };
        // before any speech model is in, there'd be no words in the notes
        if self.demo.is_none() && !fetch::can_read_some(self.session.reading()) {
            eprintln!("meeting: not started: no speech model for it yet");
            self.notes_problem = Some(Problem::ModelMissing);
            return;
        }
        let begun = match go_on {
            Some(file) => Meeting::go_on(&models(), file, self.now()),
            None => Meeting::start(&models(), &folder, free_title(&folder), self.now()),
        };
        match begun {
            Ok(mut meeting) => {
                eprintln!("meeting: notes in {}", app_log::file_name(meeting.file()));
                // named as the calendar has it: the one they chose to join, or the one going on
                let now = calendar::now();
                let chosen = self.notes_for.take().filter(|event| event.is_near(now));
                let going_on = || calendar::taking_notes_in(&self.events, now, self.calls.going_on());
                self.notes_in_meet = false;
                if go_on.is_some() {
                    eprintln!("meeting: gone on with, {} s in", meeting.length(self.now()) / 1_000);
                } else if let Some(event) = chosen.as_ref().or_else(going_on) {
                    eprintln!("meeting: named after its calendar event");
                    self.reminded.push((event.title.clone(), event.start));
                    let link = event.link.as_deref();
                    self.notes_in_meet = link.is_some_and(|link| link.contains("//meet.google.com/"));
                    meeting.name(&event.title);
                    meeting.invite(&event.people);
                }
                let saved = settings::load();
                if cfg!(debug_assertions) && saved.keep_meeting_audio > 0 {
                    meeting.keep_audio(false);
                } else if saved.meeting_audio_days.is_some_and(|days| days > 0) {
                    meeting.keep_audio(true);
                }
                self.reader.warm();
                self.meeting_item.set_text(STOP_MEETING);
                self.meeting = Some(meeting);
                self.notes_call = None;
                self.keep_going = false;
                self.quiet_since = self.now();
                // also without offers: whose call it is tells whose window has the names
                self.call_watch.get_or_insert_with(CallWatch::start);
            }
            Err(NotStarted::Microphone(problem)) => {
                eprintln!("meeting: not started: {problem:?}");
                self.notes_problem = Some(problem);
            }
            Err(NotStarted::Other(error)) => eprintln!("meeting: not started: {error}"),
        }
    }

    /// Changes a setting. What follows from it, `tend_settings` does.
    fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut saved = settings::load();
        change(&mut saved);
        if let Err(error) = settings::save(&saved) {
            eprintln!("settings: {error}");
        }
    }

    /// Does what the settings say, once they've been changed: on the Settings page, in the menu or on the pill.
    fn tend_settings(&mut self, cx: &mut Context<Self>) {
        if self.look_at.elapsed() >= LOOK_EVERY {
            self.look_at = Instant::now();
            look::follow(self.saved.look, cx);
            motion::look();
        }
        let saves = settings::saved();
        if self.acted_on == saves || self.demo.is_some() {
            return;
        }
        self.acted_on = saves;
        // maybe other languages
        self.reads = false;
        let now = settings::load();
        let before = std::mem::replace(&mut self.saved, now.clone());
        look::follow(now.look, cx);
        let renamed = self.wake.as_ref().is_some_and(|wake| wake.wake_word() != now.wake_word);
        if now.wake_word_on != self.wake.is_some() || renamed {
            self.listen_for_wake_word(now.wake_word_on);
        }
        self.listen_for.set_text(format!("Listen for “{}”", now.wake_word));
        // on another microphone once the dictation is over
        self.wake_moves |= now.microphone != before.microphone;
        self.session.set_languages(now.languages());
        // the helper loads the other one
        if now.english != before.english {
            self.reader.reload();
        }
        self.output = now.output.clone();
        shortcut::use_key(now.talk_key);

        self.offer_notes.set_checked(now.offer_notes);
        if MEETINGS && now.offer_notes && self.call_watch.is_none() {
            self.call_watch = Some(CallWatch::start());
        }
        if !now.stop_with_call
            && let Some((_, about @ About::Ending(_), _)) = &self.card
        {
            let about = *about;
            self.close_card(&about, cx);
        }
        let left = now.keep_meeting_audio;
        self.keep_audio.set_checked(left > 0);
        self.keep_audio.set_text(keep_audio_text(left));
        let days = now.meeting_audio_days;
        let stops = |small| match small {
            false => left == 0 && before.keep_meeting_audio > 0,
            true => days == Some(0) && before.meeting_audio_days.is_some_and(|days| days > 0),
        };
        // turned off: nor of one going on now
        for meeting in self.meeting.iter_mut().chain(self.closing.iter_mut().map(|(meeting, _)| meeting)) {
            if meeting.keeps_audio().is_some_and(stops) {
                meeting.end_audio(false);
            }
        }
        if days != before.meeting_audio_days {
            kept_audio::forget_old(kept_audio::days_kept(&now), false);
        }
        self.list_microphones();
    }

    /// The microphones plugged in now, in the menu, the one in use ticked.
    fn list_microphones(&mut self) {
        let chosen = self.saved.microphone.clone();
        let plugged_in = mic::all();
        let used = chosen
            .filter(|name| plugged_in.iter().any(|m| m.name == *name))
            .or_else(|| mic::the_default().map(|m| m.name));
        for (item, name) in &self.microphones {
            item.set_checked(used.as_ref() == Some(name));
        }
        if self.microphones.iter().map(|(_, name)| name).eq(plugged_in.iter().map(|m| &m.name)) {
            return;
        }
        for (item, _) in self.microphones.drain(..) {
            let _ = self.menu.remove(&item);
        }
        // after "Open Loudpaper" and the line under it
        let Some(from) = self.menu.items().iter().position(|item| *item.id() == self.open_meetings) else { return };
        for (n, microphone) in plugged_in.into_iter().enumerate() {
            let item = CheckMenuItem::new(microphone.label(), true, used.as_ref() == Some(&microphone.name), None);
            match self.menu.insert(&item, from + 2 + n) {
                Ok(()) => self.microphones.push((item, microphone.name)),
                Err(error) => eprintln!("menu: {error}"),
            }
        }
    }

    /// Offers to take notes when a call begins, and ends them when it's over, after asking.
    fn tend_calls(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        let offers = self.saved.offer_notes;
        for using in self.call_watch.as_ref().map(CallWatch::looks).unwrap_or_default() {
            let asking = self.starting.is_some() || self.card.is_some();
            let notes = if self.meeting.is_some() {
                Notes::On
            } else if self.closing.is_some() || asking || self.setup.is_some() || !offers {
                Notes::Busy
            } else {
                Notes::Off
            };
            if let Some(meeting) = &mut self.meeting {
                for one in using.iter().filter(|one| one.microphone && self.calls.going_on() == Some(one.app)) {
                    meeting.call_has_mic(one.app, now);
                }
            }
            for event in self.calls.look(now, &using, notes) {
                eprintln!("calls: {event:?}");
                let notes_end = |this: &Self, app| {
                    this.notes_of == Some(app) && this.meeting.is_some() && this.saved.stop_with_call
                };
                match event {
                    // the call they were in as the app closed, most likely
                    Event::Offer(app) if self.unfinished.is_some() => self.ask_to_go_on(Some(app), cx),
                    Event::Offer(app) => {
                        let card = Card::offer(app);
                        self.show_card(card, About::Call(app), OFFER_MS, cx);
                    }
                    Event::Ending(app) if notes_end(self, app) => {
                        let card = Card::ending(stopping_in(ASKED_MS));
                        self.show_card(card, About::Ending(app), ASKED_MS, cx);
                    }
                    Event::Ending(_) => {}
                    Event::Back(app) => {
                        self.close_card(&About::Ending(app), cx);
                        if self.notes_of == Some(app) {
                            self.keep_going = false;
                        }
                    }
                    Event::Over(app) => {
                        self.close_card(&About::Call(app), cx);
                        self.close_card(&About::Ending(app), cx);
                        // if they keep going, the next call there asks again
                        if notes_end(self, app) && !std::mem::take(&mut self.keep_going) {
                            self.toggle_meeting();
                        }
                    }
                }
            }
        }
        if let (Some(meeting), Some(app)) = (&mut self.meeting, self.calls.going_on()) {
            meeting.names_from(app, now);
            // started from the menu or by voice during a call: these end with it too, or they'd go on hearing the room
            let within = if self.notes_reminded { REMINDED_CALL_WITHIN_MS } else { CALL_WAS_ON_MS };
            // or started long before it, once it's surely a call
            let surely = self.calls.surely_going_on() == Some(app);
            if self.notes_of.is_none() && (meeting.elapsed(now) < within || surely) {
                meeting.is_in(app, self.notes_in_meet);
                self.notes_of = Some(app);
                self.notes_call = Some(app.call());
            }
        }
        // turned off, and no notes left to end
        if !offers && self.meeting.is_none() && self.call_watch.take().is_some() {
            self.calls = Calls::default();
            if let Some((_, about @ About::Call(_), _)) = &self.card {
                let about = *about;
                self.close_card(&about, cx);
            }
        }
    }

    /// Notes the app closed during, as when the Mac restarted: it asks whether to go on with them, as it opens and when
    /// a call begins. If not, or not in a while, they get the summary they'd have had.
    fn tend_unfinished(&mut self, cx: &mut Context<Self>) {
        let Some(unfinished) = &self.unfinished else { return };
        let asking = matches!(self.card, Some((_, About::GoOn(_), _)));
        // others were begun, or these from their page
        if self.meeting.is_some() || (self.now() >= GO_ON_MS && !asking) || !unfinished.file.exists() {
            return self.leave_unfinished();
        }
        if !unfinished.asked && self.card.is_none() && self.starting.is_none() && self.setup.is_none() {
            self.ask_to_go_on(None, cx);
        }
    }

    /// A dictation the app closed during: it asks whether to finish it, and its words go on the clipboard, as the app they
    /// were for may not be in front any more. Left unanswered, it's asked again the next time the app opens, for a day.
    fn tend_cut_off(&mut self, cx: &mut Context<Self>) {
        let quiet = self.session.current_take().is_none() && self.tidying.is_none() && self.meeting.is_none();
        if let Some((_, cut_off, read)) = self.cut_off_read.take_if(|(take, ..)| !self.session.waits(*take))
            && read
        {
            safety_copy::delete(&cut_off.path);
        }
        if let Some(wanted) = self.cut_off_wanted.take_if(|_| quiet && self.cut_off_read.is_none()) {
            match wanted.samples() {
                Ok(samples) => {
                    eprintln!("dictation: finishing one cut off, {} s", wanted.seconds);
                    self.reader.warm();
                    self.session.set_words(word_list::load());
                    let effects = self.session.recover(samples);
                    if let Some(take) = self.session.current_take() {
                        self.cut_off_read = Some((take, wanted, false));
                    }
                    self.run(effects, cx);
                }
                Err(error) => eprintln!("dictation: the one cut off can't be read: {error}"),
            }
        }
        // the app runs for weeks: a day is over long before it's opened again
        if self.cut_off_cleared.elapsed() >= CUT_OFF_CLEARED_EVERY && self.safety_copy.is_some() {
            self.cut_off_cleared = Instant::now();
            if let Some(folder) = safety_copy::folder() {
                safety_copy::cut_off(&folder, SystemTime::now());
            }
        }
        let busy = self.card.is_some() || self.starting.is_some() || self.setup.is_some() || self.unfinished.is_some();
        if quiet && !busy && !self.cut_off.is_empty() {
            let cut_off = self.cut_off.remove(0);
            let card = Card::cut_off(&cut_off.length());
            self.cut_off_asked = Some(cut_off);
            self.show_card(card, About::CutOff, CUT_OFF_ASKED_MS, cx);
        }
    }

    fn ask_to_go_on(&mut self, call: Option<CallApp>, cx: &mut Context<Self>) {
        let Some(unfinished) = &mut self.unfinished else { return };
        unfinished.asked = true;
        let card = Card::go_on(unfinished.title.clone().into());
        self.show_card(card, About::GoOn(call), GO_ON_ASKED_MS, cx);
    }

    fn leave_unfinished(&mut self) {
        if let Some(unfinished) = self.unfinished.take()
            && !meeting::recording(&unfinished.file)
            && unfinished.file.exists()
        {
            self.cut_short.push(unfinished.file);
        }
    }

    /// Asks whether the meeting is over once nobody has talked for a long while: a call Loudpaper can't see, as in Zoom,
    /// ends without it knowing, and its notes would go on hearing the room.
    fn tend_quiet(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        if self.meeting.is_none() || self.card.is_some() || now.saturating_sub(self.quiet_since) < QUIET_MS {
            return;
        }
        self.quiet_since = now;
        eprintln!("meeting: nobody has talked for {} min", QUIET_MS / 60_000);
        let card = Card::quiet(format!("{} quiet minutes", QUIET_MS / 60_000).into());
        self.show_card(card, About::Quiet, QUIET_ASKED_MS, cx);
    }

    /// Quits when they chose to, and not before a meeting's notes are safe: it asks while they're being taken.
    fn tend_quitting(&mut self, cx: &mut Context<Self>) {
        let busy = self.closing.is_some() || local_notes::is_writing_any();
        // the words of the last dictation, not typed yet
        let reading = self.session.current_take().is_some() && !self.session.is_listening();
        if quitting::completely_asked() {
            if self.meeting.is_some() {
                self.show_card(Card::quitting(), About::Quitting, QUIT_ASKED_MS, cx);
            } else if busy && self.quit_by.is_none() {
                self.quit_once_written(cx);
            } else if reading && self.quit_by.is_none() {
                self.quit_by = Some(self.now() + READ_WITHIN_MS);
            } else {
                // nothing to wait for, or asked twice
                self.quit_by = Some(self.now());
            }
        }
        let Some(by) = self.quit_by else { return };
        if self.now() >= by || (self.meeting.is_none() && !busy && !reading) {
            quitting::open_again();
            cx.quit();
        }
    }

    fn quit_once_written(&mut self, cx: &mut Context<Self>) {
        self.quit_by = Some(self.now() + QUIT_WITHIN_MS);
        self.show_card(Card::finishing(), About::Finishing, QUIT_WITHIN_MS, cx);
    }

    /// With no speech model yet nothing said could be read, so it doesn't listen and says why. Looked up only until
    /// there's one.
    fn lacks_model(&mut self, cx: &mut Context<Self>) -> bool {
        self.reads = self.reads || self.demo.is_some() || fetch::can_read_some(self.session.reading());
        if self.reads {
            return false;
        }
        eprintln!("dictation: not started: no speech model for it yet");
        let view = View::Error(Problem::ModelMissing);
        self.show(view, cx);
        self.wake_pill = Some((view, self.now() + NO_MODEL_MS));
        true
    }

    /// Does what was clicked on the box about a call, and takes it away when its time is up.
    fn tend_card(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        self.cards_going.retain(|window| {
            let tended = window.update(cx, |card, window, cx| {
                card.tend(window, cx);
                if card.is_gone() {
                    window.remove_window();
                }
                !card.is_gone()
            });
            tended.unwrap_or(false)
        });
        if self.cards_going.is_empty() && std::mem::take(&mut self.start_reminded) && self.meeting.is_none() {
            self.toggle_meeting();
            self.notes_reminded = self.meeting.is_some();
        }
        if self.cards_going.is_empty()
            && let Some(app) = self.starting.take()
            // unless started from the menu meanwhile
            && self.meeting.is_none()
        {
            self.toggle_meeting();
            if let Some(meeting) = &mut self.meeting {
                meeting.is_in(app, self.notes_in_meet);
                self.notes_of = Some(app);
                self.notes_call = Some(app.call());
            }
        }
        if self.cards_going.is_empty()
            && let Some((file, app)) = self.going_on.take()
            && self.meeting.is_none()
        {
            self.start_notes(Some(&file));
            if let Some(meeting) = &mut self.meeting {
                if let Some(app) = app {
                    meeting.is_in(app, self.notes_in_meet);
                }
                self.notes_of = app;
                self.notes_call = app.map(CallApp::call);
            } else {
                // the microphone couldn't be opened: they get their summary after all
                self.cut_short.push(file);
            }
        }
        let Some((Window { view, handle }, about, until)) = &self.card else { return };
        let (about, until) = (*about, *until);
        let Some(window) = handle else { return };
        let Ok(answer) = window.update(cx, |card, window, cx| card.tend(window, cx)) else {
            self.card = None;
            return;
        };
        let left = until.saturating_sub(now) as f32 / self.card_for as f32;
        view.update(cx, |card, cx| card.count_down(left, cx));
        let gone = match about {
            // until the call is over, which stops the notes
            About::Ending(_) => {
                view.update(cx, |card, cx| card.say(stopping_in(until.saturating_sub(now)), cx));
                self.meeting.is_none()
            }
            // started from the menu meanwhile
            About::Call(_) | About::GoOn(_) => now >= until || self.meeting.is_some(),
            About::Quiet | About::Quitting => now >= until || self.meeting.is_none(),
            About::Finishing | About::CutOff => now >= until,
            // the same is asked in the meeting's notes
            About::ToDos => now >= until || self.meeting.is_some(),
            // by the calendar's clock too: the app's stands still while the Mac sleeps
            About::Coming(start) => now >= until || self.meeting.is_some() || calendar::now() >= start + REMIND_LATE,
        };
        if answer.is_none() && !gone {
            return;
        }
        self.close_card(&about, cx);
        if answer != Some(true) {
            if let (Some(false), About::CutOff) = (answer, about)
                && let Some(cut_off) = self.cut_off_asked.take()
            {
                safety_copy::delete(&cut_off.path);
            }
            if let (Some(false), About::Ending(_)) = (answer, about) {
                self.keep_going = true;
            }
            if let (Some(false), About::GoOn(call)) = (answer, about) {
                self.leave_unfinished();
                // a new call, then
                if let Some(app) = call {
                    self.show_card(Card::offer(app), About::Call(app), OFFER_MS, cx);
                }
            }
            return;
        }
        match about {
            About::Call(app) => self.starting = Some(app),
            About::GoOn(call) => self.going_on = self.unfinished.take().map(|unfinished| (unfinished.file, call)),
            About::Coming(_) => {
                self.notes_for = self.reminding.take();
                let link = self.notes_for.as_ref().and_then(|event| event.link.clone());
                if let Some(Err(error)) = link.map(|link| calendar::join(&link)) {
                    eprintln!("calendar: couldn't open the call: {error}");
                }
                self.start_reminded = true;
            }
            About::Ending(_) | About::Quiet if self.meeting.is_some() => self.toggle_meeting(),
            About::Ending(_) | About::Quiet => {}
            About::Quitting => {
                if self.meeting.is_some() {
                    self.toggle_meeting();
                }
                self.quit_once_written(cx);
            }
            About::Finishing => self.quit_by = Some(now),
            About::CutOff => self.cut_off_wanted = self.cut_off_asked.take(),
            About::ToDos => {
                if let Some(file) = self.to_dos_of.take().filter(|file| file.exists()) {
                    meetings_window::open_meeting(file, cx);
                }
            }
        }
    }

    /// Says that a summary is ready when it has to-dos for them, once nothing else is being asked and no meeting is on.
    fn tend_ready(&mut self, cx: &mut Context<Self>) {
        self.ready.extend(local_notes::ready());
        let busy = self.meeting.is_some() || self.closing.is_some() || self.starting.is_some();
        if self.ready.is_empty() || busy || self.card.is_some() || self.quit_by.is_some() {
            return;
        }
        let file = self.ready.remove(0);
        meetings_window::listen_for_done(&file);
        // one they're looking at asks by itself
        if meetings_window::shows(&file, cx) {
            return;
        }
        if let Some((title, many)) = meetings_window::to_dos_in(&file) {
            self.to_dos_of = Some(file);
            self.show_card(Card::to_dos(&title, many), About::ToDos, TO_DOS_MS, cx);
        }
    }

    /// Reads the calendar now and then, and just before a meeting with a call to join, offers to join it and take
    /// notes, as many minutes before as they chose.
    fn tend_reminders(&mut self, cx: &mut Context<Self>) {
        let before = self.saved.remind_before;
        if before == 0 && !self.saved.count_down || self.demo.is_some() {
            self.count_down_to(None);
            return;
        }
        // meetings start on the minute: a look a second is plenty
        if self.reminders_at.is_some_and(|at| at.elapsed() < REMINDERS_EVERY) {
            return;
        }
        self.reminders_at = Some(Instant::now());
        if !self.reading_events && self.events_read.is_none_or(|at| at.elapsed() >= READ_CALENDAR_EVERY) {
            self.events_read = Some(Instant::now());
            // looking never asks
            if calendar::permission() != Permission::Allowed {
                self.events.clear();
                self.count_down_to(None);
                return;
            }
            self.reading_events = true;
            let reading = cx.background_executor().spawn(async { calendar::read() });
            cx.spawn(async move |this, cx| {
                let events = reading.await;
                let _ = this.update(cx, |app, _| {
                    app.reading_events = false;
                    app.events = events;
                });
            })
            .detach();
        }
        let now = calendar::now();
        let next = counting_down(&self.events, now).filter(|_| self.saved.count_down);
        // begun, with notes being taken: they're in it
        let next = next.filter(|(event, _)| event.start > now || self.meeting.is_none());
        self.count_down_to(next.map(|(event, says)| (event.clone(), says)));
        if before == 0 {
            return;
        }
        let Some(event) = to_remind(&self.events, now, i64::from(before), &self.reminded).cloned() else { return };
        // in a moment, after what's being asked now
        if self.card.is_some() || self.starting.is_some() || self.setup.is_some() {
            return;
        }
        // notes of another are being taken: it's said once they're over, if it isn't too late
        if self.meeting.is_some() || self.closing.is_some() {
            return;
        }
        self.reminded.push((event.title.clone(), event.start));
        eprintln!("calendar: offering to join a meeting {} min from now", event.start - now);
        let (start, end) = (When::from_minutes(event.start), When::from_minutes(event.end));
        let card = Card::coming(event.title.clone().into(), start.clock_until(end).into());
        let stays = (event.start + REMIND_LATE - now).max(1) as Millis * 60_000;
        self.show_card(card, About::Coming(event.start), stays, cx);
        self.reminding = Some(event);
    }

    /// Says beside the menu bar icon how long it is until this one. Its title is only in the menu, where a shared
    /// screen doesn't show it.
    fn count_down_to(&mut self, next: Option<(calendar::Event, String)>) {
        let same = match (&self.counting, &next) {
            (None, None) => true,
            (Some((event, says, _)), Some((next, words))) => event == next && says == words,
            _ => false,
        };
        if same {
            return;
        }
        if let Some((_, _, item)) = self.counting.take() {
            let _ = self.menu.remove(&item);
        }
        self.tray.set_title(next.as_ref().map(|(_, says)| says));
        let Some((event, says)) = next else { return };
        let mut title: String = event.title.chars().take(40).collect();
        if title.len() < event.title.len() {
            title.push('…');
        }
        let does = if event.link.is_some() { "Join" } else { "Take notes of" };
        // "&" marks a key in a menu
        let item = MenuItem::new(format!("{does} “{title}”, {says}").replace('&', "&&"), true, None);
        if let Err(error) = self.menu.insert(&item, 0) {
            eprintln!("menu: {error}");
        }
        self.counting = Some((event, says, item));
    }

    /// Into the call, with notes of it named after it, unless others are being taken.
    fn join_counted(&mut self, cx: &mut Context<Self>) {
        let Some((event, ..)) = &self.counting else { return };
        let event = event.clone();
        if let Some(Err(error)) = event.link.as_ref().map(|link| calendar::join(link)) {
            eprintln!("calendar: couldn't open the call: {error}");
        }
        // joined already: no box to ask it again
        if let Some((_, about @ About::Coming(_), _)) = &self.card {
            let about = *about;
            self.close_card(&about, cx);
        }
        self.reminded.push((event.title.clone(), event.start));
        if self.meeting.is_none() {
            self.notes_for = Some(event);
            self.start_reminded = true;
        }
    }

    /// Puts up a box about a call for this long, in place of any other.
    fn show_card(&mut self, card: Card, about: About, stays: Millis, cx: &mut Context<Self>) {
        if let Some((_, before, _)) = &self.card {
            let before = *before;
            self.close_card(&before, cx);
        }
        let view = cx.new(|_| card);
        let Some(opening) = card::open(view.clone(), cx) else { return };
        self.card = Some((Window { view: view.clone(), handle: None }, about, self.now() + stays));
        self.card_for = stays;
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            if let Ok(window) = &opened
                && let Ok(float) = window.update(cx, |_, window, _| overlay::float(window))
            {
                float();
            }
            this.update(cx, |app, cx| match (opened, &mut app.card) {
                (Ok(window), Some((shown, ..))) if shown.view == view => shown.handle = Some(window),
                // gone before it was there
                (Ok(window), _) => drop(window.update(cx, |_, window, _| window.remove_window())),
                (Err(error), _) => {
                    eprintln!("card: {error}");
                    app.card = None;
                }
            })
        })
        .detach();
    }

    /// Takes the box away, if it's still about this.
    fn close_card(&mut self, about: &About, cx: &mut Context<Self>) {
        if let Some((Window { handle: Some(window), .. }, ..)) = self.card.take_if(|(_, shown, _)| shown == about) {
            let _ = window.update(cx, |card, _, cx| card.go(cx));
            self.cards_going.push(window);
        }
    }

    /// The bar at the edge of the screen: there from when a meeting starts until its last sentences are in.
    fn tend_bar(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        let closing = self.closing.as_ref().map(|(meeting, _)| meeting);
        let current = self.meeting.as_ref().or(closing).map(|meeting| {
            let how = meeting_bar::Now {
                doing: if self.meeting.is_some() { Doing::Listening } else { Doing::Finishing },
                elapsed: meeting.length(now),
                keeps_audio: meeting.keeps_audio(),
                silent: meeting.is_silent(),
                microphone: meeting.microphone().cloned(),
                call: self.notes_call,
                covered: meeting.names_covered(),
                others: meeting.others(),
            };
            (meeting.file().to_path_buf(), how)
        });
        let level = self.meeting.as_mut().map_or(0., Meeting::take_loudness);
        meetings_window::tell(current.as_ref().map(|(file, how)| (file.as_path(), how)), level);
        // no meeting, and no bar left over: nothing to look up the screen for, which is most of the day
        if current.is_none() && self.bar.is_none() && self.bars_going.is_empty() {
            return;
        }
        let strip = meeting_bar::strip(cx).filter(|_| self.saved.show_bar);
        // done, another meeting, or another screen
        if let Some((Window { view, handle }, at)) = &self.bar
            && (current.as_ref().is_none_or(|(file, _)| file != view.read(cx).file()) || strip != Some(*at))
            // one still opening is closed once it's there
            && let Some(window) = *handle
        {
            self.bar_place = view.read(cx).place();
            self.bar = None;
            let _ = window.update(cx, |bar, _, cx| bar.go(cx));
            self.bars_going.push(window);
        }
        self.bars_going.retain(|window| {
            let tended = window.update(cx, |bar, window, cx| {
                bar.tend(window, cx);
                if bar.is_gone() {
                    window.remove_window();
                }
                !bar.is_gone()
            });
            tended.unwrap_or(false)
        });
        let Some((file, how)) = current else { return };
        let asked = match &self.bar {
            Some((Window { view, handle: Some(window) }, _)) => {
                view.update(cx, |bar, cx| bar.tell(how, level, cx));
                window.update(cx, |bar, window, cx| bar.tend(window, cx)).unwrap_or_default()
            }
            Some(_) => return,
            None => {
                if let Some(strip) = strip {
                    self.open_bar(file, how, strip, cx);
                }
                return;
            }
        };
        for ask in asked {
            match ask {
                meeting_bar::Ask::Stop if self.meeting.is_some() => self.toggle_meeting(),
                meeting_bar::Ask::Stop => {}
                meeting_bar::Ask::Use(name) => self.choose_microphone(Some(name), cx),
            }
        }
    }

    fn open_bar(
        &mut self,
        file: PathBuf,
        how: meeting_bar::Now,
        strip: gpui::Bounds<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let (place, height) = (self.bar_place, strip.size.height.into());
        let view = cx.new(|cx| MeetingBar::new(file, place, height, how, cx));
        let opening = meeting_bar::open(view.clone(), strip, cx);
        self.bar = Some((Window { view: view.clone(), handle: None }, strip));
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            if let Ok(window) = &opened
                && let Ok(float) = window.update(cx, |_, window, _| overlay::float(window))
            {
                float();
            }
            this.update(cx, |app, cx| match (opened, &mut app.bar) {
                (Ok(window), Some((shown, _))) if shown.view == view => shown.handle = Some(window),
                (Ok(window), _) => drop(window.update(cx, |_, window, _| window.remove_window())),
                // kept, so it isn't tried again at every tick
                (Err(error), _) => eprintln!("meeting bar: {error}"),
            })
        })
        .detach();
    }

    /// Says on the pill what's wrong with the microphone for the notes.
    fn tend_notes_problem(&mut self, cx: &mut Context<Self>) {
        if self.meeting.as_mut().is_some_and(Meeting::sound_stopped) {
            self.notes_problem = Some(Problem::DiskFull);
        }
        let mut meetings = self.meeting.iter_mut().chain(self.closing.iter_mut().map(|(meeting, _)| meeting));
        if meetings.any(Meeting::saving_stopped) {
            self.notes_problem = Some(Problem::NotesNotSaved);
        }
        if self.session.is_listening() {
            return;
        }
        if let Some(problem) = self.notes_problem.take() {
            let view = View::Error(problem);
            self.show(view, cx);
            self.wake_pill = Some((view, self.now() + PASTED_MS * 2));
            self.pill_for_notes = true;
        }
        if self.wake_pill.is_none() {
            self.pill_for_notes = false;
        }
    }

    /// Opens the setup window, or brings it forward. `everything` shows steps already done, as from the menu.
    fn open_setup(&mut self, everything: bool, cx: &mut Context<Self>) {
        if let Some(Setup { window: Some(window), .. }) = &self.setup {
            cx.activate(true);
            let _ = window.update(cx, |_, window, _| window.activate_window());
            return;
        }
        if self.setup.is_some() {
            return;
        }
        let onboarding = cx.new(|cx| Onboarding::new(everything, cx));
        let opening = onboarding::open(onboarding.clone(), cx);
        self.setup = Some(Setup { onboarding, window: None, looked_at: Instant::now() });
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            if let Ok(window) = &opened
                && let Ok(dress) = window.update(cx, |_, window, _| overlay::dress(window, look::is_dark()))
            {
                dress();
            }
            this.update(cx, |app, cx| match (opened, &mut app.setup) {
                (Ok(window), Some(setup)) => setup.window = Some(window),
                (Err(error), _) => {
                    eprintln!("setup: {error}");
                    app.setup = None;
                    onboarding::closed(cx);
                }
                _ => {}
            })
        })
        .detach();
    }

    /// Keeps the setup window up to date, and closes it when finished or forgets it when closed.
    fn tend_setup(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.setup else { return };
        let Some(window) = setup.window else { return };
        if setup.onboarding.read(cx).is_finished() {
            let checks = onboarding::checks();
            let mut done = settings::load();
            done.setup_done = true;
            done.without.microphone = checks.microphone != Permission::Allowed;
            done.without.pasting = !checks.pasting;
            if let Err(error) = settings::save(&done) {
                eprintln!("settings: {error}");
            }
            let _ = window.update(cx, |_, window, _| window.remove_window());
            self.setup = None;
            // where everything is from now on, and how far the models are
            meetings_window::open(cx);
            onboarding::closed(cx);
            return;
        }
        // closed with the red button
        if onboarding::asked_to_close() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        if window.update(cx, |_, _, _| ()).is_err() {
            self.setup = None;
            onboarding::closed(cx);
            return;
        }
        let in_front = window.update(cx, |_, window, _| window.is_window_active()).unwrap_or_default();
        setup.onboarding.update(cx, |onboarding, cx| onboarding.look_at_keys(in_front, cx));
        if setup.looked_at.elapsed() >= SETUP_LOOK {
            setup.looked_at = Instant::now();
            setup.onboarding.update(cx, |onboarding, cx| onboarding.refresh(cx));
        }
    }

    /// The setup window's try-it step, in front: dictations show there instead of being pasted.
    fn setup_takes_text(&self, cx: &mut Context<Self>) -> Option<Entity<Onboarding>> {
        let setup = self.setup.as_ref()?;
        let active = setup.window?.update(cx, |_, window, _| window.is_window_active()).ok()?;
        (active && setup.onboarding.read(cx).wants_text()).then(|| setup.onboarding.clone())
    }

    /// The setup window's step for choosing the key is in front: pressing it only shows that it's heard.
    fn setup_tries_key(&self, cx: &mut Context<Self>) -> bool {
        let Some(setup) = &self.setup else { return false };
        let active = setup.window.and_then(|w| w.update(cx, |_, window, _| window.is_window_active()).ok());
        if active != Some(true) || !setup.onboarding.read(cx).tries_key() {
            return false;
        }
        setup.onboarding.update(cx, |onboarding, cx| onboarding.key_heard(cx));
        true
    }

    /// Has the models in memory before the first dictation, where loading them takes long enough to wait for.
    fn ready_ahead(&self) {
        if !cfg!(target_os = "macos") && fetch::can_read_some(self.session.reading()) {
            self.reader.warm();
        }
    }

    /// Fetches what the settings want now (a language just chosen, summaries said yes to), and has models fetched
    /// since found: the speech helper starts afresh, and the wake word listens at once.
    fn fetch_wanted(&mut self) {
        self.fetched.1 = Instant::now();
        let Some(fetcher) = fetch::fetcher() else { return };
        let saved = settings::load();
        // not before setup has asked: nothing downloads that nobody chose
        if saved.may_fetch() {
            let wanted = fetch::wanted(&saved);
            fetcher.only(&wanted);
            wanted.into_iter().for_each(|pack| fetcher.want(pack));
        }
        let new: Vec<fetch::Pack> = fetch::ALL
            .into_iter()
            .filter(|pack| !self.fetched.0.contains(pack) && fetch::ready(fetcher.root(), *pack))
            .collect();
        if new.is_empty() {
            return;
        }
        eprintln!("fetch: {} ready to use", new.iter().map(|pack| pack.name()).collect::<Vec<_>>().join(", "));
        self.reader.reload();
        self.ready_ahead();
        self.summaries_wait |= new.contains(&fetch::Pack::Summaries);
        if new.contains(&fetch::Pack::English) && saved.wake_word_on && self.wake.is_none() {
            self.wake_again_at = Some(Instant::now());
        }
        self.fetched.0.extend(new);
    }

    /// Looks for a newer Loudpaper when it's time to, and says in the menu when there is one.
    fn tend_updates(&mut self) {
        if self.demo.is_some() {
            return;
        }
        // not during notes: a download could be heard in a call
        updates::tend(
            !settings::is_test_copy() && self.saved.setup_done && self.saved.look_for_updates && self.meeting.is_none(),
        );
        let (text, on) = match updates::news() {
            News::New(version) => (format!("Get Loudpaper {version}…"), true),
            News::Getting(version) => (format!("Downloading Loudpaper {version}…"), false),
            News::Ready(version) => (format!("Restart to update to {version}"), true),
            _ => return,
        };
        match &self.update_item {
            Some(item) => {
                if item.text() != text {
                    item.set_text(text);
                    item.set_enabled(on);
                }
            }
            // one coming by itself is said once it's here
            None if !on => {}
            None => {
                let item = MenuItem::new(text, true, None);
                match self.menu.prepend_items(&[&item, &PredefinedMenuItem::separator()]) {
                    Ok(()) => self.update_item = Some(item),
                    Err(error) => eprintln!("updates: not in the menu: {error}"),
                }
            }
        }
    }

    fn now(&self) -> Millis {
        self.started.elapsed().as_millis() as Millis
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let mut since = Instant::now();
        let mut lap = |part: &str| {
            if since.elapsed() >= SLOW {
                eprintln!("slow: {part} took {} ms", since.elapsed().as_millis());
            }
            since = Instant::now();
        };
        if self.fetched.1.elapsed() >= FETCH_LOOK {
            self.fetch_wanted();
            self.tend_updates();
        }
        lap("downloads and updates");
        if self.forgot_at.elapsed() >= FORGET_EVERY {
            self.forgot_at = Instant::now();
            kept_audio::forget_old(kept_audio::days_kept(&self.saved), false);
        }
        lap("old sound");
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.quit {
                quitting::completely();
            } else if event.id == *self.listen_for.id() {
                // the menu has already ticked or unticked it
                self.listen_for_wake_word(self.listen_for.is_checked());
            } else if event.id == *self.offer_notes.id() {
                let on = self.offer_notes.is_checked();
                self.change(|s| s.offer_notes = on);
            } else if event.id == *self.keep_audio.id() {
                let count = if self.keep_audio.is_checked() { kept_audio::MEETINGS } else { 0 };
                self.change(|s| s.keep_meeting_audio = count);
            } else if self.update_item.as_ref().is_some_and(|item| event.id == *item.id()) {
                match updates::news() {
                    News::Ready(_) => quitting::restart(),
                    News::New(version) => {
                        // how it comes, or how to put it in place, is on Home
                        meetings_window::open(cx);
                        updates::get(version);
                    }
                    _ => {}
                }
            } else if self.counting.as_ref().is_some_and(|(_, _, item)| event.id == *item.id()) {
                self.join_counted(cx);
            } else if event.id == *self.meeting_item.id() {
                self.toggle_meeting();
            } else if event.id == self.open_meetings {
                meetings_window::open(cx);
            } else if event.id == self.open_settings {
                meetings_window::open_settings(preferences::Page::General, cx);
            } else if event.id == self.set_up {
                self.open_setup(true, cx);
            } else if event.id == self.edit_words {
                meetings_window::open_settings(preferences::Page::Words, cx);
            } else if let Some((_, name)) = self.microphones.iter().find(|(item, _)| *item.id() == event.id) {
                let name = name.clone();
                self.choose_microphone(Some(name), cx);
                // a click on the one ticked unticks it
                self.list_microphones();
            } else if event.id == *self.copy_last.id()
                && let Some(text) = self.recent.last()
                && let Err(error) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text))
            {
                eprintln!("clipboard: {error}");
            }
        }
        lap("the menu");
        // the mouse is on its way to the menu
        for event in TrayIconEvent::receiver().try_iter() {
            match event {
                TrayIconEvent::Enter { .. } => self.list_microphones(),
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                    if cfg!(windows) =>
                {
                    WINDOW_WANTED.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                _ => {}
            }
        }
        if quitting::asked() {
            meetings_window::close(cx);
            onboarding::close();
        }
        lap("the tray");
        sounds::hush(self.meeting.is_some());
        let now = self.now();
        for hold in self.shortcut.as_mut().map(|s| s.events(now)).unwrap_or_default() {
            eprintln!("{}: {hold:?}", shortcut::name());
            let effects = match hold {
                Hold::Start if self.setup_tries_key(cx) || self.lacks_model(cx) => {
                    if let Some(shortcut) = &mut self.shortcut {
                        // or it would count as listening hands-free until pressed again
                        shortcut.ended();
                    }
                    Vec::new()
                }
                Hold::Start => {
                    self.was_free = false;
                    self.session.press(now, deliver::in_password_field())
                }
                Hold::Finish => self.session.release(now),
                // an error on the pill stays up
                Hold::Cancel if !self.session.is_listening() => self.session.release(now),
                Hold::Cancel => self.session.cancel(),
                Hold::Stop => self.session.stop(),
                // once is enough, and there's nothing to bring back: brought back, it would be typed into an app
                Hold::Escape if self.is_for_us() => {
                    reply::take_sent();
                    self.session.cancel()
                }
                Hold::Escape => self.session.escape(now),
            };
            self.run(effects, cx);
        }
        self.was_free |= self.shortcut.as_ref().is_some_and(Shortcut::is_hands_free);
        reply::set_dictating(self.session.is_listening());
        shortcut::listens_free(self.session.is_listening() && self.is_free() && self.demo.is_none());
        lap("the keys");
        self.send_typed();
        self.paster.tick();
        self.play_demo(cx);
        if let Some(samples) = self.mic.as_mut().map(Mic::take) {
            self.hear(&samples, cx);
        }
        let paused = self.session.is_listening() || self.demo.is_some();
        if let Some(wake) = &mut self.wake {
            wake.only_by_name(self.meeting.is_some() || self.closing.is_some() || self.calls.going_on().is_some());
            for (take, samples, request) in wake.listen(paused) {
                let mut hints = all_hints(self.session.words());
                hints.push(wake.wake_word().to_string());
                let languages = if request { self.session.reading().to_vec() } else { vec![Language::English] };
                self.reader.read(take, samples, hints, &languages, false);
            }
        }
        // read even with no meeting, so words of one that ended don't show up in the next
        let live = self.reader.live();
        if let Some(meeting) = &mut self.meeting {
            // in the meeting's notes, Hindi and Bangla in the letters chosen for apps not set apart
            let (bangla, hindi) = self.output.for_app("");
            meeting.set_roman(hindi == Format::Roman, bangla == Format::Roman);
            for (take, samples) in meeting.listen(now) {
                self.quiet_since = now;
                let spoken = meeting.spoken(take);
                self.reader.read_meeting(
                    take,
                    samples,
                    all_hints(self.session.words()),
                    self.session.reading(),
                    spoken,
                );
            }
            for (side, sentence, samples) in meeting.so_far(now) {
                self.reader.read_live(side, sentence, samples);
            }
            for (side, sentence, text) in live {
                meeting.heard_so_far(side, sentence, text);
            }
        }
        lap("the microphone");
        for (take, text, language) in self.reader.answers() {
            if let Some(meeting) = self.again.meeting().filter(|meeting| meeting.owns(take)) {
                if text.is_err() {
                    meeting.misread();
                }
                let text = spell_meeting(text.as_deref().unwrap_or(""), self.session.words());
                meeting.read(take, &text, language);
                continue;
            }
            let closing = self.closing.as_mut().map(|(meeting, _)| meeting);
            if let Some(meeting) = self.meeting.as_mut().or(closing).filter(|meeting| meeting.owns(take)) {
                // one that couldn't be read is done with too, or closing would wait for it; the notes say it's missing
                if text.is_err() {
                    meeting.misread();
                }
                let text = spell_meeting(text.as_deref().unwrap_or(""), self.session.words());
                meeting.read(take, &text, language);
                continue;
            }
            if let Some(wake) = self.wake.as_mut().filter(|wake| wake.owns(take)) {
                let reply = match text {
                    Ok(text) => wake.read(take, &text),
                    Err(_) => {
                        wake.misread(take);
                        None
                    }
                };
                let woke = wake.just_woke();
                // the pill says it heard: waiting for the request, or where the words went
                let shown = if let Some(reply) = reply {
                    let how = self.deliver(&reply.text, reply.then.as_ref(), cx);
                    // what was said stays out of the log, as a dictation's does
                    eprintln!("wake word: {} characters, then {:?}, {how:?}", reply.text.chars().count(), reply.then);
                    let view = match how {
                        Delivery::Pasted => Some(View::Pasted),
                        Delivery::Copied => Some(View::Copied),
                        Delivery::Done => Some(View::Done),
                        Delivery::Failed => Some(View::Error(Problem::PasteFailed)),
                        Delivery::Secure => None,
                    };
                    view.map(|view| (view, self.now() + PASTED_MS))
                } else if woke && !self.session.is_listening() && self.demo.is_none() {
                    self.start_hands_free(cx);
                    if self.session.is_listening() {
                        self.ends_on_pause = pause::EndOnPause::new(&models(), self.now());
                        self.pill.update(cx, |pill, cx| pill.prompt(GO_AHEAD, GO_AHEAD_MS, cx));
                    }
                    None
                } else {
                    None
                };
                if let Some((view, until)) = shown
                    && !self.session.is_listening()
                    && (self.pill.read(cx).is_hidden() || self.wake_pill.is_some())
                {
                    self.show(view, cx);
                    self.wake_pill = Some((view, until));
                }
                continue;
            }
            let (take, text, language) = if self.ahead.owns(take) {
                match self.ahead.read(take, text, language) {
                    Next::Wait => continue,
                    Next::Done { take, text, language } => (take, text, language),
                    Next::Whole { take, samples } => {
                        self.read(take, samples, false);
                        continue;
                    }
                }
            } else {
                (take, text, language)
            };
            if let Some(at) = self.unread.iter().position(|(unread, ..)| *unread == take) {
                if matches!(text, Err(ReadError::Failed)) && !self.unread[at].2 {
                    eprintln!("dictation: the speech helper failed on it, so it's read once more");
                    self.unread[at].2 = true;
                    let samples = self.unread[at].1.clone();
                    self.read(take, samples, false);
                    continue;
                }
                self.unread.remove(at);
            }
            if let Some((_, at, samples)) = self.ended.take_if(|(ended, ..)| *ended == take) {
                let (said, took) = (samples as f32 / SAMPLE_RATE as f32, at.elapsed().as_secs_f32());
                eprintln!("dictation: {said:.1} s said, read {took:.2} s after it ended");
            }
            if let Some((of, _, read)) = &mut self.cut_off_read
                && *of == take
            {
                *read = text.is_ok();
            }
            self.read_in = Some((take, language));
            let effects = self.session.read_done_in(take, text, language, self.now());
            if effects.contains(&Effect::Show(View::HeardNothing)) {
                eprintln!("{}: heard nothing", shortcut::name());
            }
            self.run(effects, cx);
        }
        if let Some(text) = self.tidying.as_ref().and_then(tidy::Tidying::done) {
            self.type_tidied(text, cx);
        }
        if self.session.current_take().is_none() && self.tidying.is_none() {
            tidy::rest();
        }
        for fix in self.watcher.fixes() {
            match word_list::add(&fix) {
                Ok(Some(added)) => {
                    self.learned = Some(added);
                    // that matters more
                    if self.pill.read(cx).view() == View::HowWasIt {
                        self.dismiss(cx);
                    }
                    self.pill.update(cx, |pill, _| pill.learned(&fix.heard, &fix.typed));
                    let effects = self.session.learned(self.now());
                    self.run(effects, cx);
                }
                Ok(None) => {}
                Err(error) => eprintln!("word list: {error}"),
            }
        }
        // seen where they were meant to go: nothing to say about it
        if self.watcher.arrived() {
            self.paster.arrived();
            if self.pill.read(cx).view() == View::Pasted {
                self.dismiss(cx);
            }
        }
        lap("what was read");
        self.ask_how_it_went(cx);
        self.tend_pill(cx);
        if let Some((view, until)) = self.wake_pill
            && self.now() >= until
        {
            self.wake_pill = None;
            // unless a dictation has put up something of its own since
            if self.pill.read(cx).view() == view {
                self.show(View::Hidden, cx);
            }
        }
        self.tend_reply();
        let busy_now = self.meeting.is_some() || self.closing.is_some();
        reply::set_dictating(self.session.is_listening() && !self.is_for_us());
        if busy_now && self.is_for_us() && self.session.is_listening() {
            // a meeting began: from here on it would go into the notes too
            let effects = self.session.stop();
            self.run(effects, cx);
        }
        for wish in meetings_window::wishes() {
            match wish {
                Wish::Start if self.meeting.is_none() => self.toggle_meeting(),
                Wish::Stop if self.meeting.is_some() => self.toggle_meeting(),
                Wish::Take(event) if self.meeting.is_none() => {
                    self.notes_for = Some(event);
                    self.start_reminded = true;
                }
                Wish::GoOn(file) if self.meeting.is_none() && self.closing.is_none() => {
                    // the box asking the same, if it's up
                    if let Some((_, about @ About::GoOn(_), _)) = &self.card {
                        let about = *about;
                        self.close_card(&about, cx);
                    }
                    self.start_notes(Some(&file));
                }
                Wish::Start | Wish::Stop | Wish::Take(_) | Wish::GoOn(_) => {}
                Wish::Use(name) => self.choose_microphone(name, cx),
                // in a meeting it would go into the notes
                Wish::Say if self.session.is_listening() || busy_now => {
                    reply::tell(reply::Now::Said(None));
                }
                Wish::Say => {
                    self.start_hands_free(cx);
                    self.replying = self.session.current_take().filter(|_| self.session.is_listening());
                    if let Some(take) = self.replying {
                        self.own.push(take);
                        if self.own.len() > 8 {
                            self.own.remove(0);
                        }
                    }
                    reply::tell(match self.replying {
                        Some(_) => reply::Now::Listening,
                        None => reply::Now::Said(None),
                    });
                }
                Wish::EndReply { keep } if self.is_for_us() => {
                    let effects = if keep { self.session.stop() } else { self.session.cancel() };
                    self.run(effects, cx);
                }
                Wish::EndReply { .. } => {}
            }
        }
        // one asked for in the Meetings window, transcribed again: not while a meeting is being recorded
        let busy = self.meeting.is_some() || self.closing.is_some();
        let (reader, session) = (&self.reader, &self.session);
        let read = |take, samples, spoken| {
            reader.read_meeting(take, samples, all_hints(session.words()), session.reading(), spoken);
        };
        if let Some(meeting) = self.again.meeting() {
            let (bangla, hindi) = self.output.for_app("");
            meeting.set_roman(hindi == Format::Roman, bangla == Format::Roman);
        }
        if let Some(file) = self.again.tend(models, busy, read) {
            local_notes::summarize_later(file);
        }
        // its microphone taken away: opened again, on whichever is there now
        if self.wake.as_ref().is_some_and(wake::Wake::deaf) {
            eprintln!("wake word: the microphone sends nothing; opening it again");
            self.wake = None;
            // not at once: one that keeps sending nothing isn't opened again and again
            self.wake_again_at = Some(std::time::Instant::now() + Duration::from_secs(5));
        }
        if self.wake.is_none() && self.wake_again_at.is_some_and(|at| std::time::Instant::now() >= at) {
            self.wake_again_at = None;
            self.listen_for_wake_word(true);
        }
        if !busy && std::mem::take(&mut self.summaries_wait) {
            local_notes::model_came();
        }
        if !busy
            && let Some((_, first)) = self.cut_short_again.take_if(|(at, _)| Instant::now() >= *at)
            && let Some(meetings) = meetings_window::folder()
        {
            self.cut_short.extend(local_notes::cut_short_now(&meetings).into_iter().filter(|m| !first.contains(m)));
        }
        if !busy && !self.cut_short.is_empty() {
            let waits = self.unfinished.as_ref().map(|unfinished| unfinished.file.clone());
            let waits = |file: &PathBuf| meeting::recording(file) || waits.as_ref() == Some(file);
            for file in self.cut_short.drain(..).filter(|file| !waits(file)) {
                // read again from its sound where there is any, as its voices were only told apart as they came, never
                // with everything heard; then its summary
                // once: without a summary after it, it would be read again each time the app opens
                if kept_audio::has_sound(&file) && !meeting::read_again_before(&file) {
                    eprintln!("notes: a meeting cut short is read again from its sound");
                    again::ask(file);
                } else {
                    eprintln!("notes: a meeting cut short gets its summary");
                    local_notes::summarize_later(file);
                }
            }
        }
        // a title or delete from the Meetings window, for a meeting still going
        for meeting in self.meeting.iter_mut().chain(self.closing.iter_mut().map(|(meeting, _)| meeting)) {
            meeting.take_changes();
        }
        // the last sentences read, its voices are told apart again, away from the window
        if let Some((meeting, at)) = self.closing.as_mut()
            && (!meeting.is_reading() || at.elapsed() > MEETING_WAIT)
        {
            if meeting.is_reading() {
                eprintln!("meeting: {} sentences not read in time", meeting.unread());
                meeting.stop_waiting();
            }
            meeting.begin_regroup();
        }
        // kept while its notes can't be written, for a while: room may be made for them
        if self
            .closing
            .as_mut()
            .is_some_and(|(meeting, at)| meeting.regroup_done() && (meeting.saved() || at.elapsed() > SAVE_WAIT))
            && let Some((mut meeting, _)) = self.closing.take()
        {
            let for_checks = meeting.keeps_audio() == Some(false);
            // in the Trash since: nothing to sum up, or to open
            let there = meeting.file().exists();
            if there {
                meeting.remember_voices(meeting.file());
            }
            meeting.end_audio(true);
            if for_checks {
                self.change(|s| s.keep_meeting_audio = s.keep_meeting_audio.saturating_sub(1));
                // one fewer to go, not turned off: a meeting begun since goes on keeping its own
                self.saved.keep_meeting_audio = self.saved.keep_meeting_audio.saturating_sub(1);
            }
            let (file, has_words) = (meeting.file().to_path_buf(), meeting.has_words());
            // the model is big: not started for a meeting nobody spoke in
            if has_words && there {
                if meeting.is_read_again_after() {
                    eprintln!("notes: a meeting gone on with is read again from its sound");
                    again::ask(file.clone());
                } else if meeting.nobody_came() {
                    eprintln!("notes: nobody else joined the call; no summary unless asked for");
                } else {
                    local_notes::summarize_later(file.clone());
                }
            }
            self.meeting_item.set_text(START_MEETING);
            self.meeting_item.set_enabled(true);
            // what was typed there a moment ago is taken up, and from here on the window writes the notes itself
            meeting.take_changes();
            drop(meeting);
            // its notes were opened when it stopped: whatever the window shows by now stays
            meetings_window::finished(cx);
        }
        lap("meetings");
        let effects = self.session.tick(self.now());
        self.run(effects, cx);
        self.tend_calls(cx);
        self.tend_quitting(cx);
        self.tend_quiet(cx);
        self.tend_unfinished(cx);
        self.tend_cut_off(cx);
        if let Some(copy) = &mut self.safety_copy {
            copy.keep_only(|take| self.session.waits(take));
        }
        lap("calls");
        self.tend_reminders(cx);
        self.tend_ready(cx);
        self.tend_card(cx);
        self.tend_bar(cx);
        // once the window has been told that it isn't listened to any more; one in the Trash since has nothing to open
        if let Some(file) = self.just_stopped.take()
            && file.exists()
            && self.quit_by.is_none()
        {
            meetings_window::open_meeting(file, cx);
        }
        self.tend_notes_problem(cx);
        if WINDOW_WANTED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            if settings::load().setup_done && !onboarding::is_open() {
                meetings_window::open(cx);
            } else {
                SETUP_WANTED.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if SETUP_WANTED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.open_setup(false, cx);
        }
        lap("windows");
        self.tend_setup(cx);
        lap("setup");
        self.tend_settings(cx);
        lap("settings");
        if !self.session.is_listening()
            && let Some(shortcut) = &mut self.shortcut
        {
            shortcut.ended();
        }
    }

    /// Starts listening with no key held, as the wake word does.
    fn start_hands_free(&mut self, cx: &mut Context<Self>) {
        if self.lacks_model(cx) {
            return;
        }
        self.wake_pill = None;
        let now = self.now();
        let mut effects = self.session.press(now, deliver::in_password_field());
        effects.extend(self.session.release(now));
        self.run(effects, cx);
    }

    /// What's being said, or read, is for the app's own window.
    fn is_for_us(&self) -> bool {
        self.replying.is_some() && self.session.current_take() == self.replying
    }

    /// Tells the Action items page how the reply being said is getting on; and that there's none, once it was cancelled or had
    /// no words.
    fn tend_reply(&mut self) {
        let Some(take) = self.replying else { return };
        if !self.session.waits(take) {
            self.replying = None;
            reply::tell(reply::Now::Said(None));
        } else if !(self.session.is_listening() && self.session.current_take() == Some(take)) {
            reply::tell(reply::Now::Reading);
        }
    }

    /// Takes what it says off the pill.
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        let effects = self.session.dismiss();
        self.run(effects, cx);
        if self.wake_pill.take().is_some() && !self.session.is_listening() {
            self.show(View::Hidden, cx);
        }
    }

    /// Now and then, once the words are in and the pill has gone: how was that?
    fn ask_how_it_went(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        if self.ask_how_at.is_none_or(|at| now < at) {
            return;
        }
        let busy = self.meeting.is_some() || self.closing.is_some() || self.setup.is_some() || self.card.is_some();
        if self.session.is_listening() || busy {
            self.ask_how_at = None;
            return;
        }
        // still saying where the words are: after that
        if self.wake_pill.is_some() || !self.pill.read(cx).is_gone() {
            return;
        }
        self.ask_how_at = None;
        if !feedback::is_due(self.typed) {
            return;
        }
        let effects = self.session.ask_how(now);
        if !effects.is_empty() {
            self.typed = 0;
            feedback::asked();
            self.run(effects, cx);
        }
    }

    /// Does what was clicked on the pill, and leaves it up while it's being used.
    fn tend_pill(&mut self, cx: &mut Context<Self>) {
        if self.wake_moves && !self.session.is_listening() {
            self.wake_moves = false;
            let chosen = settings::load().microphone;
            if self.wake.as_ref().is_some_and(|wake| wake.microphone() != chosen.as_deref()) {
                self.listen_for_wake_word(true);
            }
        }
        let PillWindow::Open(window) = &self.window else { return };
        let Ok((used, asked)) = window.update(cx, |pill, window, cx| pill.tend(window, cx)) else { return };
        self.close_if_hidden(cx);
        let now = self.now();
        // the key counts as held until it's pressed again, but nobody is holding it
        let free = self.is_free();
        self.pill.update(cx, |pill, cx| pill.set_hands_free(free, cx));
        if used {
            self.session.hold_note(now + HELD_MS);
            // what the pill offers to paste stays there to paste
            self.paster.hold(Duration::from_millis(HELD_MS));
            if let Some((_, until)) = &mut self.wake_pill {
                *until = (*until).max(now + HELD_MS);
            }
        }
        for ask in asked {
            eprintln!("pill: {}", ask.name());
            match ask {
                Ask::Cancel if self.is_for_us() => {
                    // nothing to bring back: it would be typed into an app
                    reply::take_sent();
                    let effects = self.session.cancel();
                    self.run(effects, cx);
                }
                Ask::Cancel => {
                    let effects = self.session.throw_away(now);
                    self.run(effects, cx);
                }
                Ask::Finish => {
                    let effects = self.session.stop();
                    self.run(effects, cx);
                }
                Ask::Undo => {
                    let effects = self.session.undo();
                    self.run(effects, cx);
                }
                Ask::Unlearn => {
                    match self.learned.take().map(word_list::Added::take_back) {
                        Some(Ok(false)) => eprintln!("word list: changed since, so left as it is"),
                        Some(Err(error)) => eprintln!("word list: {error}"),
                        _ => {}
                    }
                    self.dismiss(cx);
                }
                Ask::Use(name) => self.use_microphone(name, cx),
                Ask::Copy(text) => match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    Ok(()) => {
                        let effects = self.session.copied(now);
                        self.run(effects, cx);
                    }
                    Err(error) => eprintln!("clipboard: {error}"),
                },
                Ask::AllowMicrophone => {
                    onboarding::open_settings(onboarding::MICROPHONE_SETTINGS);
                    self.dismiss(cx);
                }
                Ask::AllowPasting => {
                    self.dismiss(cx);
                    onboarding::let_it_paste();
                }
                Ask::Restart => quitting::restart(),
                Ask::How(good) => {
                    if good {
                        feedback::was_good();
                    }
                    let effects = self.session.told_how(good, now);
                    self.run(effects, cx);
                }
                Ask::Report(wrong) => {
                    self.dismiss(cx);
                    feedback::report(voice_core::feedback::About::Dictation, wrong);
                }
                Ask::Dismiss if self.session.is_listening() => self.pill.update(cx, Pill::dismiss_silent),
                Ask::Dismiss => self.dismiss(cx),
            }
        }
    }

    /// Chosen on the pill: where the last dictation had no microphone to use, a new one starts; where the notes had
    /// none, they do.
    fn use_microphone(&mut self, name: String, cx: &mut Context<Self>) {
        let for_notes = std::mem::take(&mut self.pill_for_notes);
        self.choose_microphone(Some(name), cx);
        if self.session.is_listening() {
            return;
        }
        self.dismiss(cx);
        match for_notes {
            true if self.meeting.is_none() => self.toggle_meeting(),
            true => {}
            false => self.start_hands_free(cx),
        }
    }

    /// Uses this microphone from now on, or the Mac's own choice. A dictation or meeting going on carries on with it.
    fn choose_microphone(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let mut saved = settings::load();
        let before = std::mem::replace(&mut saved.microphone, name.clone());
        if let Err(error) = settings::save(&saved) {
            eprintln!("settings: {error}");
        }
        self.wake_moves = true;
        let now = self.now();
        if let Some(meeting) =
            self.meeting.as_mut().filter(|meeting| name.as_ref() != meeting.microphone().map(|mic| &mic.name))
        {
            match meeting.change_mic(now) {
                Ok(()) => eprintln!("meeting: another microphone"),
                // it goes on with the one it had, and so does everything else
                Err(problem) => {
                    self.notes_problem = Some(problem);
                    saved.microphone = before;
                    if let Err(error) = settings::save(&saved) {
                        eprintln!("settings: {error}");
                    }
                }
            }
        }
        if self.session.is_listening() {
            self.open_mic(cx);
        }
    }

    /// Opens the microphone for the dictation going on, or says why not.
    fn open_mic(&mut self, cx: &mut Context<Self>) {
        // let go of the old one first
        self.mic = None;
        let now = self.now();
        match Mic::open() {
            Ok(mic) => {
                let microphone = mic.microphone().clone();
                let bluetooth = microphone.kind == mic::Kind::Bluetooth;
                self.pill.update(cx, |pill, cx| pill.using(microphone, cx));
                self.silent = Some(SilentMic::new(now));
                self.mic = Some(mic);
                sounds::play(Sound::Start);
                quieter::dictating(bluetooth);
                // the microphone hears it too: kept out of what's read, unless it was off or hushed for a meeting
                if settings::load().sounds && self.meeting.is_none() {
                    self.reader.chimed();
                }
            }
            Err(problem) => {
                quieter::over();
                let effects = self.session.microphone_failed(problem, now);
                self.run(effects, cx);
            }
        }
    }

    fn hear(&mut self, samples: &[f32], cx: &mut Context<Self>) {
        let now = self.now();
        let silent = self.silent.as_mut().is_some_and(|mic| mic.heard(samples, now));
        self.pill.update(cx, |pill, cx| {
            pill.heard(samples, cx);
            pill.set_silent(silent, cx);
        });
        // the face in the setup window hears it too
        if self.replying.is_some() || self.setup.is_some() {
            reply::heard(samples);
        }
        let mut effects = self.session.audio(samples);
        if let Some(copy) = &mut self.safety_copy
            && self.session.is_listening()
            && let Some(take) = self.session.current_take()
            && !self.session.is_secure(take)
        {
            copy.said(take, self.session.so_far(), false);
        }
        if !self.session.is_listening() {
            // finished or cancelled some other way: the shortcut, Escape
            self.ends_on_pause = None;
        }
        match self.ends_on_pause.as_mut().and_then(|watch| watch.heard(samples, now)) {
            Some(pause::Ending::Finished) => {
                eprintln!("wake word: they stopped talking");
                self.ends_on_pause = None;
                effects.extend(self.session.stop());
            }
            Some(pause::Ending::NothingSaid) => {
                eprintln!("wake word: nothing said");
                self.ends_on_pause = None;
                effects.extend(self.session.cancel());
            }
            None => {}
        }
        if self.session.is_listening()
            && let Some(piece) = self.ahead.said(self.session.so_far())
        {
            self.read(piece.take, piece.samples, piece.going_on);
        }
        self.run(effects, cx);
    }

    /// A dictation, or a piece of one (`going_on` after its first), to the speech helper.
    fn read(&self, take: TakeId, samples: Vec<f32>, going_on: bool) {
        self.reader.read(take, samples, all_hints(self.session.words()), self.session.reading(), going_on);
    }

    /// Nobody holds the key: hands-free, once it listens.
    fn is_free(&self) -> bool {
        !self.session.is_holding() || self.shortcut.as_ref().is_some_and(Shortcut::is_hands_free)
    }

    /// Presses Return for words typed a moment ago, if they're still where they went.
    fn send_typed(&mut self) {
        let now = self.now();
        let Some((_, app)) = self.send_at.take_if(|(at, _)| now >= *at) else { return };
        if text_box::front_app_id() != app {
            return eprintln!("command: another app came to the front, so it isn't sent");
        }
        self.press_send();
    }

    fn press_send(&mut self) -> bool {
        if let Err(error) = deliver::run(&Command::Send) {
            eprintln!("command: {error}");
            return false;
        }
        shortcut::sent();
        true
    }

    /// Whether this dictation's words are tidied before they're typed. Not what goes into a password field.
    fn to_tidy(&self, take: TakeId, text: &str) -> bool {
        self.saved.tidy != Tidy::Off
            && self.demo.is_none()
            && !self.own.contains(&take)
            && self.tidying.is_none()
            && self.session.current_take() == Some(take)
            && !self.session.is_secure(take)
            && self.read_in.is_some_and(|(read, language)| read == take && tidy::is_for(text, language))
    }

    /// Types the one that was being tidied, unless it was cancelled meanwhile.
    fn type_tidied(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(tidy::Tidying { take, then, .. }) = self.tidying.take() else { return };
        if self.session.waits(take) {
            self.session.tidied(take, &text);
            self.read_in = None;
            self.run(vec![Effect::Deliver { take, text, then }], cx);
        }
    }

    fn run(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        // ended with nothing to read: thrown away
        if effects.contains(&Effect::StopListening)
            && !effects.iter().any(|effect| matches!(effect, Effect::Read { .. }))
            && let Some(first) = self.ahead.cancel()
        {
            self.reader.forget(first);
        }
        for effect in effects {
            match effect {
                Effect::Show(view) => self.show(view, cx),
                Effect::StartListening => {
                    // each its own: the next may begin elsewhere before this one's words are in
                    if let Some(take) = self.session.current_take() {
                        self.fronts.push((take, text_box::front_app_id()));
                        if self.fronts.len() > 4 {
                            self.fronts.remove(0);
                        }
                    }
                    // the one before is typed as it was said, ahead of this one
                    if let Some(text) = self.tidying.as_ref().map(|tidying| tidying.text.clone()) {
                        self.type_tidied(text, cx);
                    }
                    self.reader.warm();
                    if self.demo.is_none() && self.session.reading().contains(&Language::English) {
                        tidy::warm(self.saved.tidy);
                    }
                    self.session.set_words(word_list::load());
                    self.session.set_apps(AppCatalog::new(deliver::installed_apps()));
                    if self.demo.is_some() {
                        continue;
                    }
                    self.open_mic(cx);
                }
                Effect::StopListening => {
                    self.ask_how_at = None;
                    self.mic = None;
                    quieter::over();
                    self.silent = None;
                }
                Effect::Read { take, samples } => {
                    if self.demo.is_none() {
                        sounds::play(Sound::Stop);
                    }
                    if let Some(folder) = &self.keep {
                        keep_recording(folder, &samples);
                    }
                    if let Some(copy) = &mut self.safety_copy
                        && !self.session.is_secure(take)
                        // one cut off has its copy already
                        && self.cut_off_read.as_ref().is_none_or(|(of, ..)| *of != take)
                    {
                        copy.said(take, &samples, true);
                    }
                    self.ended = Some((take, std::time::Instant::now(), samples.len()));
                    self.unread.push((take, samples.clone(), false));
                    if self.unread.len() > 2 {
                        self.unread.remove(0);
                    }
                    let last = self.ahead.over(take, samples);
                    self.read(last.take, last.samples, last.going_on);
                }
                Effect::Deliver { take, text, then } if self.to_tidy(take, &text) => {
                    self.tidying = Some(tidy::Tidying::start(take, text, then, self.saved.tidy));
                }
                Effect::Deliver { take, text, then } => {
                    // `in_setup`: shown in a window of the app's own
                    let (mut in_setup, free, plain) = (false, self.was_free, then.is_none());
                    let how = if self.demo.is_some() {
                        println!("{text}");
                        if let Some(command) = then {
                            println!("then {command:?}");
                        }
                        Delivery::Pasted
                    } else if self.cut_off_read.as_ref().is_some_and(|(of, ..)| *of == take) {
                        if text.trim().is_empty() {
                            // only a command, for an app that was in front then: what's on the clipboard stays
                            Delivery::Done
                        } else {
                            let text = self.in_chosen_letters(&text);
                            self.paster.copy(&text)
                        }
                    } else if self.own.contains(&take) {
                        in_setup = true;
                        // not one they've let go of
                        if self.replying == Some(take) {
                            self.replying = None;
                            if then == Some(Command::Send) {
                                reply::sent();
                            }
                            let said = self.in_chosen_letters(&text);
                            let said = Some(said.trim().to_string()).filter(|said| !said.is_empty());
                            reply::tell(reply::Now::Said(said));
                        }
                        Delivery::Pasted
                    } else if let Some(onboarding) = self.setup_takes_text(cx) {
                        let shown = then.map_or(text.clone(), |command| format!("{text} [{command:?}]"));
                        onboarding.update(cx, |onboarding, cx| onboarding.show_text(shown.trim().into(), free, cx));
                        in_setup = true;
                        Delivery::Pasted
                    } else if (!text.trim().is_empty() || then == Some(Command::Send))
                        && self
                            .fronts
                            .iter()
                            .find(|(of, _)| *of == take)
                            .and_then(|(_, front)| *front)
                            .is_some_and(|then| text_box::front_app_id().is_some_and(|now| now != then))
                    {
                        eprintln!(
                            "dictation: another app came to the front meanwhile; the words wait on the clipboard"
                        );
                        if text.trim().is_empty() {
                            // only Return, which was for the other one
                            Delivery::Secure
                        } else {
                            let text = self.in_chosen_letters(&text);
                            self.paster.copy(&text)
                        }
                    } else {
                        self.deliver(&text, then.as_ref(), cx)
                    };
                    if how == Delivery::Pasted && plain && !in_setup && self.demo.is_none() {
                        self.typed += 1;
                        self.ask_how_at = Some(self.now() + ASK_HOW_MS);
                    }
                    let effects = self.session.delivered(take, how, self.now());
                    self.run(effects, cx);
                    if in_setup {
                        // it's there for all to see
                        self.dismiss(cx);
                    }
                }
                Effect::Save { text, .. } => {
                    self.pill.update(cx, |pill, _| pill.remember(&text));
                    // what's said to try it out isn't kept
                    if self.demo.is_none() && self.setup.is_none() {
                        dictations::add(text.clone(), text_box::front_app_name().unwrap_or_default());
                    }
                    self.recent.push(text);
                    if self.recent.len() > RECENT {
                        self.recent.remove(0);
                    }
                    self.copy_last.set_enabled(true);
                }
            }
        }
    }

    /// Types `text` into the app in front, then does `then`.
    fn deliver(&mut self, text: &str, then: Option<&Command>, _cx: &mut Context<Self>) -> Delivery {
        let text = self.in_chosen_letters(text);
        let text = if text.is_empty() { text } else { self.spaced(&text) };
        let text = text.as_str();
        let mut how = if text.is_empty() { Delivery::Done } else { self.paster.type_into_front_app(text) };
        if how == Delivery::Pasted {
            self.last_typed =
                text_box::front_app_name().map(|app| (app, std::time::Instant::now(), shortcut::returns()));
        }
        if let Some(command) = then
            && matches!(how, Delivery::Pasted | Delivery::Done)
        {
            eprintln!("command: {command:?}");
            // meeting notes are the app's own: started only if not running, stopped only if running
            if let Command::Notes { start } = command {
                if *start != self.meeting.is_some() {
                    self.toggle_meeting();
                }
                // still finishing the last one, or the folder couldn't be made: nothing started
                if *start && self.meeting.is_none() {
                    how = Delivery::Failed;
                }
            } else if *command == Command::Send {
                // an app may still be taking in the paste, and would leave a Return right behind it out
                if how == Delivery::Pasted {
                    self.send_at = Some((self.now() + SEND_AFTER_MS, text_box::front_app_id()));
                } else if !self.press_send() {
                    how = Delivery::Failed;
                }
            } else if let Err(error) = deliver::run(command) {
                eprintln!("command: {error}");
                how = if text.is_empty() { Delivery::Failed } else { how };
            }
        }
        if how == Delivery::Pasted && then.is_none() {
            self.watcher.watch(text);
        }
        let now = self.now();
        if let Some(shortcut) = &mut self.shortcut {
            shortcut.pasted(now);
        }
        how
    }

    /// With a space in front if it would otherwise touch the word before the cursor.
    fn spaced(&self, text: &str) -> String {
        const SOON: std::time::Duration = std::time::Duration::from_secs(60);
        if let Some((before, next)) = text_box::around_cursor() {
            return clean::between(&before, next, text);
        }
        let app = text_box::front_app_name();
        // what was typed there was sent since, with Return: the box is empty now
        let soon = self.last_typed.as_ref().is_some_and(|(last, at, returns)| {
            Some(last) == app.as_ref() && at.elapsed() < SOON && *returns == shortcut::returns()
        });
        clean::after(soon.then_some('x'), text)
    }

    /// Bangla and Hindi in the letters chosen for the app in front. Only Unicode is built so far: a choice of Bijoy or
    /// Kruti Dev is said in the log, and the text typed in Unicode.
    fn in_chosen_letters(&self, text: &str) -> String {
        let (bangla, hindi) = self.output.for_app(&text_box::front_app_name().unwrap_or_default());
        for (format, has) in [(bangla, has_bangla(text)), (hindi, has_devanagari(text))] {
            if has && !format.is_built() {
                eprintln!("output: {} isn't built yet, so this was typed in Unicode", format.name());
            }
        }
        voice_core::roman::romanize_to_read(text, hindi == Format::Roman, bangla == Format::Roman)
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.pill.update(cx, |pill, cx| pill.set_view(view, cx));
        match self.window {
            PillWindow::Closed if view != View::Hidden => {
                self.pill.update(cx, |pill, _| pill.opened());
                let Some(opening) = pill::open(self.pill.clone(), cx) else { return };
                self.window = PillWindow::Opening;
                cx.spawn(async move |this, cx| {
                    let opened = opening.await;
                    if let Ok(window) = &opened
                        && let Ok(float) = window.update(cx, |_, window, _| overlay::float(window))
                    {
                        float();
                    }
                    this.update(cx, |app, cx| {
                        app.window = opened.map_or(PillWindow::Closed, PillWindow::Open);
                        app.close_if_hidden(cx);
                    })
                })
                .detach_and_log_err(cx);
            }
            _ => self.close_if_hidden(cx),
        }
    }

    fn close_if_hidden(&mut self, cx: &mut Context<Self>) {
        if let PillWindow::Open(window) = &self.window
            && self.pill.read(cx).is_gone()
        {
            let _ = window.update(cx, |_, window, _| window.remove_window());
            self.window = PillWindow::Closed;
        }
    }

    fn play_demo(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        let Some(demo) = &mut self.demo else { return };
        if let Some(done) = demo.done_at {
            if !self.recent.is_empty() || now > done + 15_000 {
                cx.quit();
            }
            return;
        }
        if demo.played == 0 {
            let effects = self.session.press(now, false);
            self.run(effects, cx);
        }
        let Some(demo) = &mut self.demo else { return };
        let step = (SAMPLE_RATE / 60).min(demo.samples.len() - demo.played);
        let samples = demo.samples[demo.played..demo.played + step].to_vec();
        demo.played += step;
        if step > 0 {
            self.hear(&samples, cx);
        } else {
            demo.done_at = Some(now);
            let effects = self.session.release(now);
            self.run(effects, cx);
        }
    }
}

/// "Notes stop in 12 s".
fn stopping_in(left: Millis) -> gpui::SharedString {
    match left.div_ceil(1_000) {
        0 => "Stopping the notes…".into(),
        seconds => format!("Notes stop in {seconds} s").into(),
    }
}

/// Now as the local date and time, for a meeting's name: 2026-12-12 04.45.
/// The name of a meeting starting now. One that started this minute keeps its notes: the next is named a minute on.
fn free_title(folder: &Path) -> String {
    let title = format!("Meeting {}", meeting_time());
    let Some(mut when) = When::from_name(&title) else { return title };
    // Not only the folder it's written in: one moved into a folder inside it, or whose notes were deleted, keeps its sound
    // under the same name, and a new meeting would share it.
    let taken = |name: &str| {
        let notes = folder.join(format!("{name}.md"));
        notes.exists()
            || kept_audio::folder(&notes).is_some_and(|sound| sound.exists())
            || named_inside(folder, &format!("{name}.md"))
    };
    while taken(&format!("Meeting {}", when.stamp())) {
        when = when.next_minute();
    }
    format!("Meeting {}", when.stamp())
}

/// A file called `name` in a folder inside `folder`, however deep, not following links.
fn named_inside(folder: &Path, name: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else { return false };
    entries.flatten().any(|entry| {
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        is_dir && (entry.path().join(name).exists() || named_inside(&entry.path(), name))
    })
}

fn meeting_time() -> String {
    meetings_window::notes::When::now().map_or_else(
        || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs()).to_string(),
        |now| now.stamp(),
    )
}

/// The menu's line for keeping meetings' sound, with how many are still to come.
fn keep_audio_text(left: u32) -> String {
    match left {
        0 => format!("Keep audio of the next {} meetings", kept_audio::MEETINGS),
        1 => "Keep audio of the next meeting".into(),
        left => format!("Keep audio of the next {left} meetings"),
    }
}

fn keep_recording(folder: &Path, samples: &[f32]) {
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis());
    let file = folder.join(format!("{time}.wav"));
    if !file.to_str().is_some_and(|file| voice_speech::write_wav(file, samples)) {
        eprintln!("couldn't save {}", app_log::file_name(&file));
    }
}

fn models() -> Models {
    let english = match settings::load().english {
        English::Cohere => voice_speech::English::Cohere,
        English::Parakeet => voice_speech::English::Parakeet,
    };
    Models::new(models_folder()).with_english(english)
}

/// `LOUDPAPER_MODELS`, or inside the app bundle, or, in builds for development only, this repo's `models/`, or else the
/// Models folder in the app's own folder, where the app downloads them to.
fn models_folder() -> PathBuf {
    let bundled = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join("Resources/models")));
    // left out of the app people download: it's a folder on the Mac that built it
    #[cfg(debug_assertions)]
    let built_here = Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models")));
    #[cfg(not(debug_assertions))]
    let built_here: Option<PathBuf> = None;
    std::env::var_os("LOUDPAPER_MODELS")
        .map(PathBuf::from)
        .or_else(|| bundled.filter(|path| path.is_dir()))
        .or_else(|| built_here.filter(|path| path.is_dir()))
        .or_else(|| Some(settings::folder()?.join(MODELS_FOLDER)))
        .unwrap_or_else(|| PathBuf::from(MODELS_FOLDER))
}

/// The folder in the app's own folder the speech models go in, on a Mac it wasn't built on.
pub const MODELS_FOLDER: &str = "Models";

/// The face, 36 by 36, how dark each point is: made by scripts/make-icon.py. macOS colours it for the menu bar.
fn icon() -> Result<Icon, tray_icon::BadIcon> {
    // a face with its own colours: the taskbar may be light or dark
    #[cfg(windows)]
    return Icon::from_rgba(include_bytes!("../icon/tray.rgba").to_vec(), 32, 32);
    #[cfg(not(windows))]
    const SIZE: u32 = 36;
    #[cfg(not(windows))]
    let drawn = include_bytes!("../icon/menubar.alpha");
    #[cfg(not(windows))]
    Icon::from_rgba(drawn.iter().flat_map(|&dark| [0, 0, 0, dark]).collect(), SIZE, SIZE)
}

/// Whether this version takes notes of meetings: on Windows only dictation is there yet.
const MEETINGS: bool = cfg!(target_os = "macos");

/// A program that comes with the system, to run unseen: Windows would open a black window for it.
fn helper(path: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(path);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

/// Loudpaper was opened again while it runs, on Windows: its window is to come forward.
static WINDOW_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this is the only copy running. If not, the other is told to show its window. The Mac sees to that itself.
#[cfg(windows)]
fn is_only_copy() -> bool {
    use windows::{
        Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
            System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
        },
        core::w,
    };
    // SAFETY: an event with a constant name; its handle is kept for as long as the app runs
    unsafe {
        let Ok(event) = CreateEventW(None, false, false, w!("Local\\app.loudpaper.open")) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !login_item::opened_at_login() {
                let _ = SetEvent(event);
            }
            return false;
        }
        let event = event.0 as usize;
        std::thread::spawn(move || {
            let event = windows::Win32::Foundation::HANDLE(event as *mut _);
            while WaitForSingleObject(event, INFINITE) == WAIT_OBJECT_0 {
                WINDOW_WANTED.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
        true
    }
}

/// Loudpaper was opened, by hand or from the Dock, before its setup was finished: the setup window is to come forward.
static SETUP_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() -> Result<(), Box<dyn Error>> {
    let opened = Instant::now();
    let mut args = std::env::args().skip(1);
    let mut keep = None;
    let mut set_up = false;
    let mut open_settings = false;
    let mut open_meetings = false;
    let mut take_notes = None;
    if std::env::args().nth(1).as_deref() == Some(deliver::MAY_I) {
        deliver::answer_and_end();
    }
    let carried = onboarding::bundle().and_then(|_| settings::carry_over());
    // opened from Applications, Spotlight or the Dock: there's a window to see
    let by_hand = (std::env::args().len() == 1 || login_item::opened_at_login()) && onboarding::bundle().is_some();
    let demo = match args.next().as_deref() {
        Some("--demo") => {
            let path = args.next().ok_or("usage: loudpaper --demo FILE.wav")?;
            let samples = voice_speech::read_wav(&path).ok_or("needs a 16 kHz WAV file")?;
            Some(Demo { samples, played: 0, done_at: None })
        }
        Some(place::PUT_IN_PLACE) => {
            place::put_in_place(args);
            return Ok(());
        }
        // how fast this computer reads, for a file to show
        Some("--speed-test") => {
            speed_test::run(&models(), args.next());
            return Ok(());
        }
        Some("--reader") => {
            let saved = settings::load();
            let english = match saved.english {
                English::Cohere => voice_speech::English::Cohere,
                English::Parakeet => voice_speech::English::Parakeet,
            };
            reader::serve(&models().with_english(english).settled(), saved.languages());
            quieter::after_loudpaper();
            return Ok(());
        }
        // the setup window, every step, as if new
        Some("--set-up") => {
            set_up = true;
            None
        }
        // meeting notes from the start, to try them; stopped after so many seconds, if given
        Some("--meeting") => {
            take_notes = Some(args.next().and_then(|s| s.parse::<u64>().ok()));
            None
        }
        Some("--settings") => {
            open_settings = true;
            None
        }
        Some("--meetings") => {
            open_meetings = true;
            None
        }
        Some("--keep") => {
            keep = Some(PathBuf::from(args.next().ok_or("usage: loudpaper --keep FOLDER")?));
            None
        }
        _ => None,
    };
    #[cfg(windows)]
    if by_hand && !is_only_copy() {
        return Ok(());
    }
    app_log::keep();
    if let Some(what) = carried {
        eprintln!("{what}");
    }
    // Closing every window leaves it running, in the menu bar or beside the clock: dictation needs none. GPUI does so
    // by itself only on a Mac; elsewhere the last window closed, even the pill after a dictation, ended the app.
    let application = gpui_platform::application().with_quit_mode(gpui::QuitMode::Explicit);
    // opened again while it runs, or its Dock icon clicked; while it's being set up, that window is there already
    application.on_reopen(|cx| {
        if settings::load().setup_done && !onboarding::is_open() {
            meetings_window::open(cx);
        } else {
            // not finished: setup again, or comes forward from behind another window
            SETUP_WANTED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    application.run(move |cx: &mut App| {
        // a menu bar app: in the Dock only while its main window is open
        cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
        // a new version came, and the last one was closed by the Mac shutting down: it's this one's turn to make way
        if by_hand && place::at_start(login_item::opened_at_login()) {
            std::process::exit(0);
        }
        let app = cx.new(|cx| match VoiceApp::new(demo, keep, set_up, cx) {
            Ok(mut app) => {
                place::has_opened();
                app.ready_ahead();
                eprintln!("ready {:.2} s after it was opened", opened.elapsed().as_secs_f32());
                if let Some(stop_after) = take_notes {
                    app.toggle_meeting();
                    if let Some(seconds) = stop_after {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(seconds)).await;
                            this.update(cx, |app, _| app.toggle_meeting())
                        })
                        .detach();
                    }
                }
                app
            }
            Err(error) => {
                eprintln!("couldn't start: {error}");
                std::process::exit(1);
            }
        });
        if open_settings {
            meetings_window::open_settings(preferences::Page::General, cx);
        } else if by_hand && settings::load().setup_done && onboarding::wanted() {
            // this copy isn't allowed what it needs: setup comes by itself, with nothing over it
        } else if open_meetings || (by_hand && settings::load().setup_done && !login_item::opened_at_login()) {
            meetings_window::open(cx);
        } else if by_hand && !login_item::opened_at_login() {
            // opened by hand before setup was finished: setup, as nothing else would show
            SETUP_WANTED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // as Granola: quitting closes the window and the app goes on in the menu bar, or dictation would end, and a
        // meeting's notes half way. Quit Completely ends it
        quitting::watch();
        // beside the Apple menu, while it's in the Dock
        menus::set_up(cx);
        // kept for as long as the app runs
        cx.on_app_quit(move |_| {
            let _app = &app;
            // the copies made to hear a turn, gone with the app
            hear::close();
            quieter::close();
            fetch::stop();
            own_ai::stop_all();
            async {}
        })
        .detach();
    });
    Ok(())
}
