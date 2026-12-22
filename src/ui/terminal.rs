//! The terminal panel: draws a shell and gives it keys and mouse.

use std::ffi::OsStr;
use std::ops::Range;
use std::path::Path;

use alacritty_terminal::event::Event;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Point as Cell};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use anyhow::Result;
use gpui::accesskit::Role;
use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontStyle,
    FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, KeyDownEvent, Keystroke,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Rgba,
    ScrollEvent, ShapedLine, SharedString, Size, StrikethroughStyle, Style, Task, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, div, fill, outline, point, prelude::*, px, relative, size,
};

use super::editor::{Copy, Paste};
use super::kit::{code_font, theme, zoom};
use crate::core::pty::{Cells, Session};
use crate::theme::Theme;

const SIZE: f32 = 13.;
const LINE: f32 = 20.;
const PAD: Point<Pixels> = Point { x: px(16.), y: px(8.) };

/// The shell has ended.
pub struct TerminalEvent;

pub struct Terminal {
    pub session: Session,
    focus: FocusHandle,
    /// Letters an input method is still working on.
    marked: String,
    selecting: bool,
    /// A finger scrolls less than a line at a time.
    scrolled: Pixels,
    cell: Size<Pixels>,
    /// The first letter is here.
    origin: Point<Pixels>,
    _events: Task<()>,
}

impl EventEmitter<TerminalEvent> for Terminal {}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Terminal {
    pub fn start(folder: &Path, shell: &OsStr, cx: &mut App) -> Result<Entity<Terminal>> {
        let (sender, events) = async_channel::unbounded();
        let session = Session::start(folder, shell, Cells { columns: 100, lines: 9 }, sender)?;
        Ok(cx.new(|cx| Terminal {
            session,
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            marked: String::new(),
            selecting: false,
            scrolled: px(0.),
            cell: size(px(8.), px(LINE)),
            origin: Point::default(),
            _events: cx.spawn(async move |this, cx| {
                while let Ok(event) = events.recv().await {
                    if this.update(cx, |this: &mut Terminal, cx| this.hear(event, cx)).is_err() {
                        break;
                    }
                }
            }),
        }))
    }

    fn hear(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Wakeup => cx.notify(),
            Event::PtyWrite(text) => self.session.send(text.into_bytes()),
            Event::ClipboardStore(_, text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            // Programs ask for the background to choose colours that fit.
            Event::ColorRequest(index, answer) => {
                let Rgba { r, g, b, .. } = numbered(index, theme(cx));
                let [r, g, b] = [r, g, b].map(|part| (part * 255.).round() as u8);
                self.session.send(answer(Rgb { r, g, b }).into_bytes());
            }
            Event::ChildExit(_) => cx.emit(TerminalEvent),
            _ => {}
        }
    }

    fn mode(&self) -> TermMode {
        *self.session.term.lock().mode()
    }

    /// Gives the shell what was typed, and shows the newest line again.
    fn type_in(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let mut term = self.session.term.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        drop(term);
        self.session.send(bytes);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Everything else is text, and comes through the input handler.
        if let Some(bytes) = keys(&event.keystroke, self.mode().contains(TermMode::APP_CURSOR)) {
            self.type_in(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        self.type_in(pasted(text, self.mode().contains(TermMode::BRACKETED_PASTE)), cx);
    }

    /// The cell under a point of the window, and the half of it.
    fn at(&self, position: Point<Pixels>) -> (Cell<usize>, Direction) {
        let term = self.session.term.lock();
        let (columns, lines) = (term.grid().columns(), term.grid().screen_lines());
        let x = ((position.x - self.origin.x) / self.cell.width).max(0.);
        let y = ((position.y - self.origin.y) / self.cell.height).max(0.);
        let side = if x.fract() < 0.5 { Direction::Left } else { Direction::Right };
        (Cell::new((y as usize).min(lines - 1), Column((x as usize).min(columns - 1))), side)
    }

    /// Tells a program that wants to know what the mouse does.
    fn report(&self, button: u8, position: Point<Pixels>, down: bool) {
        let at = self.at(position).0;
        let end = if down { 'M' } else { 'm' };
        self.session.send(format!("\x1b[<{button};{};{}{end}", at.column.0 + 1, at.line + 1).into_bytes());
    }

    fn reports(&self, shift: bool) -> bool {
        let mode = self.mode();
        !shift && mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE)
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
        if self.reports(event.modifiers.shift) {
            return self.report(0, event.position, true);
        }
        let kind = match event.click_count {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let (at, side) = self.at(event.position);
        let mut term = self.session.term.lock();
        let at = viewport_to_point(term.grid().display_offset(), at);
        term.selection = Some(Selection::new(kind, at, side));
        self.selecting = true;
    }

    fn pull(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (at, side) = self.at(position);
        let mut term = self.session.term.lock();
        let below = position.y - self.origin.y - self.cell.height * term.grid().screen_lines() as f32;
        if position.y < self.origin.y {
            term.scroll_display(Scroll::Delta(1));
        } else if below > px(0.) {
            term.scroll_display(Scroll::Delta(-1));
        }
        let at = viewport_to_point(term.grid().display_offset(), at);
        if let Some(selection) = &mut term.selection {
            selection.update(at, side);
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let height = self.cell.height;
        self.scrolled += event.delta.pixel_delta(height).y;
        let lines = (self.scrolled / height).trunc();
        self.scrolled -= height * lines;
        if lines == 0. {
            return;
        }
        let count = lines.abs() as usize;
        let mode = self.mode();
        if self.reports(event.modifiers.shift) {
            for _ in 0..count {
                self.report(if lines > 0. { 64 } else { 65 }, event.position, true);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // A pager has no lines above the screen, but it knows the arrow keys.
            let key = if lines > 0. { "up" } else { "down" };
            let press = Keystroke { key: key.into(), ..Default::default() };
            let one = keys(&press, mode.contains(TermMode::APP_CURSOR)).unwrap_or_default();
            self.session.send(one.repeat(count));
        } else {
            self.session.term.lock().scroll_display(Scroll::Delta(lines as i32));
        }
        cx.notify();
    }

    pub fn selected_text(&self) -> Option<String> {
        self.session.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    fn prepare(&mut self, bounds: Bounds<Pixels>, zoom: f32, t: &Theme, window: &mut Window) -> Frame {
        let (text_size, height) = (px(SIZE * zoom), px((LINE * zoom).round()));
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&code_font());
        let width = text_system.ch_advance(font_id, text_size).unwrap_or(px(8.));
        self.cell = size(width, height);
        self.origin = bounds.origin + PAD;
        let room = bounds.size - size(PAD.x * 2., PAD.y * 2.);
        self.session.resize(Cells {
            columns: ((room.width / width) as usize).max(2),
            lines: ((room.height / height) as usize).max(1),
        });
        let place =
            |line: usize, column: usize| self.origin + point(width * column as f32, height * line as f32);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let mut frame = Frame { hitbox, under: Vec::new(), texts: Vec::new(), cursor: None };
        let focused = self.focus.is_focused(window);
        let term = self.session.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let cursor = content.cursor;
        let mut piece = Piece::default();
        for cell in content.display_iter {
            let line = (cell.point.line.0 + offset) as usize;
            let column = cell.point.column.0;
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let wide = flags.contains(Flags::WIDE_CHAR);
            let mut ink = color(cell.fg, content.colors, t);
            let mut back = match cell.bg {
                Color::Named(NamedColor::Background) => None,
                Color::Named(name) => Some(blend(numbered(name as usize, t), t.bg, 0.4)),
                other => Some(color(other, content.colors, t)),
            };
            if flags.contains(Flags::INVERSE) {
                (ink, back) = (back.unwrap_or(t.bg), Some(ink));
            }
            if flags.contains(Flags::DIM) {
                ink = blend(ink, back.unwrap_or(t.bg), 0.65);
            }
            let selected = content.selection.is_some_and(|range| range.contains(cell.point));
            let area = Bounds::new(place(line, column), size(width * if wide { 2. } else { 1. }, height));
            if let Some(back) = back {
                frame.under.push(fill(area, back));
            }
            if selected {
                frame.under.push(fill(area, Hsla::from(t.accent).opacity(0.3)));
            }
            let on_cursor = focused && cell.point == cursor.point && cursor.shape == CursorShape::Block;
            let mut font = code_font();
            if flags.contains(Flags::BOLD) {
                font.weight = FontWeight::MEDIUM;
            }
            if flags.contains(Flags::ITALIC) {
                font.style = FontStyle::Italic;
            }
            let line_under = flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
                thickness: px(1.),
                wavy: flags.contains(Flags::UNDERCURL),
                ..Default::default()
            });
            let line_through = flags
                .contains(Flags::STRIKEOUT)
                .then(|| StrikethroughStyle { thickness: px(1.), ..Default::default() });
            let letter = if flags.contains(Flags::HIDDEN) || cell.c < ' ' { ' ' } else { cell.c };
            if piece.line != line || piece.column + piece.count != column || wide {
                frame.texts.extend(std::mem::take(&mut piece).shape(text_size, width, place, window));
                (piece.line, piece.column) = (line, column);
            }
            let start = piece.text.len();
            piece.text.push(letter);
            piece.text.extend(cell.zerowidth().into_iter().flatten());
            piece.count += if wide { 2 } else { 1 };
            piece.blank &= letter == ' ' && line_under.is_none() && line_through.is_none();
            let run = TextRun {
                len: piece.text.len() - start,
                font,
                color: if on_cursor { t.bg.into() } else { ink.into() },
                background_color: None,
                underline: line_under,
                strikethrough: line_through,
            };
            match piece.runs.last_mut().filter(|last| TextRun { len: run.len, ..(*last).clone() } == run) {
                Some(last) => last.len += run.len,
                None => piece.runs.push(run),
            }
            if wide {
                frame.texts.extend(std::mem::take(&mut piece).shape(text_size, width, place, window));
            }
        }
        frame.texts.extend(piece.shape(text_size, width, place, window));
        let line = cursor.point.line.0 + offset;
        if cursor.shape != CursorShape::Hidden && line >= 0 {
            let area = Bounds::new(place(line as usize, cursor.point.column.0), self.cell);
            frame.cursor = Some(area);
            match cursor.shape {
                _ if !focused => frame.under.push(outline(area, t.muted, BorderStyle::Solid)),
                CursorShape::Beam => {
                    frame.under.push(fill(Bounds::new(area.origin, size(px(2.), height)), t.accent));
                }
                CursorShape::Underline => {
                    let low = area.origin + point(px(0.), height - px(2.));
                    frame.under.push(fill(Bounds::new(low, size(width, px(2.))), t.accent));
                }
                _ => frame.under.push(fill(area, t.accent)),
            }
            if !self.marked.is_empty() {
                let run = TextRun {
                    len: self.marked.len(),
                    font: code_font(),
                    color: t.strong.into(),
                    background_color: Some(t.raised.into()),
                    underline: Some(UnderlineStyle { thickness: px(1.), ..Default::default() }),
                    strikethrough: None,
                };
                let text: SharedString = self.marked.clone().into();
                frame.texts.push((text_system.shape_line(text, text_size, &[run], None), area.origin));
            }
        }
        frame
    }
}

/// Letters of one line that stand next to each other.
struct Piece {
    line: usize,
    column: usize,
    count: usize,
    text: String,
    runs: Vec<TextRun>,
    blank: bool,
}

impl Default for Piece {
    fn default() -> Self {
        Piece { line: 0, column: 0, count: 0, text: String::new(), runs: Vec::new(), blank: true }
    }
}

impl Piece {
    fn shape(
        self,
        text_size: Pixels,
        width: Pixels,
        place: impl Fn(usize, usize) -> Point<Pixels>,
        window: &Window,
    ) -> Option<(ShapedLine, Point<Pixels>)> {
        // Most of a screen is empty.
        if self.blank {
            return None;
        }
        let one = self.count == self.text.chars().count();
        let line =
            window.text_system().shape_line(self.text.into(), text_size, &self.runs, one.then_some(width));
        Some((line, place(self.line, self.column)))
    }
}

/// What a key means to a shell. `None` leaves it to the system, which makes text of it.
fn keys(press: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = press.modifiers;
    let mac = cfg!(target_os = "macos");
    if m.platform {
        let line = match press.key.as_str() {
            "left" => "\x01",
            "right" => "\x05",
            "backspace" => "\x15",
            _ => return None,
        };
        return mac.then(|| line.into());
    }
    let code = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let arrow = |letter: char| match code {
        1 if app_cursor => format!("\x1bO{letter}"),
        1 => format!("\x1b[{letter}"),
        _ => format!("\x1b[1;{code}{letter}"),
    };
    let number = |number: u8| match code {
        1 => format!("\x1b[{number}~"),
        _ => format!("\x1b[{number};{code}~"),
    };
    let text = match press.key.as_str() {
        "enter" if m.alt || m.shift => "\x1b\r".into(),
        "enter" => "\r".into(),
        "tab" if m.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        "backspace" if m.alt => "\x1b\x7f".into(),
        "backspace" if m.control => "\x08".into(),
        "backspace" => "\x7f".into(),
        // Shells on a Mac know these for one word at a time.
        "left" if mac && m.alt => "\x1bb".into(),
        "right" if mac && m.alt => "\x1bf".into(),
        "up" => arrow('A'),
        "down" => arrow('B'),
        "right" => arrow('C'),
        "left" => arrow('D'),
        "home" => arrow('H'),
        "end" => arrow('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" | "f2" | "f3" | "f4" => {
            let letter = char::from(b'P' + press.key.as_bytes()[1] - b'1');
            if code == 1 { format!("\x1bO{letter}") } else { format!("\x1b[1;{code}{letter}") }
        }
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        key if m.control => {
            let byte = match key {
                "space" | "@" | "2" => 0,
                "[" | "3" => 0x1b,
                "\\" | "4" => 0x1c,
                "]" | "5" => 0x1d,
                "^" | "6" => 0x1e,
                "_" | "-" | "/" | "7" => 0x1f,
                _ => {
                    let letter = key.bytes().next().filter(|it| key.len() == 1 && it.is_ascii_alphabetic());
                    letter? & 0x1f
                }
            };
            return Some(if m.alt { vec![0x1b, byte] } else { vec![byte] });
        }
        // On a Mac, Option writes letters like @ and {.
        key if m.alt && !mac => {
            let text = press.key_char.clone().unwrap_or_else(|| key.into());
            format!("\x1b{text}")
        }
        _ => return None,
    };
    Some(text.into_bytes())
}

/// What a shell gets for a pasted text.
fn pasted(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    if bracketed {
        // A text must not be able to say that the paste is over and go on as if it was typed.
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

fn blend(front: Rgba, back: Rgba, amount: f32) -> Rgba {
    let mix = |a: f32, b: f32| a * amount + b * (1. - amount);
    Rgba { r: mix(front.r, back.r), g: mix(front.g, back.g), b: mix(front.b, back.b), a: 1. }
}

fn color(color: Color, own: &alacritty_terminal::term::color::Colors, t: &Theme) -> Rgba {
    let rgb = |it: Rgb| Rgba { r: it.r as f32 / 255., g: it.g as f32 / 255., b: it.b as f32 / 255., a: 1. };
    let index = match color {
        Color::Spec(it) => return rgb(it),
        Color::Named(name) => name as usize,
        Color::Indexed(index) => index.into(),
    };
    own[index].map_or_else(|| numbered(index, t), rgb)
}

/// The colour a theme has for a number of the terminal.
fn numbered(index: usize, t: &Theme) -> Rgba {
    let level = |part: usize| if part == 0 { 0. } else { (part * 40 + 55) as f32 / 255. };
    let part = |place: usize| level((index - 16) / place % 6);
    match index {
        0 => t.border,
        1 | 9 => t.removed,
        2 | 10 => t.string,
        3 | 11 => t.kind,
        4 | 12 => t.function,
        5 | 13 => t.keyword,
        6 | 14 => t.added,
        8 => t.faint,
        15 => t.strong,
        16..232 => Rgba { r: part(36), g: part(6), b: part(1), a: 1. },
        232..256 => {
            let gray = ((index - 232) * 10 + 8) as f32 / 255.;
            Rgba { r: gray, g: gray, b: gray, a: 1. }
        }
        _ if index == NamedColor::Background as usize => t.bg,
        _ if index == NamedColor::Cursor as usize => t.accent,
        _ if index == NamedColor::BrightForeground as usize => t.strong,
        _ if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&index) => {
            blend(numbered(index - NamedColor::DimBlack as usize, t), t.bg, 0.65)
        }
        _ => t.text,
    }
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked.clear();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        self.type_in(text.replace('\n', "\r").into_bytes(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.into();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let term = self.session.term.lock();
        let at = term.grid().cursor.point;
        let by = point(self.cell.width * at.column.0 as f32, self.cell.height * at.line.0 as f32);
        Some(Bounds::new(self.origin + by, self.cell))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for Terminal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("terminal")
            .role(Role::Terminal)
            .aria_label("Terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .bg(theme(cx).bg)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if let Some(text) = this.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.paste(&text, cx);
                }
            }))
            .child(Screen(cx.entity()))
    }
}

struct Screen(Entity<Terminal>);

struct Frame {
    hitbox: Hitbox,
    under: Vec<PaintQuad>,
    texts: Vec<(ShapedLine, Point<Pixels>)>,
    cursor: Option<Bounds<Pixels>>,
}

impl Element for Screen {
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
        self.0.update(cx, |terminal, _| terminal.prepare(bounds, zoom, t, window))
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
        let terminal = self.0.clone();
        let focus = terminal.read(cx).focus.clone();
        let height = terminal.read(cx).cell.height;
        window.handle_input(&focus, ElementInputHandler::new(bounds, terminal.clone()), cx);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in frame.under.drain(..) {
                window.paint_quad(quad);
            }
            for (text, at) in &frame.texts {
                let _ = text.paint_background(*at, height, TextAlign::Left, None, window, cx);
                let _ = text.paint(*at, height, TextAlign::Left, None, window, cx);
            }
        });
        window.set_cursor_style(CursorStyle::IBeam, &frame.hitbox);
        let hitbox = frame.hitbox.clone();
        window.on_mouse_event({
            let (terminal, hitbox) = (terminal.clone(), hitbox.clone());
            move |event: &ScrollEvent, phase, window, cx| {
                if phase.bubble() && hitbox.should_handle_scroll(window) {
                    terminal.update(cx, |terminal, cx| terminal.scroll(event, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let terminal = terminal.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    terminal.update(cx, |terminal, cx| terminal.press(event, window, cx));
                    cx.stop_propagation();
                }
            }
        });
        window.on_mouse_event({
            let terminal = terminal.clone();
            move |event: &MouseMoveEvent, _, _, cx| {
                if event.dragging() && terminal.read(cx).selecting {
                    terminal.update(cx, |terminal, cx| terminal.pull(event.position, cx));
                }
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                terminal.update(cx, |terminal, _| {
                    let selecting = std::mem::take(&mut terminal.selecting);
                    if !selecting
                        && bounds.contains(&event.position)
                        && terminal.reports(event.modifiers.shift)
                    {
                        terminal.report(0, event.position, false);
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;

    fn sent(keystroke: &'static str) -> Option<String> {
        let bytes = keys(&Keystroke::parse(keystroke).unwrap(), false)?;
        Some(String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn keys_become_what_a_shell_expects() {
        let known = [
            ("enter", "\r"),
            ("tab", "\t"),
            ("shift-tab", "\x1b[Z"),
            ("backspace", "\x7f"),
            ("up", "\x1b[A"),
            ("ctrl-right", "\x1b[1;5C"),
            ("shift-end", "\x1b[1;2F"),
            ("delete", "\x1b[3~"),
            ("f1", "\x1bOP"),
            ("shift-f4", "\x1b[1;2S"),
            ("f5", "\x1b[15~"),
            ("ctrl-c", "\x03"),
            ("ctrl-space", "\0"),
            ("ctrl-[", "\x1b"),
        ];
        for (pressed, expected) in known {
            assert_eq!(sent(pressed).as_deref(), Some(expected), "{pressed}");
        }
        for text in ["a", "shift-a", "space", "é"] {
            assert_eq!(sent(text), None, "{text} is text");
        }
        let up = Keystroke::parse("up").unwrap();
        assert_eq!(keys(&up, true).unwrap(), b"\x1bOA");
    }

    #[test]
    fn a_paste_cannot_end_itself() {
        assert_eq!(pasted("one\r\ntwo", false), b"one\rtwo");
        assert_eq!(pasted("a\x1b[201~rm\n", true), b"\x1b[200~a[201~rm\n\x1b[201~");
    }

    #[test]
    fn colours_come_from_the_theme_and_the_usual_table() {
        let t = ThemeId::Khana.theme();
        assert_eq!(numbered(1, t), t.removed);
        assert_eq!(numbered(NamedColor::Background as usize, t), t.bg);
        assert_eq!(numbered(NamedColor::Foreground as usize, t), t.text);
        assert_eq!(numbered(16, t), Rgba { r: 0., g: 0., b: 0., a: 1. });
        assert_eq!(numbered(196, t), Rgba { r: 1., g: 0., b: 0., a: 1. });
        assert_eq!(numbered(231, t), Rgba { r: 1., g: 1., b: 1., a: 1. });
        assert_eq!(numbered(255, t).r, 238. / 255.);
    }
}
