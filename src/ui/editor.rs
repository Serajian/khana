//! Text fields and the small file editor.

use std::ops::Range;
use std::sync::Arc;

use gpui::accesskit::Role;
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollEvent, ShapedLine, SharedString, Style, Task, TextAlign, TextRun, UTF16Selection,
    UnderlineStyle, Window, actions, div, fill, font, point, prelude::*, px, relative, size,
};

use super::code::ink;
use super::kit::{CODE_LINE, CODE_SIZE, UI_FONT, code_font, theme, zoom};
use crate::core::buffer::{Buffer, Move, Shown};
use crate::core::document::{Piece, colours, pieces};
use crate::core::syntax::{self, Lang, Span};

actions!(edit, [Undo, Redo, Cut, Copy, Paste, SelectAll]);

pub enum EditorEvent {
    Changed,
    Enter,
    Escape,
    Save,
    Up,
    Down,
    Tab {
        back: bool,
    },
    /// Backspace in an empty field.
    Empty,
    Blur,
}

pub struct Editor {
    focus: FocusHandle,
    buffer: Buffer,
    /// What an input method is still composing.
    marked: Option<Range<usize>>,
    label: SharedString,
    pub placeholder: SharedString,
    /// A whole file in the code font, or one line in the interface font.
    file: bool,
    lang: Option<Lang>,
    /// The colours of `coloured`, which is the text of the buffer.
    spans: Vec<Span>,
    coloured: Arc<str>,
    colouring: Option<Task<()>>,
    font_size: Pixels,
    strong: bool,
    scroll: Point<Pixels>,
    /// Scroll to the cursor with the next frame.
    follow: bool,
    selecting: bool,
    bounds: Bounds<Pixels>,
    drawn: Vec<(usize, Shown, ShapedLine)>,
    widest: Pixels,
    _blur: gpui::Subscription,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Editor {
    pub fn field(label: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        let _blur = cx.on_blur(&focus, window, |this: &mut Self, _, cx| {
            this.marked = None;
            cx.emit(EditorEvent::Blur);
        });
        Editor {
            focus,
            buffer: Buffer::new(""),
            marked: None,
            label: label.into(),
            placeholder: SharedString::default(),
            file: false,
            lang: None,
            spans: Vec::new(),
            coloured: "".into(),
            colouring: None,
            font_size: px(13.),
            strong: false,
            scroll: Point::default(),
            follow: false,
            selecting: false,
            bounds: Bounds::default(),
            drawn: Vec::new(),
            widest: px(0.),
            _blur,
        }
    }

    pub fn file(path: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut editor = Self::field("Edit file", window, cx);
        editor.buffer = Buffer::new(text);
        editor.file = true;
        editor.lang = Lang::of(path);
        // These are there with the first frame, so that nothing flickers when an edit starts.
        editor.spans = editor.lang.map(|lang| colours(lang, text)).unwrap_or_default();
        editor.coloured = text.into();
        editor.font_size = px(CODE_SIZE);
        editor
    }

    /// Colours the text the way the new name of its file asks for.
    pub fn rename(&mut self, path: &str, cx: &mut Context<Self>) {
        self.lang = Lang::of(path);
        self.spans.clear();
        self.colouring = None;
        self.colour(cx);
        cx.notify();
    }

    pub fn sized(mut self, size: f32, strong: bool) -> Self {
        self.font_size = px(size);
        self.strong = strong;
        self
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer = Buffer::new(text);
        self.marked = None;
        self.buffer.go(Move::End, false);
        self.follow = true;
        cx.notify();
    }

    /// Takes a text that somebody else has written. The cursor stays at its words.
    pub fn renew(&mut self, text: &str, cx: &mut Context<Self>) {
        self.marked = None;
        self.buffer.renew(text);
        self.colour(cx);
        cx.notify();
    }

    /// The line of the cursor.
    pub fn line(&self) -> usize {
        self.buffer.line_of(self.buffer.cursor)
    }

    /// The line of the cursor and the byte in it.
    pub fn place(&self) -> (usize, usize) {
        let line = self.line();
        (line, self.buffer.cursor - self.buffer.lines()[line].start)
    }

    pub fn text_of(&self, line: usize) -> &str {
        &self.text()[self.buffer.lines()[line].clone()]
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.buffer.select(0..self.buffer.text().len());
        cx.notify();
    }

    /// Puts the cursor into a line and shows it.
    pub fn go_to(&mut self, line: usize, byte: usize, cx: &mut Context<Self>) {
        let line = &self.buffer.lines()[line.min(self.buffer.lines().len() - 1)];
        let at = (line.start + byte).min(line.end);
        self.buffer.select(at..at);
        self.follow = true;
        cx.notify();
    }

    fn line_height(&self) -> Pixels {
        (self.font_size * if self.file { CODE_LINE / CODE_SIZE } else { 1.4 }).round()
    }

    /// The colours move with the text at once. New ones follow without holding up the keys.
    fn colour(&mut self, cx: &mut Context<Self>) {
        let Some(lang) = self.lang else { return };
        let text: Arc<str> = self.buffer.text().into();
        syntax::shift(&mut self.spans, &self.coloured, &text);
        self.coloured = text;
        if self.colouring.is_none() {
            self.look_for_colours(lang, cx);
        }
    }

    fn look_for_colours(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let text = self.coloured.clone();
        self.colouring = Some(cx.spawn(async move |this, cx| {
            let found = cx.background_spawn({
                let text = text.clone();
                async move { colours(lang, &text) }
            });
            let found = found.await;
            this.update(cx, |this, cx| {
                this.colouring = None;
                if !Arc::ptr_eq(&this.coloured, &text) {
                    return this.look_for_colours(lang, cx);
                }
                this.spans = found;
                cx.notify();
            })
            .ok();
        }));
    }

    /// A line in parts of one colour. What is still being composed is marked.
    fn pieces(&self, line: usize) -> Vec<Piece> {
        let line = self.buffer.lines()[line].clone();
        let inside = |at: usize| at.clamp(line.start, line.end) - line.start;
        let marked = self.marked.as_ref().map(|it| inside(it.start)..inside(it.end));
        pieces(&self.spans, line, marked.as_slice())
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.colour(cx);
        self.follow = true;
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn edit(&mut self, cx: &mut Context<Self>, act: impl FnOnce(&mut Buffer)) {
        self.marked = None;
        act(&mut self.buffer);
        self.changed(cx);
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let range = self.buffer.selection();
        if !range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buffer.text()[range].into()));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        let text = text.replace("\r\n", "\n");
        let text = if self.file { text } else { text.trim_end_matches('\n').replace('\n', " ") };
        self.edit(cx, |buffer| buffer.insert(&text));
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let press = &event.keystroke;
        let mac = cfg!(target_os = "macos");
        let m = press.modifiers;
        // The main modifier of the system, and the one that moves over words.
        let main = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        if self.marked.is_some() {
            return;
        }
        let page = (self.bounds.size.height / self.line_height()).floor().max(1.) as usize;
        let to = match press.key.as_str() {
            "left" if mac && main => Move::LineStart,
            "right" if mac && main => Move::LineEnd,
            "left" if word => Move::WordLeft,
            "right" if word => Move::WordRight,
            "left" => Move::Left,
            "right" => Move::Right,
            "up" if mac && main => Move::Start,
            "down" if mac && main => Move::End,
            "up" if self.file => Move::Up(1),
            "down" if self.file => Move::Down(1),
            "pageup" if self.file => Move::Up(page),
            "pagedown" if self.file => Move::Down(page),
            "home" if main => Move::Start,
            "end" if main => Move::End,
            "home" => Move::LineStart,
            "end" => Move::LineEnd,
            "a" if mac && m.control => Move::LineStart,
            "e" if mac && m.control => Move::LineEnd,
            key => {
                let event = match key {
                    "backspace" if self.buffer.text().is_empty() => Some(EditorEvent::Empty),
                    "backspace" | "delete" => {
                        let back = key == "backspace";
                        let to = match () {
                            _ if mac && main => {
                                if back {
                                    Move::LineStart
                                } else {
                                    Move::LineEnd
                                }
                            }
                            _ if word => {
                                if back {
                                    Move::WordLeft
                                } else {
                                    Move::WordRight
                                }
                            }
                            _ => {
                                if back {
                                    Move::Left
                                } else {
                                    Move::Right
                                }
                            }
                        };
                        self.edit(cx, |buffer| buffer.delete(to));
                        None
                    }
                    "enter" if self.file => {
                        self.edit(cx, Buffer::new_line);
                        None
                    }
                    "tab" if self.file && !m.modified() => {
                        self.edit(cx, Buffer::indent);
                        None
                    }
                    "s" if main && self.file => Some(EditorEvent::Save),
                    "enter" => Some(EditorEvent::Enter),
                    "escape" => Some(EditorEvent::Escape),
                    "up" => Some(EditorEvent::Up),
                    "down" => Some(EditorEvent::Down),
                    "tab" if !self.file => Some(EditorEvent::Tab { back: m.shift }),
                    _ => return,
                };
                if let Some(event) = event {
                    cx.emit(event);
                }
                cx.stop_propagation();
                return;
            }
        };
        self.buffer.go(to, m.shift);
        self.follow = true;
        cx.notify();
        cx.stop_propagation();
    }

    /// The byte under a point of the window.
    fn at(&self, position: Point<Pixels>) -> usize {
        let y = position.y - self.bounds.top() + self.scroll.y;
        let line = ((y / self.line_height()).max(0.) as usize).min(self.buffer.lines().len() - 1);
        let range = self.buffer.lines()[line].clone();
        let Some((_, shown, shaped)) = self.drawn.iter().find(|it| it.0 == line) else { return range.end };
        let x = position.x - self.bounds.left() + self.scroll.x;
        (range.start + shown.of_shown(shaped.closest_index_for_x(x))).min(range.end)
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.marked = None;
        self.selecting = true;
        let at = self.at(event.position);
        match event.click_count {
            1 if event.modifiers.shift => self.buffer.cursor = at,
            1 => self.buffer.select(at..at),
            2 => self.buffer.select(self.buffer.word_at(at)),
            _ => self.buffer.select(self.buffer.lines()[self.buffer.line_of(at)].clone()),
        }
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.dragging() {
            self.buffer.cursor = self.at(event.position);
            self.follow = true;
            cx.notify();
        }
    }

    fn of_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let text = self.buffer.text();
        let at = |wanted: usize| {
            let mut units = 0;
            let found = text.char_indices().find(|(_, letter)| {
                units += letter.len_utf16();
                units > wanted
            });
            found.map_or(text.len(), |it| it.0)
        };
        at(range.start)..at(range.end)
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let units = |end: usize| self.buffer.text()[..end].encode_utf16().count();
        units(range.start)..units(range.end)
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.of_utf16(&range);
        actual.replace(self.to_utf16(&range));
        Some(self.buffer.text()[range].into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.buffer.selection()),
            reversed: self.buffer.cursor < self.buffer.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.of_utf16(&range)).or(self.marked.take());
        self.buffer.replace(range.unwrap_or(self.buffer.selection()), text);
        self.marked = None;
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.of_utf16(&range)).or(self.marked.take());
        let range = range.unwrap_or(self.buffer.selection());
        let start = range.start;
        self.buffer.replace(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(selected) = selected {
            let base = self.to_utf16(&(start..start)).start;
            let inside = self.of_utf16(&(base + selected.start..base + selected.end));
            self.buffer.select(inside);
        }
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.of_utf16(&range);
        let line = self.buffer.line_of(range.start);
        let (_, shown, shaped) = self.drawn.iter().find(|it| it.0 == line)?;
        let start = self.buffer.lines()[line].start;
        let x = |at: usize| shaped.x_for_index(shown.to_shown(at.saturating_sub(start)));
        let top = bounds.top() + self.line_height() * line as f32 - self.scroll.y;
        let left = bounds.left() - self.scroll.x;
        Some(Bounds::from_corners(
            point(left + x(range.start), top),
            point(left + x(range.end), top + self.line_height()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.at(point);
        Some(self.to_utf16(&(at..at)).start)
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let role = if self.file { Role::MultilineTextInput } else { Role::TextInput };
        div()
            .id("editor")
            .role(role)
            .aria_label(self.label.clone())
            .aria_value(if self.file {
                SharedString::default()
            } else {
                self.buffer.text().to_string().into()
            })
            .key_context(if self.file { "Editor File" } else { "Editor" })
            .track_focus(&self.focus)
            .flex_1()
            .min_w_0()
            .when(self.file, |it| it.h_full())
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.edit(cx, Buffer::undo)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.edit(cx, Buffer::redo)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                this.copy(cx);
                this.edit(cx, |buffer| buffer.insert(""));
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false),
            )
            .child(Lines(cx.entity()))
    }
}

struct Lines(Entity<Editor>);

struct Frame {
    hitbox: Hitbox,
    marks: Vec<Bounds<Pixels>>,
    cursor: Option<Bounds<Pixels>>,
    placeholder: Option<ShapedLine>,
}

impl Element for Lines {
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
        let editor = self.0.read(cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = if editor.file { relative(1.).into() } else { editor.line_height().into() };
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
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.0.update(cx, |editor, _| {
            if editor.file {
                let before = editor.line_height();
                editor.font_size = px(CODE_SIZE * zoom);
                // The same line stays at the top.
                editor.scroll.y *= editor.line_height() / before;
            }
            let font = match (editor.file, editor.strong) {
                (true, _) => code_font(),
                (false, true) => font(UI_FONT).bold(),
                (false, false) => font(UI_FONT),
            };
            let height = editor.line_height();
            let plain = if editor.strong { t.strong } else { t.text };
            let run = |len, color: Hsla, underline| TextRun {
                len,
                font: font.clone(),
                color,
                background_color: None,
                underline,
                strikethrough: None,
            };
            let shape = |line: usize, window: &mut Window| {
                let shown = Shown::new(editor.text_of(line));
                let runs = editor.pieces(line).into_iter().map(|piece| {
                    let color = piece.role.map_or(plain, |role| ink(role, t)).into();
                    let line = UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false };
                    let len = shown.to_shown(piece.range.end) - shown.to_shown(piece.range.start);
                    run(len, color, piece.word.then_some(line))
                });
                let runs: Vec<TextRun> = runs.collect();
                let text = shown.text.clone().into();
                let shaped = window.text_system().shape_line(text, editor.font_size, &runs, None);
                (line, shown, shaped)
            };

            let cursor_line = editor.buffer.line_of(editor.buffer.cursor);
            let cursor = shape(cursor_line, window);
            let cursor_x = {
                let start = editor.buffer.lines()[cursor_line].start;
                cursor.2.x_for_index(cursor.1.to_shown(editor.buffer.cursor - start))
            };
            let count = editor.buffer.lines().len();
            let mut scroll = editor.scroll;
            if editor.follow || !editor.file {
                scroll.x = scroll.x.min(cursor_x).max(cursor_x + px(8.) - bounds.size.width);
                if editor.file {
                    let top = height * cursor_line as f32;
                    let near = scroll.y.min(top).max(top + height - bounds.size.height);
                    // After a jump the lines around the cursor are on screen too.
                    let jump = (near - scroll.y).abs() > height * 2.;
                    scroll.y = if jump { top - bounds.size.height / 2. } else { near };
                }
            }
            let tall = (height * count as f32 - bounds.size.height).max(px(0.));
            scroll.y = scroll.y.clamp(px(0.), if editor.file { tall } else { px(0.) });
            scroll.x = scroll.x.max(px(0.));
            let first = (scroll.y / height) as usize;
            let last = (first + (bounds.size.height / height).ceil() as usize + 1).min(count);
            let drawn: Vec<_> = (first..last).map(|line| shape(line, window)).collect();
            let widest = drawn.iter().map(|it| it.2.width()).fold(editor.widest, Pixels::max);
            scroll.x = scroll.x.min((widest + px(24.) - bounds.size.width).max(px(0.)));

            let origin = bounds.origin - scroll;
            let selection = editor.buffer.selection();
            let mut marks = Vec::new();
            for (line, shown, shaped) in &drawn {
                let range = editor.buffer.lines()[*line].clone();
                if selection.is_empty() || selection.start > range.end || selection.end <= range.start {
                    continue;
                }
                let x = |at: usize| {
                    shaped.x_for_index(shown.to_shown(at.clamp(range.start, range.end) - range.start))
                };
                let more = if selection.end > range.end { px(6.) } else { px(0.) };
                let top = origin.y + height * *line as f32;
                marks.push(Bounds::from_corners(
                    point(origin.x + x(selection.start), top),
                    point(origin.x + x(selection.end) + more, top + height),
                ));
            }
            let caret = Bounds::new(
                point(origin.x + cursor_x, origin.y + height * cursor_line as f32 + px(1.)),
                size(px(2.), height - px(2.)),
            );
            let placeholder =
                (editor.buffer.text().is_empty() && !editor.placeholder.is_empty()).then(|| {
                    let text = editor.placeholder.clone();
                    let runs = [run(text.len(), t.muted.into(), None)];
                    window.text_system().shape_line(text, editor.font_size, &runs, None)
                });
            editor.scroll = scroll;
            editor.follow = false;
            editor.bounds = bounds;
            editor.widest = widest;
            editor.drawn = drawn;
            let cursor = editor.focus.is_focused(window).then_some(caret);
            Frame { hitbox, marks, cursor, placeholder }
        })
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
        let t = theme(cx);
        let editor = self.0.clone();
        let focus = editor.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, editor.clone()), cx);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for mark in &frame.marks {
                window.paint_quad(fill(*mark, Hsla::from(t.accent).opacity(0.35)));
            }
            let (drawn, scroll, height) = {
                let editor = editor.read(cx);
                (editor.drawn.clone(), editor.scroll, editor.line_height())
            };
            for (line, _, shaped) in &drawn {
                let at = bounds.origin - scroll + point(px(0.), height * *line as f32);
                let _ = shaped.paint(at, height, TextAlign::Left, None, window, cx);
            }
            if let Some(text) = &frame.placeholder {
                let _ = text.paint(bounds.origin, height, TextAlign::Left, None, window, cx);
            }
            if let Some(cursor) = frame.cursor {
                window.paint_quad(fill(cursor, t.accent));
            }
        });
        let hitbox = frame.hitbox.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.should_handle_scroll(window) && editor.read(cx).file {
                editor.update(cx, |editor, cx| {
                    editor.scroll -= event.delta.pixel_delta(editor.line_height());
                    cx.notify();
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;
    use crate::theme::ThemeId;
    use crate::ui::kit::Look;

    fn open(cx: &mut TestAppContext, file: Option<&str>) -> (Entity<Editor>, VisualTestContext) {
        cx.update(|cx| {
            cx.set_global(Look { theme: ThemeId::Khana, text: CODE_SIZE });
            crate::ui::bind_edit_keys(cx);
        });
        let window = cx.add_window(|window, cx| match file {
            Some(text) => Editor::file("a.go", text, window, cx),
            None => Editor::field("Name", window, cx),
        });
        let editor = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, cx| window.focus(&editor.read(cx).focus.clone(), cx));
        (editor, cx)
    }

    fn main_key(key: &str) -> String {
        if cfg!(target_os = "macos") { format!("cmd-{key}") } else { format!("ctrl-{key}") }
    }

    #[gpui::test]
    fn typing_copying_and_undoing(cx: &mut TestAppContext) {
        let (editor, mut cx) = open(cx, None);
        cx.simulate_input("سلام khana");
        cx.simulate_keystrokes("shift-left shift-left");
        cx.simulate_keystrokes(&main_key("c"));
        cx.simulate_keystrokes("home");
        cx.simulate_keystrokes(&main_key("v"));
        assert_eq!(editor.read_with(&cx, |it, _| it.text().to_string()), "naسلام khana");
        cx.simulate_keystrokes(&main_key("z"));
        assert_eq!(editor.read_with(&cx, |it, _| it.text().to_string()), "سلام khana");
    }

    #[gpui::test]
    fn a_field_stays_one_line(cx: &mut TestAppContext) {
        let (editor, mut cx) = open(cx, None);
        cx.write_to_clipboard(ClipboardItem::new_string("one\ntwo\n".into()));
        cx.simulate_keystrokes(&main_key("v"));
        cx.simulate_keystrokes("enter");
        assert_eq!(editor.read_with(&cx, |it, _| it.text().to_string()), "one two");
    }

    #[gpui::test]
    fn a_file_takes_new_lines_and_the_mouse_finds_letters(cx: &mut TestAppContext) {
        let (editor, mut cx) = open(cx, Some("\tab\ncd\n"));
        cx.run_until_parked();
        let (at, height) = editor.read_with(&cx, |it, _| {
            let (_, shown, shaped) = &it.drawn[0];
            (it.bounds.origin + point(shaped.x_for_index(shown.to_shown(2)), px(4.)), it.line_height())
        });
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_keystrokes("enter");
        assert_eq!(editor.read_with(&cx, |it, _| it.text().to_string()), "\ta\n\tb\ncd\n");
        cx.simulate_click(at + point(px(900.), height * 2.), Modifiers::none());
        cx.simulate_input("!");
        assert_eq!(editor.read_with(&cx, |it, _| it.text().to_string()), "\ta\n\tb\ncd!\n");
    }

    #[gpui::test]
    fn a_file_is_edited_in_the_size_it_is_read_in(cx: &mut TestAppContext) {
        let (editor, mut cx) = open(cx, Some("one\ntwo\n"));
        let look =
            |cx: &VisualTestContext| editor.read_with(cx, |it, _| (it.line_height(), it.drawn[0].2.width()));
        cx.run_until_parked();
        let (height, width) = look(&cx);
        cx.update(|window, cx| {
            cx.set_global(Look { theme: ThemeId::Khana, text: CODE_SIZE * 2. });
            window.refresh();
        });
        cx.run_until_parked();
        assert_eq!(look(&cx), (height * 2., width * 2.));
    }

    #[gpui::test]
    fn a_file_keeps_its_colours_during_an_edit(cx: &mut TestAppContext) {
        let (editor, mut cx) = open(cx, Some("func a() {\n\treturn 1 // one\n}\n"));
        // The coloured words of a line, as they are drawn.
        let words = |it: &Editor, line: usize| -> Vec<String> {
            let coloured = it.pieces(line).into_iter().filter(|piece| piece.role.is_some());
            coloured.map(|piece| it.text_of(line)[piece.range].to_string()).collect()
        };
        let see = |cx: &VisualTestContext, line| editor.read_with(cx, |it, _| words(it, line));
        assert_eq!(see(&cx, 0), ["func", "a"]);
        assert_eq!(see(&cx, 1), ["return", "// one"]);
        // At once after a key, before the new colours are there.
        editor.update(&mut cx, |it, cx| {
            it.go_to(0, 0, cx);
            it.edit(cx, |buffer| buffer.insert("var b = 2\n"));
            assert_eq!(words(it, 2), ["return", "// one"]);
        });
        cx.run_until_parked();
        assert_eq!(see(&cx, 0), ["var"]);
        assert_eq!(see(&cx, 1), ["func", "a"]);
        cx.simulate_keystrokes(&main_key("z"));
        assert_eq!(see(&cx, 0), ["func", "a"]);
        editor.update(&mut cx, |it, cx| it.renew("// new\nvar b = 2\n", cx));
        cx.run_until_parked();
        assert_eq!((see(&cx, 0), see(&cx, 1)), (vec!["// new".to_string()], vec!["var".to_string()]));
    }

    #[gpui::test]
    fn a_click_ends_what_an_input_method_was_composing(cx: &mut TestAppContext) {
        let (editor, mut cx) = open(cx, Some("one\ntwo\nthree\n"));
        cx.run_until_parked();
        cx.update(|window, cx| {
            editor.update(cx, |it, cx| it.replace_and_mark_text_in_range(None, "´", None, window, cx));
        });
        let at = editor.read_with(&cx, |it, _| it.bounds.origin + point(px(2.), it.line_height() * 1.5));
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_keystrokes("down");
        cx.simulate_input("!");
        assert_eq!(editor.read_with(&cx, |it, _| it.text().to_string()), "´one\ntwo\n!three\n");
    }

    #[gpui::test]
    fn a_long_file_scrolls_to_the_cursor(cx: &mut TestAppContext) {
        let text = "line\n".repeat(5000);
        let (editor, mut cx) = open(cx, Some(&text));
        editor.update(&mut cx, |it, cx| it.go_to(4000, 0, cx));
        cx.run_until_parked();
        let (first, count) = editor.read_with(&cx, |it, _| (it.drawn[0].0, it.drawn.len()));
        let middle = first + count / 2;
        assert!(middle.abs_diff(4000) < 4, "the user sees what is around it: {first} {count}");
        assert!(count < 200, "{count}");
    }
}
