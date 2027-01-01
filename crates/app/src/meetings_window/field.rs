// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A text field, of one line or several: a caret, selecting with the keys and the mouse, the clipboard, and the Mac's input methods,
//! so dead keys and keyboards like Bangla's work. Built the way GPUI's own `examples/input.rs` is.
//!
//! What the keys do to the text is in [`edit`], without the screen. Escape, and in a field of one line Return and the
//! arrow keys up and down, are left for whatever holds the field.

mod edit;
mod pad;

use crate::look::{CARD, INK, INK_QUIET, LINE, SELECTION, TYPING, VOICE, rgb, rgba};
use edit::{Command, Edit, Step};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};
use pad::Pad;
use std::ops::Range;

const CARET_WIDTH: f32 = 1.5;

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
    selecting: bool,
}

impl TextField {
    /// An empty field that holds up to `limit` characters.
    pub fn new(limit: usize, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            edit: Edit::new(limit),
            placeholder: SharedString::default(),
            scroll: px(0.),
            line: None,
            pad: Pad::default(),
            bare: false,
            bounds: None,
            selecting: false,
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
        self.scroll = px(0.);
        self.changed(window, cx);
    }

    /// Puts `text` in the field, all of it selected, so typing replaces it; in a field of several lines, with the caret
    /// at the end, to go on from there.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.load(text);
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
        self.scroll = px(0.);
        self.changed(window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let held = &keys.modifiers;
        if self.edit.lines && !self.is_composing() && !held.platform && !held.control {
            let forward = match keys.key.as_str() {
                "enter" => {
                    self.edit.insert("\n");
                    self.changed(window, cx);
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
                self.moved(window, cx);
                cx.stop_propagation();
                return;
            }
        }
        let Some(command) = edit::command(&keys.key, held.shift, held.alt, held.platform, held.control) else { return };
        cx.stop_propagation();
        match command {
            Command::Move { step, forward, select } => {
                self.edit.go(step, forward, select);
                self.moved(window, cx);
            }
            Command::Delete { step, forward } => {
                if self.edit.delete(step, forward) {
                    self.changed(window, cx);
                }
            }
            Command::SelectAll => {
                self.edit.select_all();
                self.moved(window, cx);
            }
            Command::Copy => self.copy(cx),
            Command::Cut => {
                if !self.edit.selected.is_empty() {
                    self.copy(cx);
                    self.edit.insert("");
                    self.changed(window, cx);
                }
            }
            Command::Paste => {
                let pasted = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
                if self.edit.lines {
                    self.edit.insert(&pasted.replace('\t', " "));
                } else {
                    // line breaks and runs of spaces become one space
                    self.edit.insert(&pasted.split_whitespace().collect::<Vec<_>>().join(" "));
                }
                self.changed(window, cx);
            }
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.edit.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.edit.selected_text().to_string()));
        }
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.index_at(event.position);
        if event.click_count == 2 {
            // a double click selects the word under it
            let end = edit::next_word(&self.edit.text, at);
            let start = edit::prev_word(&self.edit.text, end);
            self.edit.move_to(start.min(at));
            self.edit.select_to(end);
        } else if event.click_count >= 3 {
            self.edit.move_to(at);
            self.edit.go(Step::Line, false, false);
            self.edit.go(Step::Line, true, true);
        } else if event.modifiers.shift {
            self.edit.select_to(at);
        } else {
            self.edit.move_to(at);
        }
        self.selecting = event.click_count == 1;
        self.moved(window, cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            self.edit.select_to(self.index_at(event.position));
            self.moved(window, cx);
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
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
        self.edit.replace(range, text);
        self.changed(window, cx);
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
        self.edit.replace_and_mark(range, text, selected);
        self.changed(window, cx);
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
        div()
            .key_context("TextField")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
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
                rgb(SELECTION),
            )
        });
        let caret = (edit.selected.is_empty() && field.focus.is_focused(window)).then(|| {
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
