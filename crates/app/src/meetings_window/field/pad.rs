// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! A field of several lines as drawn: wrapped to the width it has, and as tall as that makes it.

use super::{CARET_WIDTH, TextField, edit};
use crate::look::{INK_QUIET, VOICE, rgb};
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, ElementInputHandler, Entity, GlobalElementId, LayoutId, PaintQuad,
    Pixels, Point, SharedString, Style, TextAlign, TextRun, TextStyle, UnderlineStyle, Window, WrappedLine, fill,
    point, px, relative, size,
};
use std::ops::Range;

/// The text as last drawn: each line as typed, where it starts in the text and how far down it is.
#[derive(Default)]
pub struct Pad {
    lines: Vec<(usize, Pixels, WrappedLine)>,
    pub line_height: Pixels,
}

impl Pad {
    fn height(&self) -> Pixels {
        self.lines.last().map_or(self.line_height, |(_, top, line)| *top + line.size(self.line_height).height)
    }

    /// The line this place in the text is on.
    fn line_of(&self, at: usize) -> Option<&(usize, Pixels, WrappedLine)> {
        self.lines.iter().rev().find(|(start, ..)| *start <= at)
    }

    /// Where this place in the text is drawn: the top of its caret.
    pub fn place_of(&self, at: usize) -> Point<Pixels> {
        let Some((start, top, line)) = self.line_of(at) else { return Point::default() };
        let within = line.position_for_index((at - start).min(line.len()), self.line_height).unwrap_or_default();
        point(within.x, *top + within.y)
    }

    /// The place between letters nearest a point.
    pub fn index_at(&self, text: &str, at: Point<Pixels>) -> usize {
        let line = self.lines.iter().rev().find(|(_, top, _)| *top <= at.y).or(self.lines.first());
        let Some((start, top, line)) = line else { return 0 };
        let within = point(at.x, (at.y - *top).max(px(0.)));
        let near = match line.closest_index_for_position(within, self.line_height) {
            Ok(index) | Err(index) => start + index,
        };
        edit::floor_boundary(text, near.min(text.len()))
    }

    /// The place a line above or below this one. Above the first is the start, below the last the end.
    pub fn up_or_down(&self, text: &str, at: usize, forward: bool) -> usize {
        let from = self.place_of(at);
        let middle = from.y + self.line_height / 2.;
        let to = if forward { middle + self.line_height } else { middle - self.line_height };
        if to < px(0.) {
            0
        } else if to > self.height() {
            text.len()
        } else {
            self.index_at(text, point(from.x, to))
        }
    }

    /// What's behind this stretch of the text, a piece for each line drawn.
    fn behind(&self, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut pieces = Vec::new();
        for (start, top, line) in &self.lines {
            let end = start + line.len();
            if range.start > end || range.end <= *start {
                continue;
            }
            let (from, to) = (range.start.max(*start) - start, range.end.min(end) - start);
            let place = |at| line.position_for_index(at, self.line_height).unwrap_or_default();
            let (first, last) = (place(from), place(to));
            let rows = ((last.y - first.y) / self.line_height).round() as usize;
            for row in 0..=rows {
                let left = if row == 0 { first.x } else { px(0.) };
                let right = if row == rows { last.x } else { line.size(self.line_height).width };
                // a line chosen whole shows its end is too
                let right = if row == rows && range.end > end { right + px(6.) } else { right };
                let down = *top + first.y + self.line_height * row as f32;
                pieces.push(Bounds::new(point(left, down), size((right - left).max(px(0.)), self.line_height)));
            }
        }
        pieces
    }
}

pub struct Lines {
    pub field: Entity<TextField>,
}

pub struct Drawn {
    pad: Pad,
    behind: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
}

/// The field's text laid out at this width, in this style.
fn lay_out(
    field: &Entity<TextField>,
    width: Option<Pixels>,
    (style, line_height): &(TextStyle, Pixels),
    window: &mut Window,
    cx: &App,
) -> Pad {
    let (field, line_height) = (field.read(cx), *line_height);
    let text = &field.edit.text;
    let empty = text.is_empty();
    let shown: SharedString = if empty { field.placeholder.clone() } else { text.clone().into() };
    let color = if empty { rgb(INK_QUIET).into() } else { style.color };
    let run = |len, underline| TextRun {
        len,
        font: style.font(),
        color,
        background_color: None,
        underline,
        strikethrough: None,
    };
    let runs = match field.edit.marked.clone().filter(|_| !empty) {
        Some(marked) => {
            let underline = UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false };
            vec![run(marked.start, None), run(marked.len(), Some(underline)), run(shown.len() - marked.end, None)]
        }
        None => vec![run(shown.len(), None)],
    };
    let font_size = style.font_size.to_pixels(window.rem_size());
    let mut pad = Pad { lines: Vec::new(), line_height };
    match window.text_system().shape_text(shown, font_size, &runs, width, None) {
        Ok(lines) => {
            let (mut start, mut top) = (0, px(0.));
            for line in lines {
                let (len, height) = (line.len(), line.size(line_height).height);
                pad.lines.push((start, top, line));
                start += len + 1;
                top += height;
            }
        }
        Err(error) => eprintln!("text field: {error}"),
    }
    pad
}

impl Element for Lines {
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
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let field = self.field.clone();
        // measured later, when the window no longer says the style of the box it's in
        let looks = (window.text_style(), window.line_height());
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            size(width.unwrap_or_default(), lay_out(&field, width, &looks, window, cx).height())
        });
        (id, ())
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
        let looks = (window.text_style(), window.line_height());
        let pad = lay_out(&self.field, Some(bounds.size.width), &looks, window, cx);
        let field = self.field.read(cx);
        let edit = &field.edit;
        let moved = |piece: Bounds<Pixels>| Bounds::new(piece.origin + bounds.origin, piece.size);
        let behind = field.selection(window);
        let behind = if edit.selected.is_empty() {
            Vec::new()
        } else {
            pad.behind(&edit.selected).into_iter().map(|piece| fill(moved(piece), behind)).collect()
        };
        let caret = field.shows_caret(window).then(|| {
            let at = if edit.text.is_empty() { Point::default() } else { pad.place_of(edit.caret()) };
            fill(moved(Bounds::new(at, size(px(CARET_WIDTH), pad.line_height))), rgb(VOICE))
        });
        Drawn { pad, behind, caret }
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
        for piece in drawn.behind.drain(..) {
            window.paint_quad(piece);
        }
        for (_, top, line) in &drawn.pad.lines {
            let origin = point(bounds.left(), bounds.top() + *top);
            if let Err(error) = line.paint(origin, drawn.pad.line_height, TextAlign::Left, None, window, cx) {
                eprintln!("text field: {error}");
            }
        }
        if let Some(caret) = drawn.caret.take() {
            window.paint_quad(caret);
        }
        let pad = std::mem::take(&mut drawn.pad);
        self.field.update(cx, |field, _| {
            // the placeholder isn't the text: the mouse would be misled by it
            let lines = if field.edit.text.is_empty() { Vec::new() } else { pad.lines };
            field.pad = Pad { lines, line_height: pad.line_height };
            field.bounds = Some(bounds);
        });
    }
}
