//! The code view: unified, side by side or plain. It draws only the rows on screen.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::accesskit::Role;
use gpui::{
    AnyTooltip, App, BorderStyle, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId,
    Entity, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    IndentAdjustment, InspectorElementId, KeyDownEvent, LayoutId, LineFragment, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollEvent, ShapedLine,
    SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window, div, fill, font, outline, point,
    prelude::*, px, relative, size,
};
use serde::{Deserialize, Serialize};

use super::editor::{Copy, SelectAll};
use super::kit::{CODE_LINE, CODE_SIZE, UI_FONT, code_font, theme, tip, zoom};
use crate::core::buffer::{Buffer, Shown};
use crate::core::diff::{self, Item, Mark, Pair, Row};
use crate::core::document::Document;
use crate::core::git::Status;
use crate::core::lsp::{Problem, Severity, byte};
use crate::core::syntax::Role as Ink;
use crate::theme::Theme;

const FOLD_LINE: f32 = 28.;
/// Space above the first and below the last row.
const EDGE: f32 = 8.;
/// Room for a bookmark, only where there is one column of code.
const MARK_WIDTH: f32 = 18.;
const SIGN_WIDTH: f32 = 16.;
/// shortcut: longer lines are cut here, so a minified file does not stop the window. Draw only the
/// visible part of a line when someone needs to read those.
const LONGEST: usize = 5_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    #[default]
    Unified,
    Split,
    Code,
}

pub enum CodeEvent {
    /// The user picked a change with the mouse.
    Picked,
    /// Go to what is defined under this place. Line and byte count from zero.
    Definition { line: usize, column: usize },
}

/// What to show once the size of the view is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    Hunk(usize),
    /// A line of the file on disk, from zero.
    Line(usize),
    /// A row of the document at the top, and how many pixels of it are above the edge.
    Row(usize, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Visual {
    Fold {
        start: usize,
        len: usize,
    },
    /// The rows of the document on each side. With one column only `right` is used.
    Line {
        left: Option<usize>,
        right: Option<usize>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    visual: usize,
    /// Byte in the line.
    byte: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct Selection {
    pane: usize,
    from: Spot,
    to: Spot,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Select,
    /// Where in the thumb the mouse went down.
    Vertical(Pixels),
    Horizontal {
        pane: usize,
        grab: Pixels,
    },
}

/// A piece of a line on screen.
struct Drawn {
    pane: usize,
    visual: usize,
    /// The part of `shown` in this piece.
    part: Range<usize>,
    shown: Arc<Shown>,
    line: ShapedLine,
    origin: Point<Pixels>,
}

pub struct CodeView {
    pub document: Option<Arc<Document>>,
    view: View,
    wrap: bool,
    fold: bool,
    /// Folds the user opened, by their first row.
    opened: HashSet<usize>,
    unfolded: bool,
    pub hunk: usize,
    /// A line to point at, after a search for example.
    pub line: Option<usize>,
    /// Bookmarked lines of this file.
    pub marks: Vec<usize>,
    problems: Vec<Problem>,
    /// Where the problems are on screen, and what they say.
    wrong: Vec<(Bounds<Pixels>, SharedString)>,
    /// The one of them under the mouse.
    over: Option<usize>,
    focus: FocusHandle,
    want: Option<Want>,
    scroll: Point<Pixels>,
    visuals: Vec<Visual>,
    /// The top of each row, and the end of the last one.
    tops: Vec<f32>,
    /// The width the rows were wrapped for. `None` asks for a new layout.
    wrapped_for: Option<Pixels>,
    widest: Pixels,
    selection: Option<Selection>,
    drag: Option<Drag>,
    drawn: Vec<Drawn>,
    bounds: Bounds<Pixels>,
    /// How much larger than usual the text is.
    zoom: f32,
}

impl EventEmitter<CodeEvent> for CodeView {}

impl Focusable for CodeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CodeView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        CodeView {
            document: None,
            view: View::Unified,
            wrap: false,
            fold: true,
            opened: HashSet::new(),
            unfolded: false,
            hunk: 0,
            line: None,
            marks: Vec::new(),
            problems: Vec::new(),
            wrong: Vec::new(),
            over: None,
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            want: None,
            scroll: Point::default(),
            visuals: Vec::new(),
            tops: vec![0.],
            wrapped_for: None,
            widest: px(0.),
            selection: None,
            drag: None,
            drawn: Vec::new(),
            bounds: Bounds::default(),
            zoom: 1.,
        }
    }

    /// Shows a document. The same file keeps its place unless `want` says otherwise.
    pub fn show(&mut self, document: Option<Arc<Document>>, want: Option<Want>, cx: &mut Context<Self>) {
        let path = |document: &Option<Arc<Document>>| document.as_ref().map(|it| it.path.clone());
        let same = path(&self.document) == path(&document);
        if !same {
            self.opened.clear();
            self.unfolded = false;
            self.hunk = 0;
            self.line = None;
            self.scroll = Point::default();
        }
        let last = document.as_ref().map_or(0, |it| it.hunks.len()).saturating_sub(1);
        let want = match want {
            Some(Want::Hunk(hunk)) => Some(Want::Hunk(hunk.min(last))),
            want => want,
        };
        // The row at the top stays at the top when an agent edits below it.
        self.want = want.or(self.want).or_else(|| same.then(|| self.want_place())?);
        self.document = document;
        self.selection = None;
        self.wrapped_for = None;
        self.widest = px(0.);
        if let Some(Want::Hunk(hunk)) = want {
            self.hunk = hunk;
        }
        if let Some(Want::Line(line)) = want {
            self.line = Some(line);
            self.unfolded = true;
        }
        self.stand_on(self.hunk);
        cx.notify();
    }

    /// Makes a change the current one. The file can have fewer than before.
    pub fn stand_on(&mut self, hunk: usize) {
        self.hunk = hunk.min(self.hunks().saturating_sub(1));
    }

    pub fn set(&mut self, view: View, wrap: bool, fold: bool, cx: &mut Context<Self>) {
        if (self.view, self.wrap, self.fold) == (view, wrap, fold) {
            return;
        }
        let place = if self.view == view { self.want_place() } else { Some(Want::Hunk(self.hunk)) };
        self.want = self.want.or(place);
        (self.view, self.wrap, self.fold) = (view, wrap, fold);
        self.selection = None;
        self.wrapped_for = None;
        cx.notify();
    }

    pub fn set_problems(&mut self, problems: Vec<Problem>, cx: &mut Context<Self>) {
        if self.problems != problems {
            self.problems = problems;
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn go(&mut self, want: Want, cx: &mut Context<Self>) {
        self.show(self.document.clone(), Some(want), cx);
    }

    fn hunks(&self) -> usize {
        self.document.as_ref().map_or(0, |it| it.hunks.len())
    }

    fn want_place(&self) -> Option<Want> {
        self.place().map(|(row, above)| Want::Row(row, above))
    }

    /// The first row on screen, to come back to later.
    pub fn place(&self) -> Option<(usize, f32)> {
        let y = f32::from(self.scroll.y) - EDGE;
        let visual = self.tops.partition_point(|top| *top <= y).saturating_sub(1);
        let row = match *self.visuals.get(visual)? {
            Visual::Fold { start, .. } => start,
            Visual::Line { left, right } => right.or(left)?,
        };
        Some((row, y - self.tops[visual]))
    }

    /// The place in the file on disk that was clicked last.
    pub fn caret(&self) -> Option<(usize, usize)> {
        let selection = self.selection?;
        let (row, _) = self.side(selection.pane, selection.to.visual)?;
        Some((row.new?, selection.to.byte))
    }

    /// Where the user looks, as a line of the file on disk and a byte in it: the place that was clicked
    /// last, or else the change in front, as long as they are on screen. Otherwise the first line on screen.
    pub fn in_front(&self) -> Option<(usize, usize)> {
        let rows = &self.document.as_ref()?.rows;
        let row = if self.wrapped_for.is_none() {
            // A new text that is not laid out yet.
            match self.want? {
                Want::Row(row, _) => row,
                Want::Hunk(hunk) => rows.iter().position(|row| row.hunk == Some(hunk)).unwrap_or(0),
                Want::Line(line) => rows.iter().position(|row| row.new == Some(line)).unwrap_or(0),
            }
        } else {
            let y = f32::from(self.scroll.y) - EDGE;
            let page = y..y + f32::from(self.bounds.size.height);
            let seen = |visual: &usize| self.tops.get(*visual).is_some_and(|top| page.contains(top));
            if let Some(caret) = self.selection.filter(|it| seen(&it.to.visual)).and_then(|_| self.caret()) {
                return Some(caret);
            }
            let first = || self.tops.partition_point(|top| *top < y);
            match *self.visuals.get(self.find(Want::Hunk(self.hunk)).filter(seen).unwrap_or_else(first))? {
                Visual::Fold { start, len } => start + len,
                Visual::Line { left, right } => right.or(left)?,
            }
        };
        let (above, below) = rows.split_at(row.min(rows.len()));
        let line = below.iter().find_map(|row| row.new);
        Some((line.or_else(|| above.iter().rev().find_map(|row| row.new))?, 0))
    }

    fn panes(&self) -> usize {
        if self.view == View::Split { 2 } else { 1 }
    }

    /// Whether a pane shows the old text. Without a change both show the file on disk.
    fn old_side(&self, pane: usize) -> bool {
        self.view == View::Split && pane == 0 && self.hunks() > 0
    }

    /// The row a pane shows, and its text.
    fn side(&self, pane: usize, visual: usize) -> Option<(&Row, &str)> {
        let document = self.document.as_ref()?;
        let Visual::Line { left, right } = *self.visuals.get(visual)? else { return None };
        let old_side = self.old_side(pane);
        let row = &document.rows[if old_side { left } else { right }?];
        let text = match (old_side || row.mark == Mark::Removed, row.old, row.new) {
            (true, Some(old), _) => document.old.line(old),
            (_, _, Some(new)) => document.new.line(new),
            _ => return None,
        };
        Some((row, text))
    }

    /// The height of a line.
    fn line_height(&self) -> Pixels {
        px((CODE_LINE * self.zoom).round())
    }

    fn zoomed(&self, width: f32) -> Pixels {
        px(width * self.zoom)
    }

    fn gutter(&self, ch: Pixels) -> Pixels {
        let lines = self.document.as_ref().map_or(0, |it| it.old.lines.len().max(it.new.lines.len()));
        let digits = lines.max(1).ilog10() + 1;
        let mark = if self.view == View::Split { 0. } else { MARK_WIDTH };
        (ch * digits as f32).ceil().max(px(40.)) + self.zoomed(mark + 10. + SIGN_WIDTH)
    }

    fn lay_out(&mut self, width: Pixels, ch: Pixels, window: &mut Window) {
        self.visuals = match &self.document {
            Some(document) => visuals(document, self.view, self.fold && !self.unfolded, &self.opened),
            None => Vec::new(),
        };
        self.wrapped_for = Some(width);
        let columns = (width / ch).max(1.) as usize;
        let mut top = 0.;
        let mut widest = 0;
        self.tops = Vec::with_capacity(self.visuals.len() + 1);
        self.tops.push(top);
        for visual in 0..self.visuals.len() {
            let mut pieces = 1;
            for pane in 0..self.panes() {
                let Some((_, text)) = self.side(pane, visual) else { continue };
                widest = widest.max(text.len().min(LONGEST) + text.matches('\t').count() * 3);
                if self.wrap && (text.len() > columns || text.contains('\t')) {
                    pieces = pieces.max(breaks(&shown(text).0, self.zoom, width, window).len() + 1);
                }
            }
            top += match self.visuals[visual] {
                Visual::Fold { .. } => FOLD_LINE,
                Visual::Line { .. } => f32::from(self.line_height()) * pieces as f32,
            };
            self.tops.push(top);
        }
        self.widest = self.widest.max(ch * widest as f32);
    }

    /// The farthest scroll position.
    fn farthest(&self, text_width: Pixels) -> Point<Pixels> {
        let tall = px(self.tops.last().unwrap_or(&0.) + 2. * EDGE);
        let wide = if self.wrap { px(0.) } else { self.widest + px(16.) };
        point((wide - text_width).max(px(0.)), (tall - self.bounds.size.height).max(px(0.)))
    }

    fn find(&self, want: Want) -> Option<usize> {
        let document = self.document.as_ref()?;
        self.visuals.iter().position(|visual| match (*visual, want) {
            (Visual::Fold { start, len }, Want::Row(row, _)) => row < start + len,
            (Visual::Fold { .. }, _) => false,
            (Visual::Line { left, right }, _) => [left, right].into_iter().flatten().any(|at| {
                let row = &document.rows[at];
                match want {
                    Want::Hunk(hunk) => row.hunk == Some(hunk),
                    Want::Line(line) => row.new.or(row.old) == Some(line),
                    Want::Row(row, _) => at >= row,
                }
            }),
        })
    }

    fn prepare(&mut self, bounds: Bounds<Pixels>, zoom: f32, t: &Theme, window: &mut Window) -> Frame {
        let resized = std::mem::replace(&mut self.zoom, zoom) != zoom;
        let text_size = self.zoomed(CODE_SIZE);
        let line_height = self.line_height();
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&code_font());
        let ch = text_system.ch_advance(font_id, text_size).unwrap_or(px(8.1));
        self.bounds = bounds;
        let pane_width = bounds.size.width / self.panes() as f32;
        let gutter = self.gutter(ch);
        let text_width = (pane_width - gutter).max(ch);
        let wrap_width = (text_width - px(16.)).max(ch);
        if self.wrapped_for.is_none() || resized || (self.wrap && self.wrapped_for != Some(wrap_width)) {
            // Text that is laid out again moves, so stay at the same row.
            let place = if self.wrapped_for.is_some() { self.want_place() } else { None };
            self.want = self.want.or(place);
            if resized {
                self.widest = px(0.);
            }
            self.lay_out(wrap_width, ch, window);
        }
        if let Some(want) = self.want.take() {
            let top = self.find(want).map_or(px(0.), |visual| px(self.tops[visual]));
            self.scroll = match want {
                Want::Row(_, above) => point(self.scroll.x, top + px(above + EDGE)),
                _ => point(px(0.), top - bounds.size.height / 3.),
            };
        }
        let farthest = self.farthest(text_width);
        self.scroll.x = self.scroll.x.clamp(px(0.), farthest.x);
        self.scroll.y = self.scroll.y.clamp(px(0.), farthest.y);

        let mut frame = Frame {
            hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
            folds: Vec::new(),
            under: Vec::new(),
            labels: Vec::new(),
            texts: (0..self.panes())
                .map(|pane| {
                    let left = bounds.left() + pane_width * pane as f32 + gutter;
                    Bounds::new(point(left, bounds.top()), size(text_width, bounds.size.height))
                })
                .collect(),
            over: Vec::new(),
        };
        self.drawn.clear();
        self.wrong.clear();
        let Some(document) = self.document.clone() else { return frame };
        let start = self.scroll.y - px(EDGE);
        let first = self.tops.partition_point(|top| px(*top) <= start).saturating_sub(1);
        let label = |text: String, color: Hsla, ui: bool, window: &mut Window| {
            let (font, size) = if ui { (font(UI_FONT), px(12.)) } else { (code_font(), text_size) };
            let run = TextRun {
                len: text.len(),
                font,
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(text.into(), size, &[run], None)
        };
        for visual in first..self.visuals.len() {
            let top = bounds.top() + px(self.tops[visual]) - start;
            if top > bounds.bottom() {
                break;
            }
            let height = px(self.tops[visual + 1] - self.tops[visual]);
            for pane in 0..self.panes() {
                let left = bounds.left() + pane_width * pane as f32;
                let area = Bounds::new(point(left, top), size(pane_width, height));
                if let Visual::Fold { len, .. } = self.visuals[visual] {
                    frame.under.push(fill(area, t.panel));
                    let text = label(format!("⋯  {len} unchanged lines"), t.muted.into(), true, window);
                    frame.labels.push((text, point(left + gutter, top), px(FOLD_LINE)));
                    if pane == 0 {
                        let wide = Bounds::new(point(bounds.left(), top), size(bounds.size.width, height));
                        frame.folds.push(window.insert_hitbox(wide, HitboxBehavior::Normal));
                    }
                    continue;
                }
                let Some((row, text)) = self.side(pane, visual) else {
                    frame.under.push(fill(area, t.panel));
                    continue;
                };
                let diff = self.view != View::Code;
                let removed = diff && row.mark == Mark::Removed;
                match row.mark {
                    Mark::Added if diff => frame.under.push(fill(area, t.added_line)),
                    Mark::Removed if diff => frame.under.push(fill(area, t.removed_line)),
                    _ => {}
                }
                if diff && row.hunk == Some(self.hunk) {
                    let bar = Bounds::new(area.origin, size(px(3.), height));
                    frame.over.push(fill(bar, t.accent));
                }
                if row.new.is_some() && row.new == self.line && (pane == 1 || self.view != View::Split) {
                    frame.over.push(outline(area, t.accent, BorderStyle::Solid));
                }

                let old_side = self.old_side(pane);
                let deleted = document.change.as_ref().is_some_and(|it| it.status == Status::Deleted);
                let number = if old_side || deleted { row.old } else { row.new };
                if let Some(number) = number.filter(|_| !removed || old_side || deleted) {
                    let text = label((number + 1).to_string(), t.faint.into(), false, window);
                    let x = left + gutter - self.zoomed(SIGN_WIDTH + 10.) - text.width();
                    frame.labels.push((text, point(x, top), line_height));
                }
                if diff && row.mark != Mark::Same {
                    let (sign, color) = if removed { ("−", t.removed) } else { ("+", t.added) };
                    let text = label(sign.into(), color.into(), false, window);
                    let x = left + gutter - self.zoomed(SIGN_WIDTH);
                    frame.labels.push((text, point(x, top), line_height));
                }
                let marked = row.new.is_some_and(|line| self.marks.contains(&line));
                if marked && self.view != View::Split && row.mark != Mark::Removed {
                    let text = label("◆".into(), t.accent.into(), false, window);
                    frame.labels.push((text, point(left + px(5.), top), line_height));
                }

                let (shown, cut) = shown(text);
                let shown = Arc::new(shown);
                let side = if old_side || row.mark == Mark::Removed { &document.old } else { &document.new };
                let line = if old_side || row.mark == Mark::Removed { row.old } else { row.new };
                let words: &[Range<usize>] = if diff { &row.words } else { &[] };
                let mut looks: Vec<(usize, Hsla, Option<Hsla>)> = Vec::new();
                for piece in side.pieces(line.unwrap_or(0), words) {
                    let plain = if removed { t.removed_text } else { t.text };
                    let color =
                        if piece.word { t.strong } else { piece.role.map_or(plain, |role| ink(role, t)) };
                    let back = if removed { t.removed_word } else { t.added_word };
                    let end = shown.to_shown(piece.range.end.min(cut));
                    looks.push((end, color.into(), piece.word.then(|| back.into())));
                }
                looks.push((shown.text.len(), t.muted.into(), None));
                let on_disk = row.new.filter(|_| !old_side && row.mark != Mark::Removed);
                let wrong: Vec<(Range<usize>, Hsla, &Problem)> = self
                    .problems
                    .iter()
                    .filter(|problem| Some(problem.line) == on_disk)
                    .map(|problem| {
                        let place = |utf16| byte(text, utf16).min(cut);
                        let mut range = place(problem.start)..problem.end.map_or(cut, place);
                        if range.is_empty() {
                            // Some problems are only a point.
                            range = Buffer::new(text).word_at(range.start);
                        }
                        let color = match problem.severity {
                            Severity::Error => t.removed,
                            Severity::Warning => t.modified,
                            Severity::Info => t.muted,
                        };
                        (shown.to_shown(range.start)..shown.to_shown(range.end), color.into(), problem)
                    })
                    .collect();
                let edges = wrong.iter().flat_map(|it| [it.0.start, it.0.end]);
                let mut cuts: Vec<usize> = looks.iter().map(|look| look.0).chain(edges).collect();
                cuts.sort_unstable();

                let mut parts = if self.wrap { breaks(&shown, zoom, wrap_width, window) } else { Vec::new() };
                parts.push(shown.text.len());
                let mut from = 0;
                for (index, to) in parts.into_iter().enumerate() {
                    let mut at = from;
                    let mut runs = Vec::new();
                    let mut look = looks.iter().peekable();
                    for cut in &cuts {
                        let end = (*cut).min(to);
                        while look.next_if(|look| look.0 <= at).is_some() {}
                        let Some((_, color, back)) = look.peek().filter(|_| end > at) else { continue };
                        let line = wrong.iter().find(|it| it.0.contains(&at)).map(|it| UnderlineStyle {
                            thickness: px(1.5),
                            color: Some(it.1),
                            wavy: true,
                        });
                        runs.push(TextRun {
                            len: end - at,
                            font: code_font(),
                            color: *color,
                            background_color: *back,
                            underline: line,
                            strikethrough: None,
                        });
                        at = end;
                    }
                    let text = shown.text[from..to].to_string().into();
                    let line = window.text_system().shape_line(text, text_size, &runs, None);
                    self.widest = self.widest.max(line.width());
                    let x = frame.texts[pane].left() - self.scroll.x;
                    let origin = point(x, top + line_height * index as f32);
                    for (range, _, problem) in &wrong {
                        let range = range.start.max(from)..range.end.min(to);
                        if range.is_empty() {
                            continue;
                        }
                        let x = |at: usize| origin.x + line.x_for_index(at - from);
                        let area = Bounds::from_corners(
                            point(x(range.start), origin.y),
                            point(x(range.end), origin.y + line_height),
                        );
                        self.wrong.push((area.intersect(&frame.texts[pane]), problem.message.clone().into()));
                    }
                    self.drawn.push(Drawn {
                        pane,
                        visual,
                        part: from..to,
                        shown: shown.clone(),
                        line,
                        origin,
                    });
                    from = to;
                }
            }
        }
        if let Some(selection) = self.selection {
            let (from, to) = (selection.from.min(selection.to), selection.from.max(selection.to));
            for drawn in self.drawn.iter().filter(|it| it.pane == selection.pane) {
                if from == to || drawn.visual < from.visual || drawn.visual > to.visual {
                    continue;
                }
                let start = if drawn.visual == from.visual { drawn.shown.to_shown(from.byte) } else { 0 };
                let end = if drawn.visual == to.visual { drawn.shown.to_shown(to.byte) } else { usize::MAX };
                if start > drawn.part.end || end < drawn.part.start {
                    continue;
                }
                let x = |at: usize| {
                    let at = at.clamp(drawn.part.start, drawn.part.end) - drawn.part.start;
                    drawn.origin.x + drawn.line.x_for_index(at)
                };
                // A chosen line break is a little wider than the text.
                let more = if end == usize::MAX { px(6.) } else { px(0.) };
                let mark = Bounds::from_corners(
                    point(x(start), drawn.origin.y),
                    point(x(end.min(drawn.part.end)) + more, drawn.origin.y + line_height),
                )
                .intersect(&frame.texts[drawn.pane]);
                frame.under.push(fill(mark, Hsla::from(t.accent).opacity(0.3)));
            }
        }
        if self.view == View::Split {
            let line = Bounds::new(
                point(bounds.left() + pane_width - px(1.), bounds.top()),
                size(px(1.), bounds.size.height),
            );
            frame.over.push(fill(line, t.border));
        }
        let thumb = |bounds| fill(bounds, Hsla::from(t.muted).opacity(0.4)).corner_radii(px(3.));
        frame.over.extend(self.vertical_thumb().map(thumb));
        for pane in 0..self.panes() {
            frame.over.extend(self.horizontal_thumb(pane, &frame.texts[pane]).map(thumb));
        }
        frame
    }

    fn vertical_thumb(&self) -> Option<Bounds<Pixels>> {
        let farthest = self.farthest(px(0.)).y;
        let track = self.bounds.size.height;
        if farthest <= px(0.) {
            return None;
        }
        let long = (track * (track / (track + farthest))).max(px(28.)).min(track);
        let top = self.bounds.top() + (track - long) * (self.scroll.y / farthest);
        Some(Bounds::new(point(self.bounds.right() - px(9.), top), size(px(6.), long)))
    }

    fn horizontal_thumb(&self, _: usize, text: &Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let farthest = self.farthest(text.size.width).x;
        let track = text.size.width - px(12.);
        if farthest <= px(0.) {
            return None;
        }
        let long = (track * (text.size.width / (text.size.width + farthest))).max(px(28.)).min(track);
        let left = text.left() + (track - long) * (self.scroll.x / farthest);
        Some(Bounds::new(point(left, self.bounds.bottom() - px(9.)), size(long, px(6.))))
    }

    fn visual_at(&self, y: Pixels) -> usize {
        let y = f32::from(y - self.bounds.top() + self.scroll.y) - EDGE;
        self.tops.partition_point(|top| *top <= y).saturating_sub(1).min(self.visuals.len().saturating_sub(1))
    }

    /// The letter closest to a point, in one pane.
    fn spot(&self, pane: usize, position: Point<Pixels>) -> Option<Spot> {
        let near = |it: &&Drawn| {
            let distance = position.y - it.origin.y - self.line_height() / 2.;
            f32::from(distance.abs()) as i64
        };
        let drawn = self.drawn.iter().filter(|it| it.pane == pane).min_by_key(near)?;
        let (_, text) = self.side(pane, drawn.visual)?;
        let inside = drawn.line.closest_index_for_x(position.x - drawn.origin.x);
        let byte = drawn.shown.of_shown(drawn.part.start + inside).min(text.len());
        Some(Spot { visual: drawn.visual, byte })
    }

    fn press(
        &mut self,
        event: &MouseDownEvent,
        texts: &[Bounds<Pixels>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        cx.notify();
        let position = event.position;
        if let Some(thumb) = self.vertical_thumb()
            && position.x >= thumb.left() - px(3.)
        {
            let grab =
                if thumb.contains(&position) { position.y - thumb.top() } else { thumb.size.height / 2. };
            self.drag = Some(Drag::Vertical(grab));
            return self.pull(position, texts);
        }
        for (pane, text) in texts.iter().enumerate() {
            if let Some(thumb) = self.horizontal_thumb(pane, text)
                && position.y >= thumb.top() - px(3.)
                && text.contains(&position)
            {
                let grab =
                    if thumb.contains(&position) { position.x - thumb.left() } else { thumb.size.width / 2. };
                self.drag = Some(Drag::Horizontal { pane, grab });
                return self.pull(position, texts);
            }
        }
        let visual = self.visual_at(position.y);
        if let Some(Visual::Fold { start, .. }) = self.visuals.get(visual).copied() {
            self.opened.insert(start);
            self.want = self.want_place();
            self.selection = None;
            self.wrapped_for = None;
            return;
        }
        let pane = ((position.x - self.bounds.left()) / self.bounds.size.width * texts.len() as f32) as usize;
        let pane = pane.min(texts.len() - 1);
        let Some(spot) = self.spot(pane, position) else { return };
        let Some((row, text)) = self.side(pane, spot.visual) else { return };
        if let (true, Some(line)) = (event.modifiers.secondary(cx), row.new) {
            cx.emit(CodeEvent::Definition { line, column: spot.byte });
            return;
        }
        let hunk = row.hunk;
        let range = match event.click_count {
            1 => spot.byte..spot.byte,
            2 => Buffer::new(text).word_at(spot.byte),
            _ => 0..text.len(),
        };
        let at = |byte| Spot { visual: spot.visual, byte };
        self.selection = match self.selection {
            Some(old) if event.modifiers.shift && old.pane == pane => Some(Selection { to: spot, ..old }),
            _ => Some(Selection { pane, from: at(range.start), to: at(range.end) }),
        };
        self.drag = Some(Drag::Select);
        if let Some(hunk) = hunk.filter(|hunk| *hunk != self.hunk && self.view != View::Code) {
            self.hunk = hunk;
            cx.emit(CodeEvent::Picked);
        }
    }

    /// Follows the mouse while a button is down.
    fn pull(&mut self, position: Point<Pixels>, texts: &[Bounds<Pixels>]) {
        match self.drag {
            Some(Drag::Select) => {
                let Some(pane) = self.selection.map(|it| it.pane) else { return };
                if let Some(spot) = self.spot(pane, position)
                    && let Some(selection) = &mut self.selection
                {
                    selection.to = spot;
                }
                let beyond = (position.y - self.bounds.bottom()).max(px(0.))
                    + (position.y - self.bounds.top()).min(px(0.));
                self.scroll.y += beyond * 0.5;
                if let Some(text) = texts.get(pane) {
                    let beyond =
                        (position.x - text.right()).max(px(0.)) + (position.x - text.left()).min(px(0.));
                    self.scroll.x += beyond * 0.3;
                }
            }
            Some(Drag::Vertical(grab)) => {
                let Some(thumb) = self.vertical_thumb() else { return };
                let room = self.bounds.size.height - thumb.size.height;
                self.scroll.y =
                    self.farthest(px(0.)).y * ((position.y - grab - self.bounds.top()) / room.max(px(1.)));
            }
            Some(Drag::Horizontal { pane, grab }) => {
                let Some(text) = texts.get(pane) else { return };
                let Some(thumb) = self.horizontal_thumb(pane, text) else { return };
                let room = text.size.width - px(12.) - thumb.size.width;
                let share = (position.x - grab - text.left()) / room.max(px(1.));
                self.scroll.x = self.farthest(text.size.width).x * share;
            }
            None => {}
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        let (from, to) = (selection.from.min(selection.to), selection.from.max(selection.to));
        let lines = (from.visual..=to.visual).filter_map(|visual| {
            let (_, text) = self.side(selection.pane, visual)?;
            let start = if visual == from.visual { from.byte } else { 0 };
            let end = if visual == to.visual { to.byte } else { text.len() };
            text.get(start..end)
        });
        Some(lines.collect::<Vec<_>>().join("\n")).filter(|text| !text.is_empty())
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        let pane = self.selection.map_or(self.panes() - 1, |it| it.pane);
        let last = self.visuals.len().saturating_sub(1);
        let byte = self.side(pane, last).map_or(0, |it| it.1.len());
        self.selection = Some(Selection { pane, from: Spot::default(), to: Spot { visual: last, byte } });
        cx.notify();
    }

    pub fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let press = &event.keystroke;
        let line = self.line_height();
        let page = self.bounds.size.height - line * 2.;
        let by = match (press.key.as_str(), press.modifiers) {
            ("up", m) if !m.modified() => point(px(0.), -line),
            ("down", m) if !m.modified() => point(px(0.), line),
            ("left", m) if !m.modified() => point(px(-40.), px(0.)),
            ("right", m) if !m.modified() => point(px(40.), px(0.)),
            ("pageup", _) => point(px(0.), -page),
            ("pagedown", _) => point(px(0.), page),
            ("space", m) if !m.modified() || m == Modifiers::shift() => {
                point(px(0.), if m.shift { -page } else { page })
            }
            ("home", _) => point(px(0.), px(f32::MIN / 4.)),
            ("end", _) => point(px(0.), px(f32::MAX / 4.)),
            ("up", m) if m.secondary(cx) => point(px(0.), px(f32::MIN / 4.)),
            ("down", m) if m.secondary(cx) => point(px(0.), px(f32::MAX / 4.)),
            _ => return,
        };
        self.scroll += by;
        cx.stop_propagation();
        cx.notify();
    }
}

pub fn ink(role: Ink, t: &Theme) -> gpui::Rgba {
    match role {
        Ink::Keyword => t.keyword,
        Ink::String => t.string,
        Ink::Function => t.function,
        Ink::Type => t.kind,
        Ink::Comment => t.comment,
    }
}

/// The text to draw and how many bytes of the line are in it.
fn shown(line: &str) -> (Shown, usize) {
    let cut = line.floor_char_boundary(LONGEST);
    let mut shown = Shown::new(&line[..cut]);
    if cut < line.len() {
        shown.text.push('…');
    }
    (shown, cut)
}

/// Where a line continues on the next row.
fn breaks(shown: &Shown, zoom: f32, width: Pixels, window: &mut Window) -> Vec<usize> {
    let mut wrapper = window.text_system().line_wrapper(code_font(), px(CODE_SIZE * zoom));
    let text = [LineFragment::text(&shown.text)];
    wrapper.wrap_line(&text, width, IndentAdjustment::NoIndent).map(|it| it.ix).collect()
}

fn visuals(document: &Document, view: View, fold: bool, opened: &HashSet<usize>) -> Vec<Visual> {
    let rows = &document.rows;
    let one = |row| Visual::Line { left: None, right: Some(row) };
    if view == View::Code || document.hunks.is_empty() {
        let deleted = document.change.as_ref().is_some_and(|it| it.status == Status::Deleted);
        let kept = (0..rows.len()).filter(|row| deleted || rows[*row].mark != Mark::Removed);
        return match view {
            View::Split => kept.map(|row| Visual::Line { left: Some(row), right: Some(row) }).collect(),
            _ => kept.map(one).collect(),
        };
    }
    let items = if fold { diff::fold(rows, opened) } else { (0..rows.len()).map(Item::Row).collect() };
    match view {
        View::Split => {
            let pairs = diff::pairs(&items, rows);
            let visual = |pair| match pair {
                Pair::Both(row) => Visual::Line { left: Some(row), right: Some(row) },
                Pair::Change { left, right } => Visual::Line { left, right },
                Pair::Fold { start, len } => Visual::Fold { start, len },
            };
            pairs.into_iter().map(visual).collect()
        }
        _ => {
            let visual = |item| match item {
                Item::Row(row) => one(row),
                Item::Fold { start, len } => Visual::Fold { start, len },
            };
            items.into_iter().map(visual).collect()
        }
    }
}

impl Render for CodeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("code")
            .role(Role::Document)
            .aria_label("Code")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if let Some(text) = this.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .child(Rows(cx.entity()))
    }
}

struct Rows(Entity<CodeView>);

struct Frame {
    hitbox: Hitbox,
    folds: Vec<Hitbox>,
    under: Vec<PaintQuad>,
    /// Line numbers, signs and fold labels.
    labels: Vec<(ShapedLine, Point<Pixels>, Pixels)>,
    /// Where the text of each pane goes.
    texts: Vec<Bounds<Pixels>>,
    over: Vec<PaintQuad>,
}

impl Element for Rows {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let (t, zoom) = (theme(cx), zoom(cx));
        let frame = self.0.update(cx, |view, _| view.prepare(bounds, zoom, t, window));
        let view = self.0.read(cx);
        if let Some((_, text)) = view.over.and_then(|over| view.wrong.get(over)).cloned() {
            let (view, mouse_position) = (tip(text)(window, cx), window.mouse_position());
            window.set_tooltip(AnyTooltip {
                view,
                mouse_position,
                check_visible_and_update: Rc::new(|_, _, _| true),
            });
        }
        frame
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.0.clone();
        let height = view.read(cx).line_height();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in frame.under.drain(..) {
                window.paint_quad(quad);
            }
            for (text, at, height) in &frame.labels {
                let _ = text.paint(*at, *height, TextAlign::Left, None, window, cx);
            }
            let drawn = view.update(cx, |view, _| std::mem::take(&mut view.drawn));
            for (pane, text) in frame.texts.iter().enumerate() {
                window.with_content_mask(Some(ContentMask { bounds: *text }), |window| {
                    for piece in drawn.iter().filter(|it| it.pane == pane) {
                        let at = piece.origin;
                        let _ = piece.line.paint_background(at, height, TextAlign::Left, None, window, cx);
                        let _ = piece.line.paint(at, height, TextAlign::Left, None, window, cx);
                    }
                });
            }
            view.update(cx, |view, _| view.drawn = drawn);
            for quad in frame.over.drain(..) {
                window.paint_quad(quad);
            }
        });
        window.set_cursor_style(CursorStyle::IBeam, &frame.hitbox);
        for fold in &frame.folds {
            window.set_cursor_style(CursorStyle::PointingHand, fold);
        }
        let hitbox = frame.hitbox.clone();
        let texts: Arc<[Bounds<Pixels>]> = std::mem::take(&mut frame.texts).into();
        window.on_mouse_event({
            let (view, hitbox) = (view.clone(), hitbox.clone());
            move |event: &ScrollEvent, phase, window, cx| {
                if phase.bubble() && hitbox.should_handle_scroll(window) {
                    let mut by = event.delta.pixel_delta(height);
                    // A finger never moves exactly straight.
                    if by.x.abs() < by.y.abs() * 0.5 {
                        by.x = px(0.);
                    }
                    view.update(cx, |view, cx| {
                        view.scroll -= by;
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let (view, texts) = (view.clone(), texts.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    view.update(cx, |view, cx| view.press(event, &texts, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let view = view.clone();
            move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.capture() && event.dragging() && view.read(cx).drag.is_some() {
                    view.update(cx, |view, cx| {
                        view.pull(event.position, &texts);
                        cx.notify();
                    });
                } else if phase.bubble() {
                    let over = view.read(cx).wrong.iter().position(|it| it.0.contains(&event.position));
                    if over != view.read(cx).over {
                        view.update(cx, |view, cx| {
                            view.over = over;
                            cx.notify();
                        });
                    }
                }
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && view.read(cx).drag.is_some() {
                view.update(cx, |view, _| view.drag = None);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::core::git::{Change, Kind};
    use crate::core::review::Sides;
    use crate::theme::ThemeId;
    use crate::ui::kit::Look;

    fn modified(base: &str, disk: &str) -> Arc<Document> {
        let change = Change {
            path: "a.go".into(),
            from: None,
            status: Status::Modified,
            old: None,
            new: None,
            added: 0,
            removed: 0,
            kind: Kind::Text,
            program: false,
        };
        let sides = Sides { base: Some(base.into()), disk: Some(disk.into()) };
        Arc::new(Document::new("a.go", Some(change), sides))
    }

    /// Lines `0..count`, with `edits` written differently.
    fn text(count: usize, edits: &[usize]) -> String {
        let line =
            |at| if edits.contains(&at) { format!("line {at} is new\n") } else { format!("line {at}\n") };
        (0..count).map(line).collect()
    }

    fn open(document: Arc<Document>, cx: &mut TestAppContext) -> (Entity<CodeView>, VisualTestContext) {
        cx.update(|cx| {
            cx.set_global(Look { theme: ThemeId::Khana, text: CODE_SIZE });
            crate::ui::bind_edit_keys(cx);
        });
        let window = cx.add_window(|_, cx| CodeView::new(cx));
        let view = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        view.update(&mut cx, |view, cx| view.show(Some(document), None, cx));
        cx.run_until_parked();
        (view, cx)
    }

    /// The text on screen in one pane.
    fn screen(view: &Entity<CodeView>, pane: usize, cx: &VisualTestContext) -> Vec<String> {
        view.read_with(cx, |view, _| {
            let pieces = view.drawn.iter().filter(|it| it.pane == pane);
            pieces.map(|it| it.shown.text[it.part.clone()].to_string()).collect()
        })
    }

    fn place(view: &Entity<CodeView>, wanted: &str, cx: &VisualTestContext) -> Point<Pixels> {
        view.read_with(cx, |view, _| {
            let drawn = view.drawn.iter().find(|it| it.shown.text[it.part.clone()].contains(wanted));
            let drawn = drawn.unwrap_or_else(|| panic!("{wanted} is not on screen"));
            let at = drawn.shown.text[drawn.part.clone()].find(wanted).unwrap();
            drawn.origin + point(drawn.line.x_for_index(at), px(8.))
        })
    }

    #[gpui::test]
    fn unchanged_lines_are_folded_until_they_are_clicked(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified(&text(30, &[]), &text(30, &[15])), cx);
        assert_eq!(
            screen(&view, 0, &cx),
            ["line 12", "line 13", "line 14", "line 15", "line 15 is new", "line 16", "line 17", "line 18"]
        );
        let fold = view.read_with(&cx, |view, _| view.bounds.origin + point(px(200.), px(EDGE + 10.)));
        cx.simulate_click(fold, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(screen(&view, 0, &cx)[0], "line 0");
    }

    #[gpui::test]
    fn both_sides_show_their_own_text(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified("a\nb\nc\n", "a\nB\nnew\nc\n"), cx);
        view.update(&mut cx, |view, cx| view.set(View::Split, false, true, cx));
        cx.run_until_parked();
        assert_eq!(screen(&view, 0, &cx), ["a", "b", "c"]);
        assert_eq!(screen(&view, 1, &cx), ["a", "B", "new", "c"]);
    }

    #[gpui::test]
    fn the_code_view_has_no_removed_lines(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified("a\nb\nc\n", "a\nB\nc\n"), cx);
        view.update(&mut cx, |view, cx| view.set(View::Code, false, true, cx));
        cx.run_until_parked();
        assert_eq!(screen(&view, 0, &cx), ["a", "B", "c"]);
    }

    #[gpui::test]
    fn a_big_file_draws_only_what_is_on_screen_and_jumps_to_a_change(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified(&text(50_000, &[]), &text(50_000, &[10, 40_000])), cx);
        view.update(&mut cx, |view, cx| view.set(View::Unified, false, false, cx));
        cx.run_until_parked();
        assert!(screen(&view, 0, &cx).len() < 200);
        view.update(&mut cx, |view, cx| view.go(Want::Hunk(1), cx));
        cx.run_until_parked();
        assert!(screen(&view, 0, &cx).contains(&"line 40000 is new".into()));
    }

    #[gpui::test]
    fn going_to_a_line_opens_what_hides_it(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified(&text(900, &[]), &text(900, &[10])), cx);
        view.update(&mut cx, |view, cx| view.go(Want::Line(700), cx));
        cx.run_until_parked();
        assert!(screen(&view, 0, &cx).contains(&"line 700".into()));
    }

    #[gpui::test]
    fn long_lines_continue_on_the_next_row(cx: &mut TestAppContext) {
        let long = "word ".repeat(200);
        let (view, mut cx) = open(modified("a\n", &format!("a\n{long}\nend\n")), cx);
        view.update(&mut cx, |view, cx| view.set(View::Unified, true, true, cx));
        cx.run_until_parked();
        let rows = screen(&view, 0, &cx);
        assert!(rows.len() > 4, "{rows:?}");
        assert_eq!(rows[1..rows.len() - 1].concat(), long);
        let (top, end) =
            view.read_with(&cx, |view, _| (view.drawn[0].origin.y, view.drawn.last().unwrap().origin.y));
        assert_eq!(end - top, px(CODE_LINE * (rows.len() - 1) as f32));
    }

    #[gpui::test]
    fn larger_text_takes_more_room_and_stays_at_the_same_line(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified(&text(900, &[]), &text(900, &[10])), cx);
        view.update(&mut cx, |view, cx| view.go(Want::Line(400), cx));
        cx.run_until_parked();
        let first = |cx: &VisualTestContext| {
            view.read_with(cx, |view, _| {
                let (one, two) = (&view.drawn[0], &view.drawn[1]);
                (one.shown.text.clone(), two.origin.y - one.origin.y, one.line.width())
            })
        };
        let (line, height, width) = first(&cx);
        for (size, times) in [(CODE_SIZE * 2., 2.), (CODE_SIZE, 1.)] {
            cx.update(|window, cx| {
                cx.set_global(Look { theme: ThemeId::Khana, text: size });
                window.refresh();
            });
            cx.run_until_parked();
            assert_eq!(first(&cx), (line.clone(), height * times, width * times));
        }
    }

    #[gpui::test]
    fn text_is_copied_as_it_is_in_the_file(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified("a\n", "a\n\tfirst := 1\n\tlast := 2\n"), cx);
        let (from, to) = (place(&view, "first", &cx), place(&view, " := 2", &cx));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" });
        assert_eq!(cx.read_from_clipboard().and_then(|it| it.text()), Some("first := 1\n\tlast".into()));
    }

    #[gpui::test]
    fn a_click_picks_the_change_under_it(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified(&text(20, &[]), &text(20, &[3, 12])), cx);
        let at = place(&view, "line 12 is new", &cx);
        cx.simulate_click(at, Modifiers::none());
        assert_eq!(view.read_with(&cx, |view, _| view.hunk), 1);
        assert_eq!(view.read_with(&cx, |view, _| view.caret()), Some((12, 0)));
    }

    #[gpui::test]
    fn a_very_long_line_is_cut(cx: &mut TestAppContext) {
        let (view, cx) = open(modified("", &"x".repeat(3_000_000)), cx);
        assert_eq!(screen(&view, 0, &cx)[0].len(), LONGEST + "…".len());
    }

    #[gpui::test]
    fn an_edit_below_does_not_move_the_page(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified(&text(900, &[]), &text(900, &[10])), cx);
        view.update(&mut cx, |view, cx| view.go(Want::Line(400), cx));
        cx.run_until_parked();
        let before = screen(&view, 0, &cx)[0].clone();
        view.update(&mut cx, |view, cx| {
            view.show(Some(modified(&text(900, &[]), &text(900, &[10, 800]))), None, cx)
        });
        cx.run_until_parked();
        assert_eq!(screen(&view, 0, &cx)[0], before);
    }

    #[gpui::test]
    fn a_problem_is_underlined_and_explained(cx: &mut TestAppContext) {
        let (view, mut cx) = open(modified("a\nfunc 😀 old()\n", "a\nfunc 😀 new()\n"), cx);
        let problem = Problem {
            severity: Severity::Error,
            line: 1,
            start: 8,
            end: Some(11),
            message: "new is not defined".into(),
        };
        view.update(&mut cx, |view, cx| view.set_problems(vec![problem], cx));
        cx.run_until_parked();
        let wrong = view.read_with(&cx, |view, _| view.wrong[0].0);
        assert_eq!(view.read_with(&cx, |view, _| view.wrong.len()), 1, "the old line has no problem");
        let name = place(&view, "new()", &cx);
        assert!((wrong.left() - name.x).abs() < px(1.) && wrong.contains(&name));
        cx.simulate_mouse_move(name + point(px(4.), px(0.)), None, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(view.read_with(&cx, |view, _| view.over), Some(0));
    }
}
