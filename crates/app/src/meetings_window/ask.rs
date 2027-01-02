// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! The Ask page: one box to type or say a question in, who answers it, and the chats before, which open again to go on
//! with. They're kept by [`crate::chats`]. Beside a meeting or a folder, the last chat about it is there too.

use super::{
    MeetingsWindow, Open, Page, Scope,
    ai::app_sign,
    notes::{Meeting, When},
    pages::column,
    parts::{button_with, chip, focus_on, quiet, still, tip, title, written_with},
    say::MicBox,
    suggested,
    to_do::stem,
    weave,
};
use crate::scroll_bar::scroll_bar;
use crate::{
    ai_apps::{self, APPS, App},
    chats::{About, Chat, Chats, Reply, Source, Turn},
    look::{
        CARD, CLAY, EDGE, FIELD, HAIRLINE, INK, INK_BODY, INK_QUIET, Icon, LINE, LINE_POINTED, PAGE, Press, SOFT,
        VOICE, YOURS, app_icon, icon, rgb, rgba,
    },
    own_ai,
};
use gpui::{
    AnyElement, Context, Div, Focusable, FontWeight, KeyDownEvent, MouseButton, ScrollHandle, SharedString, Stateful,
    Window, div, prelude::*, px,
};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use voice_core::settings::OwnAi;

/// How long a deleted chat can be put back.
const UNDO_FOR: Duration = Duration::from_secs(6);
/// A question longer than this many points high is scrolled.
const TALLEST: f32 = 132.;

type Cx<'a> = Context<'a, MeetingsWindow>;

/// A question's chat and place in it, by which of their own AI apps it's answered if it's one, and since when.
type Waiting = (u64, usize, Option<OwnAi>, Instant);

/// The questions being answered, as their chat and place in it, and by which of their own AI apps if it's one: a window opened meanwhile says so too.
static WAITING: Mutex<Vec<Waiting>> = Mutex::new(Vec::new());

/// What's written so far of the answers being written, by their chat and place in it.
static SO_FAR: Mutex<Vec<((u64, usize), String)>> = Mutex::new(Vec::new());

/// What the window holds of what was asked.
pub(super) struct Answers {
    pub chats: Chats,
    /// The one open: on the Ask page, or beside a meeting or a folder.
    pub chat: Option<u64>,
    /// The one that was open on the Ask page when they went to a meeting from it.
    pub left: Option<u64>,
    by: By,
    /// Why some weren't answered, by their chat and place in it. Not kept: they can ask again.
    failed: Vec<((u64, usize), String)>,
    /// When a chat was deleted that can still be put back.
    deleted: Option<Instant>,
    pub question_scroll: ScrollHandle,
}

impl Answers {
    pub fn new() -> Self {
        Self {
            chats: Chats::load(),
            chat: None,
            left: None,
            by: By::Loudpaper,
            failed: Vec::new(),
            deleted: None,
            question_scroll: ScrollHandle::new(),
        }
    }

    /// Asked from somewhere that doesn't say who answers: Loudpaper does.
    pub fn by_loudpaper(&mut self) {
        self.by = By::Loudpaper;
    }

    fn waits(id: u64, turn: usize, by: Option<OwnAi>) {
        Self::came(id, turn);
        if let Ok(mut waiting) = WAITING.lock() {
            waiting.push((id, turn, by, Instant::now()));
        }
    }

    fn came(id: u64, turn: usize) {
        if let Ok(mut waiting) = WAITING.lock() {
            waiting.retain(|(of, at, ..)| (*of, *at) != (id, turn));
        }
        Self::wrote(id, turn, "");
    }

    /// Keeps what's written so far of an answer: nothing, for "".
    fn wrote(id: u64, turn: usize, text: &str) {
        if let Ok(mut so_far) = SO_FAR.lock() {
            so_far.retain(|(of, _)| *of != (id, turn));
            if !text.trim().is_empty() {
                so_far.push(((id, turn), text.to_string()));
            }
        }
    }

    fn so_far(id: u64, turn: usize) -> Option<String> {
        let so_far = SO_FAR.lock().ok()?;
        so_far.iter().find(|(of, _)| *of == (id, turn)).map(|(_, text)| text.clone())
    }

    /// Whether it's still being answered, by whom, and since when.
    fn waiting(id: u64, turn: usize) -> Option<(Option<OwnAi>, Instant)> {
        let waiting = WAITING.lock().ok()?;
        waiting.iter().find(|(of, at, ..)| (*of, *at) == (id, turn)).map(|(_, _, by, since)| (*by, *since))
    }

    /// Whether something in the chat that's open is still being answered.
    pub fn is_answering(&self) -> bool {
        let Some(chat) = self.chat else { return false };
        WAITING.lock().is_ok_and(|waiting| waiting.iter().any(|one| one.0 == chat))
    }

    /// Called often: a chat deleted a while ago can't be put back any more. True if so.
    pub fn sweep(&mut self) -> bool {
        let late = self.deleted.take_if(|at| at.elapsed() >= UNDO_FOR).is_some();
        if late {
            self.chats.forget_deleted();
        }
        late
    }
}

/// Who answers what's asked on the Ask page. Another one needs its lines here, and a way to answer in
/// [`MeetingsWindow::ask`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    Loudpaper,
    /// Their own Claude or Codex, run for the one question: its answer is shown here.
    Own(OwnAi),
    /// It opens there, and so does its answer.
    App(App),
}

impl By {
    /// Who answers here: Loudpaper, or the one of theirs they chose.
    fn here() -> Self {
        own_ai::answers_by().map_or(Self::Loudpaper, Self::Own)
    }

    /// As it's kept with a chat: none when it's answered here. An app this version doesn't know can't be asked again.
    fn of(chat: &Chat) -> Option<Self> {
        match &chat.app {
            None => Some(Self::here()),
            Some(name) => APPS.into_iter().find(|app| app.name() == name).map(Self::App),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Loudpaper => "Loudpaper",
            Self::Own(ai) => own_ai::app(ai).name(),
            Self::App(app) => app.name(),
        }
    }

    pub fn sign(self, size: f32) -> AnyElement {
        match self {
            Self::Loudpaper => app_icon(size).into_any_element(),
            Self::Own(ai) => app_sign(own_ai::app(ai), size),
            Self::App(app) => app_sign(app, size),
        }
    }

    /// Where the question goes, and so what leaves this Mac: one short line.
    fn says(self, gemini: bool) -> String {
        match self {
            Self::Loudpaper if gemini => "Goes to Google, and can be wrong".into(),
            Self::Loudpaper => "Stays on this Mac, and can be wrong".into(),
            Self::Own(ai) => format!("Goes to {}, and can be wrong", own_ai::company(ai)),
            Self::App(app) if app.can_be_asked() => format!("Opens {}, which reads your notes there", app.name()),
            Self::App(app) => format!("Copies it to paste in {}, which reads your notes", app.name()),
        }
    }

    /// The same in a few words.
    pub fn where_to(self, gemini: bool) -> String {
        match self {
            Self::Loudpaper if gemini => "Goes to Google, with your key".into(),
            Self::Loudpaper => "Stays on this Mac".into(),
            Self::Own(ai) => format!("Goes to {}, with your sign-in", own_ai::company(ai)),
            Self::App(app) if app.can_be_asked() => format!("Opens {}, and answers there", app.name()),
            Self::App(app) => format!("Copies it to paste in {}", app.name()),
        }
    }

    /// What a question asked there says, in place of an answer.
    fn answer_is_there(name: &str) -> String {
        format!("You asked this in {name}, so the answer is there.")
    }

    /// Questions that suit it: about `meeting`, the last one, and `person` in it.
    fn examples(self, meeting: Option<&str>, person: Option<&str>) -> Vec<String> {
        let about = |start: &str| meeting.map(|title| format!("{start} “{title}”"));
        match self {
            Self::Loudpaper | Self::Own(_) => ["What did I agree to do this week?".to_string()]
                .into_iter()
                .chain(person.map(|name| format!("What did {name} say last time?")))
                .chain(["Sum up this week".to_string()])
                .collect(),
            Self::App(App::Claude | App::Gemini) => about("Write the follow-up email from")
                .into_iter()
                .chain(about("Make a project plan from"))
                .chain(["What did I promise, and to whom?".to_string()])
                .collect(),
            Self::App(_) => about("Build what we agreed in")
                .into_iter()
                .chain(["Which bugs came up this week?".to_string(), "List what we decided this week".to_string()])
                .collect(),
        }
    }
}

/// "Today", "Yesterday", "This week", "Last week", then by month.
fn day(at: Option<When>, today: Option<When>) -> String {
    let Some(at) = at else { return "Before".into() };
    match at.day_name(today).as_str() {
        // the clock may have gone back
        "Today" | "Tomorrow" => "Today".into(),
        "Yesterday" => "Yesterday".into(),
        _ => at.week_name(today),
    }
}

/// "2:12 PM, 2 questions", "Tue 22 Dec, asked in Claude"
fn about_chat(chat: &Chat, today: Option<When>) -> String {
    let when = chat.at.map(|at| match at.short_day(today).as_str() {
        "Today" | "Yesterday" | "Tomorrow" => at.clock(),
        day => day.to_string(),
    });
    let what = match (&chat.app, chat.turns.len()) {
        (Some(name), _) => format!("asked in {name}"),
        (None, 1) => "1 question".into(),
        (None, many) => format!("{many} questions"),
    };
    let about = match &chat.about {
        About::All => None,
        About::Folder(name) => Some(name.replace('/', " / ")),
        About::Meeting(_) => chat.title.clone(),
    };
    [when, Some(what), about].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// The questions before the `turn`th with their answers, for it to be read with.
fn before(chat: &Chat, turn: usize) -> Vec<(String, String)> {
    let answered = |turn: &Turn| Some((turn.question.clone(), turn.reply.as_ref()?.text.clone()));
    chat.turns.iter().take(turn).filter_map(answered).collect()
}

fn stem_of(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

impl MeetingsWindow {
    /// The chat open on this page.
    pub(super) fn open_chat(&self) -> Option<&Chat> {
        self.answers.chat.and_then(|id| self.answers.chats.get(id))
    }

    /// The chat a page opens with: beside a meeting or a folder, the last about it.
    pub(super) fn chat_for_page(&self) -> Option<u64> {
        let about = match &self.page {
            Page::Meeting(path) => About::Meeting(stem_of(path)),
            Page::Folder(name) => About::Folder(name.clone()),
            _ => return None,
        };
        self.answers.chats.last_about(&about).map(|chat| chat.id)
    }

    /// Shows a chat of the list, or with None the list.
    pub(super) fn show_chat(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Cx) {
        self.drop_mic();
        self.problem = None;
        self.answers.chat = id;
        if let Some(by) = self.open_chat().and_then(By::of) {
            self.answers.by = by;
        }
        self.question.update(cx, |field, cx| field.clear(window, cx));
        match id {
            Some(_) => self.to_last_answer(),
            None if self.page == Page::Ask => self.scroll.set_offset(Default::default()),
            None => {}
        }
        let to = if self.can_ask() { self.question.read(cx).focus_handle(cx) } else { self.focus.clone() };
        window.focus(&to, cx);
        cx.notify();
    }

    /// What a question asked here is about, and the title of that meeting.
    fn asks_about(&self) -> (About, Option<String>) {
        match &self.page {
            Page::Meeting(path) => (About::Meeting(stem_of(path)), self.meeting_in(path).map(Meeting::title)),
            Page::Folder(name) => (About::Folder(name.clone()), None),
            Page::Ask => self.open_chat().map_or((About::All, None), |chat| (chat.about.clone(), chat.title.clone())),
            _ => (About::All, None),
        }
    }

    fn meeting_named(&self, name: &str) -> Option<&Meeting> {
        self.meetings.iter().find(|meeting| stem(meeting) == name)
    }

    /// Where to look for it; None once that's deleted.
    fn scope_of(&self, about: &About) -> Option<Scope> {
        match about {
            About::All => Some(Scope::All(self.root.clone())),
            About::Folder(name) => {
                self.folders.iter().any(|folder| folder.name == *name).then(|| Scope::Folder(self.root.join(name)))
            }
            About::Meeting(name) => self.meeting_named(name).map(|meeting| Scope::Meeting(meeting.path.clone())),
        }
    }

    /// The chat open can be gone on with: what it's about is still there.
    pub(super) fn can_go_on_chatting(&self) -> bool {
        self.open_chat().is_none_or(|chat| self.scope_of(&chat.about).is_some())
    }

    /// Who answers a question asked on this page: another app only on Home and the Ask page, about all of
    /// them.
    pub(super) fn by(&self) -> By {
        match self.answers.by {
            By::App(app)
                if matches!(self.page, Page::Home | Page::Ask)
                    && self.asks_about().0 == About::All
                    && self.is_connected(app) =>
            {
                By::App(app)
            }
            _ => By::here(),
        }
    }

    pub(super) fn ask_typed(&mut self, window: &mut Window, cx: &mut Cx) {
        let question = self.question.read(cx).text().to_string();
        self.ask(&question, window, cx);
    }

    pub(super) fn ask(&mut self, question: &str, window: &mut Window, cx: &mut Cx) {
        let question = question.trim().to_string();
        if question.is_empty() {
            return;
        }
        match self.page {
            Page::Meeting(_) | Page::Folder(_) => self.open_asking(),
            Page::Ask => self.drop_mic(),
            // these answers have a page of their own
            _ => {
                // Home says who answers
                let by = if self.page == Page::Home { self.answers.by } else { By::Loudpaper };
                self.go(Page::Ask, window, cx);
                self.answers.by = by;
            }
        }
        self.problem = None;
        self.question.update(cx, |field, cx| field.clear(window, cx));
        window.focus(&self.question.read(cx).focus_handle(cx), cx);
        let (by, (about, title)) = (self.by(), self.asks_about());
        let app = match by {
            By::Loudpaper | By::Own(_) => None,
            By::App(app) => Some(app.name().to_string()),
        };
        // asked of somebody else, it's another chat
        let on = self.open_chat().filter(|chat| chat.app == app && chat.about == about).map(|chat| chat.id);
        let turns = vec![Turn { question: question.clone(), reply: None }];
        let (id, saved) = self.answers.chats.ask(on, Chat { id: 0, at: When::now(), app, about, title, turns });
        self.answers.chat = Some(id);
        self.chat_kept(saved);
        match by {
            By::Loudpaper | By::Own(_) => {
                let turn = self.answers.chats.get(id).map_or(0, |chat| chat.turns.len() - 1);
                self.answer(id, turn, cx);
            }
            By::App(app) => self.ask_with(app, &ai_apps::question(&question), cx),
        }
        self.to_last_answer();
        cx.notify();
    }

    fn chat_kept(&mut self, saved: std::io::Result<()>) {
        if let Err(error) = saved {
            self.problem = Some(format!("Couldn’t save your chats: {error}"));
        }
    }

    /// Has a question of a chat answered here: by this Mac, Gemini, or their own Claude or Codex, as they chose.
    fn answer(&mut self, id: u64, turn: usize, cx: &mut Cx) {
        let Some(chat) = self.answers.chats.get(id) else { return };
        let Some(question) = chat.turns.get(turn).map(|turn| turn.question.clone()) else { return };
        let (before, scope) = (before(chat, turn), self.scope_of(&chat.about));
        let Some(scope) = scope else { return };
        self.answers.failed.retain(|(of, _)| *of != (id, turn));
        let own = own_ai::answers_by();
        let by = own.map(|ai| own_ai::name(ai).to_string());
        Answers::waits(id, turn, own);
        let backend = self.backend.clone();
        // the real one reads every note, and may take a while: the window stays usable meanwhile
        let asking = cx
            .background_executor()
            .spawn(async move { backend.ask(&question, &before, scope, &|text| Answers::wrote(id, turn, text)) });
        cx.spawn(async move |this, cx| {
            let mut reply = Some(asking.await);
            Answers::came(id, turn);
            let (again, late) = (by.clone(), by.clone());
            let here = this.update(cx, |this, cx| {
                if let Some(reply) = reply.take() {
                    this.answered(id, turn, reply, by, cx);
                }
            });
            if here.is_ok() {
                return;
            }
            // that window was closed meanwhile: to the one opened since, or to the file for the next
            cx.update(|cx| {
                let window = cx.try_global::<Open>().and_then(|open| open.window);
                let there = window.map(|window| {
                    window.update(cx, |this, _, cx| {
                        if let Some(reply) = reply.take() {
                            this.answered(id, turn, reply, again, cx);
                        }
                    })
                });
                if there.is_none_or(|there| there.is_err())
                    && let Some(Ok((text, sources))) = reply.take()
                {
                    let from = sources.iter().map(|path| Source { meeting: stem_of(path), title: title_in(path) });
                    let reply = Reply { text, from: from.collect(), by: late };
                    if let Err(error) = Chats::load().answered(id, turn, reply) {
                        eprintln!("chats: {error}");
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn answered(
        &mut self,
        id: u64,
        turn: usize,
        reply: Result<(String, Vec<PathBuf>), String>,
        by: Option<String>,
        cx: &mut Cx,
    ) {
        match reply {
            Ok((text, sources)) => {
                let title = |path: &PathBuf| self.meeting_in(path).map_or_else(|| stem_of(path), Meeting::title);
                let from = sources.iter().map(|path| Source { meeting: stem_of(path), title: title(path) }).collect();
                let saved = self.answers.chats.answered(id, turn, Reply { text, from, by });
                self.chat_kept(saved);
            }
            Err(why) => self.answers.failed.push(((id, turn), why)),
        }
        if self.answers.chat == Some(id) {
            self.to_last_answer();
        }
        cx.notify();
    }

    /// Asks it once more: here, or in the app it was asked in.
    fn ask_again(&mut self, id: u64, turn: usize, cx: &mut Cx) {
        let Some(chat) = self.answers.chats.get(id) else { return };
        match (By::of(chat), chat.turns.get(turn)) {
            (Some(By::App(app)), Some(turn)) => {
                let question = ai_apps::question(&turn.question);
                self.ask_with(app, &question, cx);
            }
            (Some(By::Loudpaper | By::Own(_)), _) => self.answer(id, turn, cx),
            _ => {}
        }
    }

    /// Has this one answer from now on.
    pub(super) fn answered_by(&mut self, by: By, cx: &mut Cx) {
        self.answers.by = by;
        match by {
            By::Loudpaper => self.answer_by(None, cx),
            By::Own(ai) => self.answer_by(Some(ai), cx),
            By::App(_) => cx.notify(),
        }
    }

    fn delete_chat(&mut self, id: u64, cx: &mut Cx) {
        let saved = self.answers.chats.delete(id);
        self.answers.deleted = saved.is_ok().then(Instant::now);
        self.chat_kept(saved);
        cx.notify();
    }

    fn undo_delete(&mut self, cx: &mut Cx) {
        self.answers.deleted = None;
        let saved = self.answers.chats.undo();
        self.chat_kept(saved);
        cx.notify();
    }

    /// The keys the question field leaves to the window; Return before the field has it, which would begin a line.
    pub(super) fn question_first(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Cx) {
        if event.keystroke.key == "enter"
            && !event.keystroke.modifiers.shift
            && self.question.read(cx).focus_handle(cx).is_focused(window)
        {
            self.question_key(event, window, cx);
        }
    }

    /// Where the question is typed: as many lines as it has, up to a few. While they say it, their voice.
    pub(super) fn question_words(&self, hint: &'static str, cx: &mut Cx) -> AnyElement {
        if self.listens_in(MicBox::Question) {
            return self.hearing(hint, cx).into_any_element();
        }
        div()
            .id("question")
            .track_scroll(&self.answers.question_scroll)
            .flex_1()
            .min_w_0()
            .max_h(px(TALLEST))
            .overflow_y_scroll()
            .child(self.question.clone())
            .into_any_element()
    }

    /// Asks what's typed; while they're saying it, once they've been heard.
    pub(super) fn send_button(&self, size: f32, cx: &mut Cx) -> Stateful<Div> {
        let hears = self.listens_in(MicBox::Question);
        // listening, there's something to send
        let empty = self.question.read(cx).text().trim().is_empty() && !hears;
        let what = match self.by() {
            By::Loudpaper => "Ask",
            By::Own(OwnAi::Claude) => "Ask your Claude",
            By::Own(OwnAi::Codex) => "Ask your Codex",
            By::App(App::Claude) => "Ask in Claude",
            By::App(App::ClaudeCode) => "Ask in Claude Code",
            By::App(App::Codex) => "Ask in Codex",
            By::App(App::Cursor) => "Ask in Cursor",
            By::App(_) => "Copy the question",
        };
        div()
            .id("ask")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(size))
            .rounded_full()
            .bg(rgb(INK))
            .tooltip(tip(if empty { "Type or say a question first" } else { what }))
            .when(empty, |d| d.opacity(0.4))
            .when(!empty, |d| {
                d.press().on_click(cx.listener(|this, _, window, cx| match this.listens_in(MicBox::Question) {
                    true => this.stop_mic(true, cx),
                    false => this.ask_typed(window, cx),
                }))
            })
            .child(icon(Icon::Arrow, 15., PAGE))
    }

    /// Everyone who could answer what's asked on this page; none when there's no choice.
    pub(super) fn who_there(&self) -> Vec<By> {
        let (by, all) = (self.by(), self.asks_about().0 == About::All);
        let own: Vec<OwnAi> = OwnAi::ALL.into_iter().filter(|ai| self.ai.has(own_ai::app(*ai))).collect();
        let mut who = vec![By::Loudpaper];
        who.extend(own.iter().copied().map(By::Own));
        // one that answers here needn't be opened for it
        let elsewhere = self.ai.connected().filter(|app| all && !own.iter().any(|ai| own_ai::app(*ai) == *app));
        who.extend(elsewhere.map(By::App));
        // the one chosen may be gone since
        if !who.contains(&by) {
            who.push(by);
        }
        if who.len() == 1 {
            who.clear();
        }
        who
    }

    /// The box of the Ask page: the question, who answers it, the mic and send.
    fn ask_box(&self, placeholder: &'static str, wide: f32, cx: &mut Cx) -> Div {
        self.question.update(cx, |field, _| field.set_placeholder(placeholder));
        let hears = self.listens_in(MicBox::Question);
        let edge = if hears { rgb(VOICE) } else { rgb(EDGE) };
        let by = self.by();
        let chatting = self.open_chat().is_some();
        let all = self.asks_about().0 == About::All;
        let who = self.who_button(self.who_there(), by, chatting, false, cx);
        // nobody else yet: how there could be, where there's room to say it
        let connect = (all && wide >= 620. && !self.ai.any()).then(|| {
            div()
                .id("connect-to-ask")
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(rgb(CLAY))
                .press()
                .hover(|style| style.text_color(rgb(INK)))
                .on_click(cx.listener(|this, _, window, cx| this.go(Page::AiApps, window, cx)))
                .child("Use other AI apps")
        });
        // one line, cut short in a narrow window: the list says it too
        let says = quiet(by.says(crate::gemini::chosen())).text_size(px(13.));
        let says = (wide >= 400.).then(|| div().flex_1().min_w_0().child(says.truncate()));
        let ends = div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .child(self.mic_in(MicBox::Question, cx).size(px(34.)))
            .child(self.send_button(34., cx));
        let words = div()
            .flex()
            .min_h(px(46.))
            .text_size(px(16.))
            .line_height(px(22.))
            .child(self.question_words("Return stops. Look it over, then Return asks.", cx));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(18.))
            .bg(rgb(FIELD))
            .border_1()
            .border_color(edge)
            .cursor_text()
            // anywhere in the box
            .on_mouse_down(MouseButton::Left, focus_on(&self.question, cx))
            .capture_key_down(cx.listener(Self::question_first))
            .on_key_down(cx.listener(Self::question_key))
            .child(words)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .children(who)
                            .children(connect)
                            .children(says),
                    )
                    .child(ends),
            )
    }

    /// The questions of a chat, and what came of each.
    pub(super) fn turns(&self, chat: &Chat, cx: &mut Cx) -> Vec<AnyElement> {
        let turns = chat.turns.iter().enumerate();
        turns.map(|(n, turn)| self.turn(chat, n, turn, cx).into_any_element()).collect()
    }

    fn turn(&self, chat: &Chat, n: usize, turn: &Turn, cx: &mut Cx) -> Div {
        let (id, key) = (chat.id, chat.id as usize * 1_000 + n);
        let asked = div()
            .max_w(gpui::relative(0.82))
            .px(px(14.))
            .py(px(8.))
            .rounded(px(18.))
            .bg(rgba(YOURS))
            .text_size(px(14.))
            .line_height(px(20.))
            .child(turn.question.clone());
        let says = |text: String, again: Option<String>, cx: &mut Cx| {
            let again = again.map(|label| {
                button_with("again", icon(Icon::Again, 14., INK_BODY).into_any_element(), label)
                    .id(("again", key))
                    .border_1()
                    .border_color(rgba(LINE))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_again(id, n, cx)))
            });
            let text = quiet(text).line_height(px(20.));
            div().flex().flex_col().items_start().gap(px(10.)).child(text).children(again).into_any_element()
        };
        let failed = self.answers.failed.iter().find(|(of, _)| *of == (id, n)).map(|(_, why)| why.clone());
        let again = || self.scope_of(&chat.about).is_some().then(|| "Ask again".to_string());
        let reply = match (&turn.reply, &chat.app) {
            (Some(reply), _) => self.reply(chat, key, &turn.question, reply, cx),
            (None, Some(name)) => {
                let there = matches!(By::of(chat), Some(By::App(app)) if self.is_connected(app));
                says(By::answer_is_there(name), there.then(|| format!("Ask it in {name} again")), cx)
            }
            (None, None) => match Answers::waiting(id, n) {
                Some((by, since)) => {
                    let lines: Vec<_> =
                        Answers::so_far(id, n).iter().flat_map(|text| text.lines()).filter_map(weave::line).collect();
                    if lines.is_empty() {
                        self.thinking(key, by, since, cx)
                    } else {
                        let text = written_with(&lines, false, None, |_| None);
                        let stop = div().flex().child(self.stop_answer(key, cx));
                        div().flex().flex_col().gap(px(10.)).child(text).child(stop).into_any_element()
                    }
                }
                None => says(failed.unwrap_or_else(|| "This wasn’t answered.".into()), again(), cx),
            },
        };
        div().flex().flex_col().gap(px(14.)).child(div().flex().justify_end().child(asked)).child(reply)
    }

    fn reply(&self, chat: &Chat, key: usize, question: &str, reply: &Reply, cx: &mut Cx) -> AnyElement {
        let lines: Vec<_> = reply.text.lines().filter_map(weave::line).collect();
        let found = suggested::found(question, &lines);
        let what = format!("answer {key}");
        let copied = self.has_copied(&what);
        let text = reply.text.clone();
        let copy = div()
            .id(("copy-answer", key))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded_full()
            .press()
            .hover(|style| style.bg(rgba(SOFT)))
            .tooltip(tip("Copy the answer"))
            .on_click(cx.listener(move |this, _, _, cx| this.copy(&what, text.clone(), cx)))
            .child(icon(if copied { Icon::Check } else { Icon::Copy }, 14., INK_BODY));
        let by = reply.by.as_ref().map(|by| quiet(format!("Answered by {by}")).text_size(px(13.)));
        // one meeting's answer is from that meeting
        let from = if matches!(chat.about, About::Meeting(_)) { &[][..] } else { &reply.from[..] };
        let sources: Vec<_> = from
            .iter()
            .enumerate()
            .map(|(n, source)| {
                let known = self.meeting_named(&source.meeting);
                let name = known.map_or_else(|| source.title.clone(), Meeting::title);
                let day = known.map(Meeting::at).or_else(|| When::from_name(&source.meeting));
                let label = match (day, known) {
                    (_, None) => format!("{name} · deleted"),
                    (Some(day), _) => format!("{name} · {}", day.short_day(self.today)),
                    _ => name,
                };
                let path = known.map(|meeting| meeting.path.clone());
                chip("source", Icon::Doc, label).id(("source", key * 100 + n)).map(|d| match path {
                    Some(path) => d
                        .bg(rgb(CARD))
                        .press()
                        .hover(|style| style.border_color(rgba(LINE_POINTED)))
                        .on_click(cx.listener(move |this, _, window, cx| this.show(&path, window, cx))),
                    None => d.text_color(rgb(INK_QUIET)),
                })
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(written_with(&lines, false, None, |n| self.suggested_line(key, &found, n, cx)))
            .children(self.add_suggested(key, &found, cx))
            .when(!sources.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(sources)))
            .child(div().flex().items_center().gap(px(8.)).child(copy).children(by))
            .into_any_element()
    }

    pub(super) fn ask_page(&self, wide: f32, cx: &mut Cx) -> Div {
        let page = div().size_full().flex().flex_col().child(self.top(Vec::new(), cx));
        match self.open_chat() {
            Some(chat) => self.chat_page(page, chat, wide, cx),
            None => page.child(self.scrolls("ask-page", self.all_chats(wide, cx))),
        }
    }

    /// One chat, and the box to go on with it.
    fn chat_page(&self, page: Div, chat: &Chat, wide: f32, cx: &mut Cx) -> Div {
        let about = match &chat.about {
            About::All => None,
            About::Folder(name) => Some((Icon::Folder, name.replace('/', " / "), Page::Folder(name.clone()))),
            About::Meeting(name) => {
                let known = self.meeting_named(name);
                let title = known.map(Meeting::title).or_else(|| chat.title.clone()).unwrap_or_default();
                let to = known.map_or(PathBuf::new(), |meeting| meeting.path.clone());
                Some((Icon::Doc, title, Page::Meeting(to)))
            }
        };
        let there = self.can_go_on_chatting();
        let about = about.map(|(shape, name, to)| {
            let chip = chip("chat-about", shape, format!("About {name}")).when(there, |d| {
                d.press()
                    .hover(|style| style.border_color(rgba(LINE_POINTED)))
                    .on_click(cx.listener(move |this, _, window, cx| this.go(to.clone(), window, cx)))
            });
            div().flex().child(chip)
        });
        let body =
            column().gap(px(28.)).children(about).children(self.turns(chat, cx)).children(self.asks_next(chat, cx));
        let end = if there {
            self.ask_box("Ask another question", wide, cx)
        } else {
            quiet("What this chat was about is deleted, so it can’t be asked more.").line_height(px(20.))
        };
        page.child(
            div()
                .id("chat")
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(24.))
                .pt(px(12.))
                .child(body.pb(px(28.)))
                .child(scroll_bar("chat-bar", &self.scroll)),
        )
        .child(
            div()
                .flex_none()
                .px(px(24.))
                .pb(px(20.))
                .child(column().gap(px(8.)).children(self.problem_line(false)).child(end)),
        )
    }

    /// The box, questions to try, and the chats before.
    fn all_chats(&self, wide: f32, cx: &mut Cx) -> Div {
        let latest = self.meetings.iter().find(|meeting| !meeting.notes.turns.is_empty());
        let person = self.meetings.iter().find_map(|m| m.notes.others().0.first().map(|name| name.to_string()));
        let examples = match self.meetings.is_empty() {
            true => Vec::new(),
            false => self.by().examples(latest.map(Meeting::title).as_deref(), person.as_deref()),
        };
        let examples: Vec<_> = examples
            .into_iter()
            .enumerate()
            .map(|(n, ask)| {
                let words = ask.clone();
                // in the box first: to be changed, or sent
                self.suggestion(n, ask).max_w(px(340.)).on_click(cx.listener(move |this, _, window, cx| {
                    this.drop_mic();
                    this.question.update(cx, |field, cx| field.put(&words, window, cx));
                    window.focus(&this.question.read(cx).focus_handle(cx), cx);
                    cx.notify();
                }))
            })
            .collect();
        let none = self.meetings.is_empty().then(|| {
            quiet("Once Loudpaper has taken notes of a meeting, you can ask about it here.").line_height(px(20.))
        });
        column()
            .gap(px(14.))
            .child(div().px(px(8.)).pb(px(4.)).child(title("Ask", 30.)))
            .child(self.ask_box("Ask about your meetings", wide, cx))
            .children(self.problem_line(false))
            .children(none.map(|none| none.px(px(8.))))
            .when(!examples.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(examples)))
            .child(self.earlier(cx))
    }

    fn earlier(&self, cx: &mut Cx) -> Div {
        let chats = self.answers.chats.all();
        let undo = self.answers.chats.can_undo().then(|| {
            div().flex().gap(px(8.)).text_size(px(13.)).child(quiet("Chat deleted.")).child(
                still(div().id("undo-chat"))
                    .text_color(rgb(CLAY))
                    .press()
                    .hover(|style| style.text_color(rgb(INK)))
                    .on_click(cx.listener(|this, _, _, cx| this.undo_delete(cx)))
                    .child("Undo"),
            )
        });
        let kept = if self.answers.chats.unread() {
            "The chats from before can’t be read, so they’re left as they are. What you ask now is only here until you \
             close this window."
        } else if chats.is_empty() {
            "None yet. What you ask is kept here, on this Mac."
        } else {
            "Kept on this Mac, and only here."
        };
        let head = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .justify_between()
            .gap_x(px(12.))
            .child(title("Earlier chats", 19.))
            .children(undo);
        let mut list = div()
            .flex()
            .flex_col()
            .px(px(8.))
            .pt(px(22.))
            .child(head)
            .child(quiet(kept).pt(px(4.)).text_size(px(13.)).line_height(px(19.)));
        let mut last = String::new();
        for chat in chats {
            let day = day(chat.at, self.today);
            if day != last {
                let name = quiet(day.clone()).pt(px(20.)).pb(px(4.)).text_size(px(13.));
                list = list.child(name.font_weight(FontWeight::MEDIUM));
                last = day;
            }
            list = list.child(self.chat_row(chat, cx));
        }
        list
    }

    fn chat_row(&self, chat: &Chat, cx: &mut Cx) -> Div {
        let id = chat.id;
        let first = chat.turns.first().map(|turn| turn.question.replace('\n', " ")).unwrap_or_default();
        let open = div()
            .id(("chat", id as usize))
            .group("chat")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(10.))
            .press()
            .on_click(cx.listener(move |this, _, window, cx| this.show_chat(Some(id), window, cx)))
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .group_hover("chat", |style| style.text_color(rgb(CLAY)))
                    .child(SharedString::from(first)),
            )
            .child(quiet(about_chat(chat, self.today)).truncate().text_size(px(13.)));
        let delete = div()
            .id(("delete-chat", id as usize))
            .flex_none()
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .text_size(px(13.))
            .text_color(rgb(INK_QUIET))
            .press()
            .hover(|style| style.bg(rgba(SOFT)).text_color(rgb(INK)))
            .on_click(cx.listener(move |this, _, _, cx| this.delete_chat(id, cx)))
            .child("Delete");
        div().flex().items_center().gap(px(10.)).border_b_1().border_color(rgba(HAIRLINE)).child(open).child(delete)
    }
}

/// The title of the meeting in this file, read afresh.
fn title_in(path: &Path) -> String {
    Meeting::read(path, None).title()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(app: Option<&str>, about: About, turns: &[(&str, Option<&str>)]) -> Chat {
        let turn = |(question, reply): &(&str, Option<&str>)| Turn {
            question: question.to_string(),
            reply: reply.map(|text| Reply { text: text.into(), from: Vec::new(), by: None }),
        };
        let title = Some("Launch plan".to_string());
        let at = When::from_name("Meeting 2026-12-30 14.12");
        Chat { id: 1, at, app: app.map(String::from), about, title, turns: turns.iter().map(turn).collect() }
    }

    #[test]
    fn a_line_says_when_how_much_and_what_it_was_about() {
        let today = When::from_name("Meeting 2026-12-30 18.00");
        let two = chat(None, About::All, &[("What?", Some("That.")), ("And?", None)]);
        assert_eq!(about_chat(&two, today), "2:12 PM, 2 questions");
        let there = chat(Some("Claude"), About::All, &[("Write it", None)]);
        assert_eq!(about_chat(&there, today), "2:12 PM, asked in Claude");
        let later = When::from_name("Meeting 2027-01-08 09.00");
        let of = chat(None, About::Meeting("Meeting 2026-12-29 11.00".into()), &[("What?", None)]);
        assert_eq!(about_chat(&of, later), "30 Dec 2026, 1 question, Launch plan");
        assert_eq!((day(of.at, today), day(of.at, later)), ("Today".into(), "Last week".into()));
        assert_eq!(day(None, today), "Before");
    }

    #[test]
    fn a_question_is_read_with_those_answered_before_it() {
        let chat =
            chat(None, About::All, &[("One?", Some("1")), ("Two?", None), ("Three?", Some("3")), ("Four?", None)]);
        let pairs = |all: &[(&str, &str)]| all.iter().map(|(q, a)| (q.to_string(), a.to_string())).collect::<Vec<_>>();
        assert_eq!(before(&chat, 3), pairs(&[("One?", "1"), ("Three?", "3")]));
        // asked again, not with what came after
        assert_eq!(before(&chat, 1), pairs(&[("One?", "1")]));
    }

    #[test]
    fn who_answers_says_what_leaves_the_mac() {
        assert!(By::Loudpaper.says(false).contains("Stays on this Mac"));
        assert!(!By::Loudpaper.says(true).contains("Stays") && By::Loudpaper.says(true).contains("Google"));
        for (ai, company) in [(OwnAi::Claude, "Anthropic"), (OwnAi::Codex, "OpenAI")] {
            assert!(By::Own(ai).says(true).contains(company), "not Google, though they have its key");
        }
        for app in APPS {
            let says = By::App(app).says(false);
            assert!(says.contains(app.name()) && says.starts_with(if app.can_be_asked() { "Opens" } else { "Copies" }));
            assert_eq!(By::of(&chat(Some(app.name()), About::All, &[])), Some(By::App(app)));
            assert!(By::App(app).examples(None, None).iter().all(|ask| !ask.contains('“')));
        }
        assert_eq!(By::of(&chat(Some("An app of later"), About::All, &[])), None);
    }

    #[test]
    fn what_waits_is_known_to_a_window_opened_since() {
        Answers::waits(90_001, 0, Some(OwnAi::Claude));
        assert_eq!(Answers::waiting(90_001, 0).map(|(by, _)| by), Some(Some(OwnAi::Claude)));
        assert_eq!(Answers::waiting(90_001, 1), None);
        Answers::came(90_001, 0);
        assert_eq!(Answers::waiting(90_001, 0), None);
    }
}
