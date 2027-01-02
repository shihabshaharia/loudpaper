// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A text field, of one line or several: a caret, selecting with the keys and the mouse, the clipboard, and the Mac's input methods,
//! so dead keys and keyboards like Bangla's work. Built the way GPUI's own `examples/input.rs` is.
//!
//! What the keys do to the text is in [`edit`], without the screen. Escape, and in a field of one line Return and the
//! arrow keys up and down, are left for whatever holds the field.

mod edit;
mod pad;
mod past;

use crate::{
    context_menu::{self, Choice, choice},
    look::{CARD, CHOSEN, INK, INK_QUIET, LINE, SELECTION, TYPING, VOICE, rgb, rgba},
    menus, motion,
};
use edit::{Command, Edit, Step};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Rgba, Role, ShapedLine, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};
use pad::Pad;
use past::{By, Past};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

const CARET_WIDTH: f32 = 1.5;
/// The caret is there this long, and gone as long.
const BLINK: Duration = Duration::from_millis(530);
/// Left alone this long it stays, so an open window nobody types in isn't drawn over and over.
const BLINKS_FOR: Duration = Duration::from_secs(30);

/// What dragging selects by, as the first click chose.
#[derive(Clone)]
struct Drag {
    by: Step,
    /// What was selected as it began: that stays selected whichever way it goes.
    from: Range<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    caret: usize,
    written: usize,
}

impl Place {
    /// Goes on to `now`. Whether that's the end, newly come to by typing, pasting or moving the caret.
    pub fn came_to_end(&mut self, now: Self) -> bool {
        std::mem::replace(self, now) != now && now.caret == now.written
    }
}

pub struct TextField {
    focus: FocusHandle,
    edit: Edit,
    placeholder: SharedString,
    /// How far the line is scrolled left, to keep the caret in view.
    scroll: Pixels,
    /// The line as last drawn, and where: for the mouse and the input method.
    line: Option<ShapedLine>,
    /// And of a field of several.
    pad: Pad,
    /// Without a box around it: whatever holds it has one.
    bare: bool,
    bounds: Option<Bounds<Pixels>>,
    /// The mouse button is down and dragging selects.
    selecting: Option<Drag>,
    past: Past,
    /// When something was last typed or moved in it: the caret shows from then, and blinks after.
    touched: Instant,
    blinking: bool,
    /// The keys went to it when last drawn.
    had_keys: bool,
}

impl TextField {
    /// An empty field that holds up to `limit` characters.
    pub fn new(limit: usize, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            edit: Edit::new(limit),
            placeholder: SharedString::default(),
            scroll: px(0.),
            line: None,
            pad: Pad::default(),
            bare: false,
            bounds: None,
            selecting: None,
            past: Past::default(),
            touched: Instant::now(),
            blinking: false,
            had_keys: false,
        }
    }

    /// One without a box around it.
    pub fn bare(limit: usize, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self { bare: true, placeholder: placeholder.into(), ..Self::new(limit, cx) }
    }

    /// One to write as many lines in as they like, as tall as they are.
    pub fn lines(limit: usize, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        let mut field = Self::bare(limit, placeholder, cx);
        field.edit.lines = true;
        field
    }

    /// Where the caret is and how much is written. The same while the field is only drawn again, as for the caret's blink:
    /// what follows the end as it's typed goes by this, or it would pull back someone who scrolled up to read.
    pub fn place(&self) -> Place {
        Place { caret: self.edit.caret(), written: self.edit.text.len() }
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    /// Shown, greyed, while the field is empty.
    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>) {
        self.placeholder = placeholder.into();
    }

    /// An input method is partway through a letter: Return and Escape are its, not the window's.
    pub fn is_composing(&self) -> bool {
        self.edit.marked.is_some()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.clear();
        self.past.forget();
        self.scroll = px(0.);
        self.changed(window, cx);
    }

    /// Puts `text` in the field, all of it selected, so typing replaces it; in a field of several lines, with the caret
    /// at the end, to go on from there.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.load(text);
        self.past.forget();
        if !self.edit.lines {
            self.edit.select_all();
            // the caret at the start, so that's the part of a long line in view
            self.edit.reversed = true;
        }
        self.scroll = px(0.);
        self.changed(window, cx);
    }

    /// Puts `text` in the field with nothing selected, to be read more than changed.
    pub fn fill(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.load(text);
        self.past.forget();
        self.scroll = px(0.);
        self.changed(window, cx);
    }

    /// The same, for words they said or chose: Undo takes them back out.
    pub fn put(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.past.change(&mut self.edit, By::Other, Instant::now(), |edit| edit.load(text));
        self.changed(window, cx);
    }

    fn change(&mut self, by: By, how: impl FnOnce(&mut Edit), window: &mut Window, cx: &mut Context<Self>) {
        self.past.change(&mut self.edit, by, Instant::now(), how);
        self.changed(window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let held = &keys.modifiers;
        if self.edit.lines && !self.is_composing() && !held.platform && !held.control {
            let forward = match keys.key.as_str() {
                "enter" => {
                    self.change(By::Typing, |edit| edit.insert("\n"), window, cx);
                    cx.stop_propagation();
                    return;
                }
                "up" => Some(false),
                "down" => Some(true),
                _ => None,
            };
            if let Some(forward) = forward {
                let to = self.pad.up_or_down(&self.edit.text, self.edit.caret(), forward);
                if held.shift {
                    self.edit.select_to(to)
                } else {
                    self.edit.move_to(to)
                }
                self.past.moved();
                self.moved(window, cx);
                cx.stop_propagation();
                return;
            }
        }
        let command = match cfg!(target_os = "macos") {
            true => edit::command(&keys.key, held.shift, held.alt, held.platform, held.control),
            false => edit::command_elsewhere(&keys.key, held.shift, held.alt, held.control),
        };
        let Some(command) = command else { return };
        cx.stop_propagation();
        self.run(command, window, cx);
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Move { step, forward, select } => {
                self.edit.go(step, forward, select);
                self.past.moved();
                self.moved(window, cx);
            }
            Command::Delete { step, forward } => {
                self.change(By::Deleting, |edit| _ = edit.delete(step, forward), window, cx);
            }
            Command::SelectAll => {
                self.edit.select_all();
                self.past.moved();
                self.moved(window, cx);
            }
            Command::Copy => self.copy(cx),
            Command::Cut => {
                if !self.edit.selected.is_empty() {
                    self.copy(cx);
                    self.change(By::Other, |edit| edit.insert(""), window, cx);
                }
            }
            Command::Paste => {
                let pasted = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
                let pasted = if self.edit.lines {
                    pasted.replace('\t', " ")
                } else {
                    // line breaks and runs of spaces become one space
                    pasted.split_whitespace().collect::<Vec<_>>().join(" ")
                };
                self.change(By::Other, |edit| edit.insert(&pasted), window, cx);
            }
            // partway through a letter, that's the input method's
            Command::Undo | Command::Redo if self.is_composing() => {}
            Command::Undo => {
                if self.past.undo(&mut self.edit) {
                    self.changed(window, cx);
                }
            }
            Command::Redo => {
                if self.past.redo(&mut self.edit) {
                    self.changed(window, cx);
                }
            }
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.edit.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.edit.selected_text().to_string()));
        }
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.touched = Instant::now();
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.touched = Instant::now();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.index_at(event.position);
        self.past.moved();
        let by = match event.click_count {
            1 => Step::Letter,
            2 => Step::Word,
            _ => Step::Line,
        };
        if event.click_count == 1 && event.modifiers.shift {
            self.edit.select_to(at);
            let anchor = if self.edit.reversed { self.edit.selected.end } else { self.edit.selected.start };
            self.selecting = Some(Drag { by, from: anchor..anchor });
        } else {
            self.edit.selected = self.edit.around(at, by);
            self.edit.reversed = false;
            self.selecting = Some(Drag { by, from: self.edit.selected.clone() });
        }
        self.moved(window, cx);
    }

    /// Wherever the pointer is by now: a drag goes on outside the field.
    fn drag_to(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.selecting.clone() else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = None;
            return;
        }
        let to = self.edit.around(self.index_at(event.position), drag.by);
        self.edit.reversed = to.start < drag.from.start;
        self.edit.selected = to.start.min(drag.from.start)..to.end.max(drag.from.end);
        self.moved(window, cx);
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = None;
    }

    /// Follows a drag over the whole window: called as the field is drawn.
    fn follow_drag(field: &Entity<Self>, window: &mut Window, cx: &App) {
        if field.read(cx).selecting.is_none() {
            return;
        }
        let field = field.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() {
                field.update(cx, |field, cx| field.drag_to(event, window, cx));
            }
        });
    }

    /// The keys go to it, in the window in front.
    fn has_keys(&self, window: &Window) -> bool {
        window.is_window_active() && self.focus.is_focused(window)
    }

    /// The caret is drawn now.
    fn shows_caret(&self, window: &Window) -> bool {
        let still = self.touched.elapsed();
        let there =
            motion::is_reduced() || still >= BLINKS_FOR || (still.as_millis() / BLINK.as_millis()).is_multiple_of(2);
        there && self.edit.selected.is_empty() && self.has_keys(window)
    }

    /// Behind what's selected: greyer once the keys go elsewhere.
    fn selection(&self, window: &Window) -> Rgba {
        if self.has_keys(window) { rgb(SELECTION) } else { rgba(CHOSEN) }
    }

    fn blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the keys just came to it
        let has_keys = self.has_keys(window);
        if std::mem::replace(&mut self.had_keys, has_keys) != has_keys {
            self.touched = Instant::now();
        }
        if self.blinking || motion::is_reduced() || !self.has_keys(window) || self.touched.elapsed() >= BLINKS_FOR {
            return;
        }
        self.blinking = true;
        cx.spawn(async move |this, cx| {
            loop {
                let wait = this.update(cx, |field, _| {
                    let into = field.touched.elapsed().as_millis() % BLINK.as_millis();
                    BLINK - Duration::from_millis(into as u64)
                });
                let Ok(wait) = wait else { return };
                cx.background_executor().timer(wait).await;
                // drawn again, it says whether it goes on
                let on = this.update(cx, |field, cx| {
                    cx.notify();
                    field.blinking = field.touched.elapsed() < BLINKS_FOR;
                    field.blinking
                });
                if !on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// A right click takes the word under it, unless it's on what's selected, and says what can be done.
    fn offer(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.prevent_default();
        window.focus(&self.focus, cx);
        let at = self.index_at(event.position);
        if !(self.edit.selected.start..=self.edit.selected.end).contains(&at) || self.edit.selected.is_empty() {
            self.edit.selected = self.edit.around(at, Step::Word);
            self.edit.reversed = false;
            self.past.moved();
            self.moved(window, cx);
        }
        // the Mac's leave out the keys in these menus, and Windows' say them
        let one = |name: &str, key: &str, command, can: bool| {
            let name = if cfg!(target_os = "macos") { name.to_string() } else { format!("{name}\tCtrl+{key}") };
            match can {
                true => choice(name, move |field: &mut Self, window, cx| field.run(command, window, cx)),
                false => Choice::Grey(name),
            }
        };
        let chosen = !self.edit.selected.is_empty();
        let choices = vec![
            one("Undo", "Z", Command::Undo, self.past.can_undo()),
            one("Redo", "Y", Command::Redo, self.past.can_redo()),
            Choice::Rule,
            one("Cut", "X", Command::Cut, chosen),
            one("Copy", "C", Command::Copy, chosen),
            one("Paste", "V", Command::Paste, true),
            Choice::Rule,
            one(
                if cfg!(windows) { "Select all" } else { "Select All" },
                "A",
                Command::SelectAll,
                !self.edit.text.is_empty(),
            ),
        ];
        context_menu::open(choices, window, cx);
    }

    /// The place between letters nearest a point on the screen.
    fn index_at(&self, position: Point<Pixels>) -> usize {
        let text = &self.edit.text;
        if self.edit.lines {
            return self.bounds.map_or(0, |bounds| self.pad.index_at(text, position - bounds.origin));
        }
        let (Some(bounds), Some(line)) = (self.bounds, self.line.as_ref()) else { return text.len() };
        if text.is_empty() || line.text.as_str() != text {
            return text.len();
        }
        let x = position.x - bounds.left() + self.scroll;
        // the shaper may land inside a letter: take whichever of its edges is nearer
        let near = line.closest_index_for_x(x);
        let before = edit::floor_boundary(text, near);
        let after = if before == near { near } else { edit::next_boundary(text, before) };
        if (line.x_for_index(after) - x).abs() < (x - line.x_for_index(before)).abs() { after } else { before }
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.edit.byte_range(&range);
        actual.replace(self.edit.utf16_range(&range));
        Some(self.edit.text[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.edit.utf16_range(&self.edit.selected), reversed: self.edit.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.selected = self.edit.byte_range(&range);
        self.edit.reversed = false;
        self.moved(window, cx);
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.edit.marked.as_ref().map(|range| self.edit.utf16_range(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.unmark();
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.edit.byte_range(&range));
        // more than a letter at once is an input method's, or put there by another app
        let by = if text.chars().count() > 3 && !self.is_composing() { By::Other } else { By::Typing };
        self.change(by, |edit| edit.replace(range, text), window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.edit.byte_range(&range));
        self.change(By::Typing, |edit| edit.replace_and_mark(range, text, selected), window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.edit.text.is_empty() {
            // nothing typed yet: an input method's window goes at the start
            return Some(Bounds::from_corners(bounds.origin, point(bounds.left(), bounds.bottom())));
        }
        if self.edit.lines {
            let at = self.pad.place_of(self.edit.byte_at(range.start));
            return Some(Bounds::new(bounds.origin + at, size(px(1.), self.pad.line_height)));
        }
        let line = self.line.as_ref()?;
        if line.text.as_str() != self.edit.text {
            return None;
        }
        let range = self.edit.byte_range(&range);
        let left = bounds.left() - self.scroll;
        Some(Bounds::from_corners(
            point(left + line.x_for_index(range.start), bounds.top()),
            point(left + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if self.edit.lines {
            return Some(self.edit.utf16_at(self.index_at(point)));
        }
        let line = self.line.as_ref()?;
        let bounds = self.bounds?;
        if line.text.as_str() != self.edit.text {
            return None;
        }
        let at = line.closest_index_for_x(point.x - bounds.left() + self.scroll);
        Some(self.edit.utf16_at(at))
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        self.blink(window, cx);
        let (some, chosen) = (!self.edit.text.is_empty(), !self.edit.selected.is_empty());
        // only what can be done now: the rest is grey in the Edit menu
        macro_rules! does {
            ($to:expr, $action:ty, $command:expr, $can:expr) => {
                $to.when($can, |d| {
                    d.on_action(cx.listener(|field, _: &$action, window, cx| field.run($command, window, cx)))
                })
            };
        }
        let field = div();
        let field = does!(field, menus::Undo, Command::Undo, self.past.can_undo());
        let field = does!(field, menus::Redo, Command::Redo, self.past.can_redo());
        let field = does!(field, menus::Cut, Command::Cut, chosen);
        let field = does!(field, menus::Copy, Command::Copy, chosen);
        let field = does!(field, menus::Paste, Command::Paste, true);
        let field = does!(field, menus::SelectAll, Command::SelectAll, some);
        field
            .id("field")
            .role(if self.edit.lines { Role::MultilineTextInput } else { Role::TextInput })
            .aria_label(self.placeholder.clone())
            .aria_value(self.edit.text.clone())
            .key_context("TextField")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::offer))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .flex_1()
            .min_w(px(0.))
            .when(!self.bare, |d| {
                let edge = if focused { rgb(TYPING) } else { rgba(LINE) };
                d.px(px(10.)).py(px(6.)).rounded(px(10.)).border_1().border_color(edge).bg(rgb(CARD))
            })
            .text_color(rgb(INK))
            .map(|d| match self.edit.lines {
                true => d.child(pad::Lines { field: cx.entity() }),
                false => d.child(Line { field: cx.entity() }),
            })
    }
}

/// The field's one line of text, its selection and caret, scrolled so the caret shows.
struct Line {
    field: Entity<TextField>,
}

struct Drawn {
    line: ShapedLine,
    /// Where the line starts: left of the bounds once scrolled.
    origin: Point<Pixels>,
    scroll: Pixels,
    /// As laid out: inside something drawn over the rest, it's another one by the time it's painted.
    height: Pixels,
    selection: Option<PaintQuad>,
    caret: Option<PaintQuad>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Drawn;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let field = self.field.read(cx);
        let edit = &field.edit;
        let style = window.text_style();
        let empty = edit.text.is_empty();
        let (shown, color) = if empty {
            (field.placeholder.clone(), rgb(INK_QUIET).into())
        } else {
            (edit.text.clone().into(), style.color)
        };
        let run = TextRun {
            len: shown.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // what an input method is still composing is underlined, as everywhere on the Mac
        let runs = match edit.marked.clone().filter(|_| !empty) {
            Some(marked) => {
                let underline = UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false };
                [
                    TextRun { len: marked.start, ..run.clone() },
                    TextRun { len: marked.len(), underline: Some(underline), ..run.clone() },
                    TextRun { len: shown.len() - marked.end, ..run },
                ]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
            }
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(shown, font_size, &runs, None);

        let caret_x = if empty { px(0.) } else { line.x_for_index(edit.caret()) };
        let scroll = if empty {
            px(0.)
        } else {
            px(edit::scrolled(
                field.scroll.into(),
                caret_x.into(),
                line.width.into(),
                bounds.size.width.into(),
                CARET_WIDTH,
            ))
        };
        let origin = point(bounds.left() - scroll, bounds.top());
        let selection = (!edit.selected.is_empty()).then(|| {
            let range = &edit.selected;
            fill(
                Bounds::from_corners(
                    point(origin.x + line.x_for_index(range.start), bounds.top()),
                    point(origin.x + line.x_for_index(range.end), bounds.bottom()),
                ),
                field.selection(window),
            )
        });
        let caret = field.shows_caret(window).then(|| {
            fill(
                Bounds::new(point(origin.x + caret_x, bounds.top()), size(px(CARET_WIDTH), bounds.size.height)),
                rgb(VOICE),
            )
        });
        Drawn { line, origin, scroll, height: window.line_height(), selection, caret }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        drawn: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        TextField::follow_drag(&self.field, window, cx);
        // clipped at the sides, with room above and below for marks that stand tall
        let mask = Bounds::from_corners(
            point(bounds.left(), bounds.top() - px(6.)),
            point(bounds.right(), bounds.bottom() + px(6.)),
        );
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            if let Some(selection) = drawn.selection.take() {
                window.paint_quad(selection);
            }
            if let Err(error) = drawn.line.paint(drawn.origin, drawn.height, TextAlign::Left, None, window, cx) {
                eprintln!("text field: {error}");
            }
            if let Some(caret) = drawn.caret.take() {
                window.paint_quad(caret);
            }
        });
        let (line, scroll) = (drawn.line.clone(), drawn.scroll);
        self.field.update(cx, |field, _| {
            // the placeholder isn't the text: the mouse and input method would be misled by it
            field.line = (line.text.as_str() == field.edit.text).then_some(line);
            field.bounds = Some(bounds);
            field.scroll = scroll;
        });
    }
}

/// ⌘ on a Mac, Control elsewhere.
pub fn command_held(held: &gpui::Modifiers) -> bool {
    if cfg!(target_os = "macos") { held.platform } else { held.control }
}

#[cfg(test)]
mod place_tests {
    use super::Place;

    #[test]
    fn only_typing_or_moving_the_caret_comes_to_the_end() {
        let at = |caret, written| Place { caret, written };
        let mut place = Place::default();
        assert!(place.came_to_end(at(40, 40)), "dictated into it");
        for _blink in 0..3 {
            assert!(!place.came_to_end(at(40, 40)), "only drawn again: whoever scrolled up stays there");
        }
        assert!(place.came_to_end(at(41, 41)), "typed on");
        assert!(!place.came_to_end(at(10, 41)), "the caret is further up");
        assert!(place.came_to_end(at(41, 41)), "moved back to the end");
    }
}
