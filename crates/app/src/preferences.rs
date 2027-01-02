// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The Settings pages, in the main window. Each choice is saved as it's made; the app picks it up from there, and what
//! the menu or the pill changes shows here.

mod find;
mod licences;
mod pages;

pub use find::{SETTINGS, matching};
pub use pages::{REPORT, WHATS_NEW};

use crate::{
    calendar,
    gemini::Adding,
    login_item,
    meetings_window::{self, Wish, field::TextField, wish},
    mic::{self, Microphone},
    onboarding::{self, MICROPHONE_SETTINGS, open_settings},
    quieter, settings,
    shortcut::recording::{Asking, Look},
    system_audio, text_box, updates, word_list,
};
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, ListAlignment, ListState, ScrollHandle,
    Subscription, Window, point, prelude::*, px,
};
use licences::{Licence, Piece};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
use voice_core::{
    Language,
    handsfree::in_word,
    onboarding::{Checks, Permission},
    output::Format,
    settings::Settings,
    words::Word,
};

/// Long enough for "Hey Loudpaper", short enough to say in one breath.
const LONGEST_WAKE_WORD: usize = 24;
const LONGEST_WORD: usize = 200;
const LONGEST_SEARCH: usize = 60;
/// How long a setting that was found stays lit.
const LIT_FOR: Duration = Duration::from_millis(2200);
/// How often it looks at what changes outside the app: permissions, microphones, the word list.
const LOOK_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Dictation,
    /// The microphone, other sound during a dictation, and Loudpaper's own.
    Sound,
    Meetings,
    Words,
    /// Letters in each app, from the Dictation page.
    Apps,
    /// What Loudpaper and everything in it is licensed under, from the General page.
    Licences,
    /// One of those, to read.
    Licence(Licence),
}

/// Whose letters are being chosen: every app's, or one's that has its own.
type App = Option<String>;

/// The list that's open.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choosing {
    Look,
    /// How long a meeting's sound is kept.
    MeetingAudio,
    /// How long before a meeting it's offered to join it.
    Remind,
    Microphone,
    /// What happens to other sound during a dictation.
    OtherSound,
    QuietTo,
    Languages,
    /// The model that reads English.
    English,
    /// The key held to talk.
    TalkKey,
    /// Who tidies a dictation.
    Tidy,
    Letters(Language, App),
    /// An app to give its own letters, of those open now.
    NewApp(Vec<String>),
}

/// Where a click in the side goes, for the window to show.
pub enum Went {
    /// What it did before Settings.
    Back,
    /// One of the pages here.
    Here,
    /// Connecting AI apps, a page of the window's own.
    ToAiApps,
}

pub struct Preferences {
    page: Page,
    /// What the window showed before: "Home".
    back_to: String,
    saved: Settings,
    /// `settings::saved()` as of when they were read.
    read: u64,
    looked: Instant,
    microphones: Vec<Microphone>,
    /// The Mac's own choice of them.
    default_microphone: Option<Microphone>,
    /// What sound comes out of, and whether its volume can be changed.
    speaker: quieter::Out,
    checks: Checks,
    /// System audio: 0 allowed, 1 turned off, 2 not asked yet.
    other_side: i64,
    at_login: Option<login_item::State>,
    calendar: Permission,
    news: updates::News,
    words: Vec<Word>,
    choosing: Option<Choosing>,
    /// They're pressing a key of their own to talk with.
    asking: Option<Asking>,
    wake_word: Entity<TextField>,
    new_word: Entity<TextField>,
    /// What's looked for in Settings, and which of those found is chosen.
    search: Entity<TextField>,
    chosen: usize,
    /// Since when a setting that was found is lit.
    lit: Option<Instant>,
    /// Giving their own Gemini key.
    adding: Adding,
    /// Their own Claude or Codex, being tried for the summaries.
    trying: Option<crate::own_ai::Trying>,
    /// Why something asked for didn't happen.
    problem: Option<String>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The licence being read, and how far.
    reading: Rc<Vec<Piece>>,
    reading_scroll: ListState,
    _watching: Vec<Subscription>,
}

impl EventEmitter<Went> for Preferences {}

impl Focusable for Preferences {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Preferences {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wake_word = cx.new(|cx| TextField::bare(LONGEST_WAKE_WORD, "", cx));
        let new_word = cx.new(|cx| TextField::bare(LONGEST_WORD, "Add a name or word", cx));
        let search = cx.new(|cx| TextField::bare(LONGEST_SEARCH, "Search settings", cx));
        let typed = wake_word.read(cx).focus_handle(cx);
        let watching = vec![
            cx.on_blur(&typed, window, |this, window, cx| this.save_wake_word(window, cx)),
            cx.observe(&new_word, |_, _, cx| cx.notify()),
            cx.observe(&search, |this, _, cx| {
                this.chosen = 0;
                cx.notify();
            }),
        ];
        let saved = settings::load();
        wake_word.update(cx, |field, cx| field.fill(&saved.wake_word, window, cx));
        Self {
            page: Page::General,
            back_to: "Home".into(),
            saved,
            read: settings::saved(),
            looked: Instant::now(),
            microphones: Vec::new(),
            default_microphone: None,
            speaker: quieter::Out::Works,
            checks: onboarding::checks(),
            other_side: system_audio::permission(),
            at_login: None,
            calendar: calendar::permission(),
            news: updates::news(),
            words: Vec::new(),
            choosing: None,
            asking: None,
            wake_word,
            new_word,
            search,
            chosen: 0,
            lit: None,
            adding: Adding::No,
            trying: None,
            problem: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            reading: Rc::default(),
            reading_scroll: ListState::new(0, ListAlignment::Top, px(400.)),
            _watching: watching,
        }
    }

    /// What the way back out of Settings is called.
    pub fn goes_back_to(&mut self, name: String) {
        self.back_to = name;
    }

    pub fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.save_wake_word(window, cx);
        self.page = page;
        self.choosing = None;
        self.lit = None;
        find::put_out();
        if self.adding != Adding::Checking {
            self.adding = Adding::No;
        }
        self.problem = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.reading = Rc::new(if let Page::Licence(licence) = page { licence.pieces() } else { Vec::new() });
        // its title comes first
        self.reading_scroll.reset(self.reading.len() + 1);
        window.focus(&self.focus, cx);
        self.look_outside();
        cx.notify();
    }

    /// Shows one of [`SETTINGS`]: its page, scrolled to it, lit for a moment.
    pub fn show(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |field, cx| field.clear(window, cx));
        let Some(page) = SETTINGS[n].page else { return cx.emit(Went::ToAiApps) };
        cx.emit(Went::Here);
        self.go(page, window, cx);
        find::light(n, &self.scroll);
        self.lit = Some(Instant::now());
    }

    /// The keys of the box to look for a setting in.
    fn search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.search.read(cx);
        let held = &event.keystroke.modifiers;
        if field.is_composing() || held.platform || held.control || held.alt {
            return;
        }
        let found = matching(field.text());
        match event.keystroke.key.as_str() {
            "down" => self.chosen = (self.chosen + 1).min(found.len().saturating_sub(1)),
            "up" => self.chosen = self.chosen.saturating_sub(1),
            "enter" => match found.get(self.chosen) {
                Some(n) => self.show(*n, window, cx),
                None => return,
            },
            "escape" if !field.text().is_empty() => self.search.update(cx, |field, cx| field.clear(window, cx)),
            "escape" => window.focus(&self.focus, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Goes back from a page opened from another one here; false when there's none to go back to.
    pub fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let to = match self.page {
            Page::Apps => Page::Dictation,
            Page::Licences => Page::General,
            Page::Licence(_) => Page::Licences,
            _ => return false,
        };
        self.go(to, window, cx);
        true
    }

    /// Called often while it's shown: what was changed elsewhere shows here.
    pub fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Asking::look(&mut self.asking, window.is_window_active() && self.page == Page::Dictation) {
            Look::Same => {}
            Look::Changed => cx.notify(),
            Look::Chosen(key) => self.change(cx, |s| s.talk_key = key),
        }
        if self.lit.take_if(|since| since.elapsed() >= LIT_FOR).is_some() {
            find::put_out();
            cx.notify();
        }
        if self.news != updates::news() {
            self.news = updates::news();
            cx.notify();
        }
        if self.read != settings::saved() {
            self.read = settings::saved();
            self.saved = settings::load();
            if !self.wake_word.read(cx).focus_handle(cx).is_focused(window) {
                self.wake_word.update(cx, |field, cx| field.fill(&self.saved.wake_word, window, cx));
            }
            cx.notify();
        }
        if self.looked.elapsed() >= LOOK_EVERY && self.look_outside() {
            cx.notify();
        }
    }

    /// Reads what changes outside the app; whether any of it did.
    fn look_outside(&mut self) -> bool {
        self.looked = Instant::now();
        let mut changed = false;
        fn set<T: PartialEq>(now: &mut T, new: T, changed: &mut bool) {
            *changed |= *now != new;
            *now = new;
        }
        match self.page {
            Page::General => {
                set(&mut self.checks, onboarding::checks(), &mut changed);
                set(&mut self.other_side, system_audio::permission(), &mut changed);
                set(&mut self.at_login, login_item::state(), &mut changed);
            }
            Page::Dictation => set(&mut self.checks, onboarding::checks(), &mut changed),
            Page::Sound => {
                set(&mut self.microphones, mic::all(), &mut changed);
                set(&mut self.default_microphone, mic::the_default(), &mut changed);
                set(&mut self.speaker, quieter::out(), &mut changed);
            }
            Page::Words => set(&mut self.words, word_list::load(), &mut changed),
            Page::Meetings => set(&mut self.calendar, calendar::permission(), &mut changed),
            Page::Apps | Page::Licences | Page::Licence(_) => {}
        }
        changed
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        // the latest file, so nothing changed elsewhere is lost
        let mut saved = settings::load();
        change(&mut saved);
        self.problem = settings::save(&saved).err().map(|error| format!("Couldn’t save it: {error}"));
        if self.problem.is_none() {
            self.saved = saved;
        }
        cx.notify();
    }

    fn choose(&mut self, what: Choosing, cx: &mut Context<Self>) {
        self.choosing = if self.choosing.as_ref() == Some(&what) { None } else { Some(what) };
        cx.notify();
    }

    /// The app changes it, for a meeting going on too.
    fn use_microphone(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.choosing = None;
        self.saved.microphone = name.clone();
        wish(Wish::Use(name));
        cx.notify();
    }

    /// The last one chosen stays when clicked: there is always a language to read in.
    fn toggle_language(&mut self, language: Language, cx: &mut Context<Self>) {
        let mut languages = self.saved.languages().to_vec();
        match languages.iter().position(|l| *l == language) {
            Some(at) => drop(languages.remove(at)),
            None => languages.push(language),
        }
        self.change(cx, |s| s.set_languages(&languages));
    }

    fn set_letters(&mut self, language: Language, app: App, format: Format, cx: &mut Context<Self>) {
        self.choosing = None;
        self.change(cx, |s| {
            let (bangla, hindi) = match &app {
                None => (&mut s.output.bangla, &mut s.output.hindi),
                Some(app) => match s.output.apps.iter_mut().find(|a| a.app == *app) {
                    Some(own) => (&mut own.bangla, &mut own.hindi),
                    None => return,
                },
            };
            *(if language == Language::Bangla { bangla } else { hindi }) = format;
        });
    }

    fn choose_app(&mut self, cx: &mut Context<Self>) {
        let mut open = text_box::open_apps();
        open.retain(|name| !self.saved.output.apps.iter().any(|a| a.app == *name));
        self.choosing =
            if matches!(self.choosing, Some(Choosing::NewApp(_))) { None } else { Some(Choosing::NewApp(open)) };
        cx.notify();
    }

    /// Keeps the wake word typed, or puts back the one there was when there's nothing to say in it.
    fn save_wake_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed: String =
            self.wake_word.read(cx).text().chars().filter(|c| (in_word(*c) && !c.is_numeric()) || *c == ' ').collect();
        let word = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        if !word.is_empty() && word != self.saved.wake_word {
            self.change(cx, |s| s.wake_word = word);
        }
        self.wake_word.update(cx, |field, cx| field.fill(&self.saved.wake_word, window, cx));
    }

    fn add_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.new_word.read(cx).text().trim().to_string();
        if typed.is_empty() {
            return;
        }
        if !typed.chars().any(char::is_alphanumeric) {
            self.problem = Some("Type a name or word first.".into());
            return cx.notify();
        }
        match word_list::add_typed(&typed) {
            Ok(added) => {
                self.problem = (!added).then(|| "That’s on your list already.".into());
                self.new_word.update(cx, |field, cx| field.clear(window, cx));
            }
            Err(error) => self.problem = Some(format!("Couldn’t add it: {error}")),
        }
        self.words = word_list::load();
        cx.notify();
    }

    fn remove_word(&mut self, spelling: &str, cx: &mut Context<Self>) {
        self.problem = word_list::remove(spelling).err().map(|error| format!("Couldn’t remove it: {error}"));
        self.words = word_list::load();
        cx.notify();
    }

    fn open_at_login(&mut self, on: bool, cx: &mut Context<Self>) {
        self.problem = login_item::set(on)
            .err()
            .map(|error| format!("{} didn’t change it: {error}", if cfg!(windows) { "Windows" } else { "macOS" }));
        self.at_login = login_item::state();
        cx.notify();
    }

    fn allow_microphone(&mut self) {
        match self.checks.microphone {
            Permission::NotAsked => mic::ask(),
            _ => open_settings(MICROPHONE_SETTINGS),
        }
    }

    fn allow_calendar(&mut self, cx: &mut Context<Self>) {
        self.change(cx, |s| s.show_calendar = true);
        match self.calendar {
            Permission::NotAsked => calendar::ask(),
            _ => open_settings(calendar::SETTINGS),
        }
    }

    fn allow_pasting(&mut self) {
        crate::onboarding::let_it_paste();
    }

    fn show_notes_folder(&mut self, cx: &mut Context<Self>) {
        let shown = meetings_window::folder().ok_or(std::io::ErrorKind::NotFound.into()).and_then(|folder| {
            std::fs::create_dir_all(&folder)?;
            std::process::Command::new(crate::onboarding::OPENER).arg(folder).status()
        });
        self.problem = shown.err().map(|error| format!("Couldn’t open it: {error}"));
        cx.notify();
    }

    /// What it doesn't use, the window does: Escape with nothing open goes back.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = &event.keystroke.modifiers;
        let typing = [&self.wake_word, &self.new_word].map(|field| {
            let field = field.read(cx);
            (field.focus_handle(cx).is_focused(window), field.is_composing())
        });
        if held.platform || held.control || held.alt || typing.iter().any(|(_, composing)| *composing) {
            return;
        }
        let [(in_wake_word, _), (in_new_word, _)] = typing;
        match event.keystroke.key.as_str() {
            "escape" if self.choosing.take().is_some() => {}
            "escape" if in_wake_word => {
                // first what there was, or leaving the field saves it
                self.wake_word.update(cx, |field, cx| field.fill(&self.saved.wake_word, window, cx));
                window.focus(&self.focus, cx);
            }
            "escape" if in_new_word => {
                self.new_word.update(cx, |field, cx| field.clear(window, cx));
                window.focus(&self.focus, cx);
            }
            "enter" if in_wake_word => {
                self.save_wake_word(window, cx);
                window.focus(&self.focus, cx);
            }
            "enter" if in_new_word => self.add_word(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
