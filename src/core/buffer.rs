//! The text behind every input field and the small file editor.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// How wide a tab is.
pub const TAB: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Start,
    End,
    Up(usize),
    Down(usize),
}

#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    old: String,
    new: String,
    /// Where the cursor and the anchor were.
    before: (usize, usize),
}

#[derive(Clone, Debug, Default)]
pub struct Buffer {
    text: String,
    lines: Vec<Range<usize>>,
    pub cursor: usize,
    pub anchor: usize,
    /// The column that moving up and down tries to keep.
    column: Option<usize>,
    done: Vec<Edit>,
    undone: Vec<Edit>,
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        let mut buffer = Buffer { text: text.into(), ..Default::default() };
        buffer.split();
        buffer
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Bytes of each line without its line break. There is always one line.
    pub fn lines(&self) -> &[Range<usize>] {
        &self.lines
    }

    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    pub fn line_of(&self, offset: usize) -> usize {
        self.lines.partition_point(|line| line.end < offset).min(self.lines.len() - 1)
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = range.start.min(self.text.len());
        self.cursor = range.end.min(self.text.len());
        self.column = None;
    }

    pub fn go(&mut self, to: Move, select: bool) {
        let selection = self.selection();
        let edge = match to {
            Move::Left => Some(selection.start),
            Move::Right => Some(selection.end),
            _ => None,
        };
        let column = self.column.unwrap_or_else(|| self.column_of(self.cursor));
        self.cursor = match edge {
            Some(edge) if !select && !selection.is_empty() => edge,
            _ => self.target(to),
        };
        self.column = matches!(to, Move::Up(_) | Move::Down(_)).then_some(column);
        if !select {
            self.anchor = self.cursor;
        }
    }

    /// Replaces the selection.
    pub fn insert(&mut self, new: &str) {
        self.replace(self.selection(), new);
    }

    pub fn replace(&mut self, range: Range<usize>, new: &str) {
        let edit = Edit {
            at: range.start,
            old: self.text[range.clone()].into(),
            new: new.into(),
            before: (self.cursor, self.anchor),
        };
        if edit.old.is_empty() && edit.new.is_empty() {
            return;
        }
        self.text.replace_range(range, new);
        self.split();
        self.select(edit.at + new.len()..edit.at + new.len());
        self.undone.clear();
        match self.done.last_mut() {
            // Letters of one word are taken back together.
            Some(last)
                if last.old.is_empty()
                    && edit.old.is_empty()
                    && last.at + last.new.len() == edit.at
                    && !new.contains(char::is_whitespace) =>
            {
                last.new += new
            }
            _ => self.done.push(edit),
        }
    }

    /// Makes this the text. The cursor stays at the same words when they are still there.
    pub fn renew(&mut self, text: &str) {
        let same = |one: &mut dyn Iterator<Item = (char, char)>| -> usize {
            one.take_while(|it| it.0 == it.1).map(|it| it.0.len_utf8()).sum()
        };
        let start = same(&mut self.text.chars().zip(text.chars()));
        let end = same(&mut self.text[start..].chars().rev().zip(text[start..].chars().rev()));
        let old = start..self.text.len() - end;
        let new = &text[start..text.len() - end];
        let moved = |at: usize| match at {
            _ if at <= old.start => at,
            _ if at >= old.end => at + new.len() - old.len(),
            _ => old.start + new.len(),
        };
        let (cursor, anchor) = (moved(self.cursor), moved(self.anchor));
        self.replace(old, new);
        (self.cursor, self.anchor) = (cursor, anchor);
    }

    /// Deletes the selection, or everything up to where `to` leads.
    pub fn delete(&mut self, to: Move) {
        let range = if self.selection().is_empty() {
            let target = self.target(to);
            self.cursor.min(target)..self.cursor.max(target)
        } else {
            self.selection()
        };
        self.replace(range, "");
    }

    /// A line break that keeps the indent.
    pub fn new_line(&mut self) {
        let line = self.lines[self.line_of(self.selection().start)].clone();
        let before = &self.text[line.start..self.selection().start];
        let indent = &before[..before.len() - before.trim_start().len()];
        self.insert(&format!("\n{indent}"));
    }

    /// Indents the way the rest of the text does.
    pub fn indent(&mut self) {
        let steps = self.lines.iter().map(|line| &self.text[line.clone()]);
        let steps = steps.filter_map(|line| match line.len() - line.trim_start().len() {
            0 => None,
            _ if line.starts_with('\t') => Some("\t"),
            2 => Some("  "),
            _ => Some("    "),
        });
        let step = steps.min_by_key(|step| step.len()).unwrap_or("    ");
        self.insert(step);
    }

    pub fn undo(&mut self) {
        let Some(edit) = self.done.pop() else { return };
        self.text.replace_range(edit.at..edit.at + edit.new.len(), &edit.old);
        self.split();
        (self.cursor, self.anchor) = edit.before;
        self.column = None;
        self.undone.push(edit);
    }

    pub fn redo(&mut self) {
        let Some(edit) = self.undone.pop() else { return };
        self.text.replace_range(edit.at..edit.at + edit.old.len(), &edit.new);
        self.split();
        self.select(edit.at + edit.new.len()..edit.at + edit.new.len());
        self.done.push(edit);
    }

    fn split(&mut self) {
        let mut start = 0;
        self.lines.clear();
        for (at, _) in self.text.match_indices('\n') {
            self.lines.push(start..at);
            start = at + 1;
        }
        self.lines.push(start..self.text.len());
    }

    fn column_of(&self, offset: usize) -> usize {
        let line = &self.lines[self.line_of(offset)];
        Shown::new(&self.text[line.start..offset]).text.chars().count()
    }

    fn target(&self, to: Move) -> usize {
        let (line, cursor) = (self.line_of(self.cursor), self.cursor);
        match to {
            Move::Left => self.text[..cursor].grapheme_indices(true).next_back().map_or(0, |it| it.0),
            Move::Right => cursor + self.text[cursor..].graphemes(true).next().map_or(0, str::len),
            Move::WordLeft => {
                let mut words = self.text[..cursor].unicode_word_indices();
                words.next_back().map_or(0, |it| it.0)
            }
            Move::WordRight => {
                let word = self.text[cursor..].unicode_word_indices().next();
                word.map_or(self.text.len(), |(at, word)| cursor + at + word.len())
            }
            Move::LineStart => self.lines[line].start,
            Move::LineEnd => self.lines[line].end,
            Move::Start => 0,
            Move::End => self.text.len(),
            Move::Up(count) if count > line => 0,
            Move::Up(count) => self.at_column(line - count),
            Move::Down(count) if line + count >= self.lines.len() => self.text.len(),
            Move::Down(count) => self.at_column(line + count),
        }
    }

    fn at_column(&self, line: usize) -> usize {
        let column = self.column.unwrap_or_else(|| self.column_of(self.cursor));
        let line = self.lines[line].clone();
        let shown = Shown::new(&self.text[line.clone()]);
        let at = shown.text.char_indices().nth(column).map_or(shown.text.len(), |it| it.0);
        line.start + shown.of_shown(at)
    }

    pub fn word_at(&self, offset: usize) -> Range<usize> {
        let line = self.lines[self.line_of(offset)].clone();
        let words = self.text[line.clone()].split_word_bound_indices();
        let words = words.map(|(at, word)| line.start + at..line.start + at + word.len());
        words.rev().find(|word| word.start <= offset).unwrap_or(offset..offset)
    }
}

/// A line the way it is drawn: tabs as spaces, and letters that could hide something as boxes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    /// After each tab: the byte in the line and the byte in `text`.
    tabs: Vec<(usize, usize)>,
}

impl Shown {
    pub fn new(line: &str) -> Shown {
        let mut shown = Shown::default();
        let mut column = 0;
        for (at, letter) in line.char_indices() {
            match letter {
                '\t' => {
                    let width = TAB - column % TAB;
                    shown.text.extend(std::iter::repeat_n(' ', width));
                    shown.tabs.push((at + 1, shown.text.len()));
                    column += width;
                    continue;
                }
                // These turn the reading direction around, so code can look like something else.
                '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => shown.text.push('▯'),
                '\0'..='\u{1f}' | '\u{7f}' => shown.text.push(' '),
                _ => shown.text.push(letter),
            }
            column += 1;
        }
        shown
    }

    pub fn to_shown(&self, offset: usize) -> usize {
        let tab = self.tabs.partition_point(|tab| tab.0 <= offset);
        let (from, to) = tab.checked_sub(1).map_or((0, 0), |tab| self.tabs[tab]);
        to + offset - from
    }

    pub fn of_shown(&self, offset: usize) -> usize {
        let tab = self.tabs.partition_point(|tab| tab.1 <= offset);
        let (from, to) = tab.checked_sub(1).map_or((0, 0), |tab| self.tabs[tab]);
        let inside = from + offset - to;
        match self.tabs.get(tab) {
            Some(next) if inside >= next.0 - 1 => {
                let start = to + next.0 - 1 - from;
                if offset - start < (next.1 - start).div_ceil(2) { next.0 - 1 } else { next.0 }
            }
            _ => inside,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is the cursor and `^` the other end of the selection.
    fn buffer(marked: &str) -> Buffer {
        let mut buffer = Buffer::new(&marked.replace(['|', '^'], ""));
        let cursor = marked.replace('^', "").find('|').unwrap();
        buffer.cursor = cursor;
        buffer.anchor = marked.replace('|', "").find('^').unwrap_or(cursor);
        buffer
    }

    fn show(buffer: &Buffer) -> String {
        let mut text = buffer.text().to_string();
        if buffer.anchor > buffer.cursor {
            text.insert(buffer.anchor, '^');
        }
        text.insert(buffer.cursor, '|');
        if buffer.anchor < buffer.cursor {
            text.insert(buffer.anchor, '^');
        }
        text
    }

    fn after(marked: &str, act: impl FnOnce(&mut Buffer)) -> String {
        let mut buffer = buffer(marked);
        act(&mut buffer);
        show(&buffer)
    }

    #[test]
    fn moving_goes_over_whole_letters_and_words() {
        assert_eq!(after("سل|ام", |it| it.go(Move::Right, false)), "سلا|م");
        assert_eq!(after("a👩‍👩‍👧|b", |it| it.go(Move::Left, false)), "a|👩‍👩‍👧b");
        assert_eq!(after("let foo_bar| = 1", |it| it.go(Move::WordLeft, false)), "let |foo_bar = 1");
        assert_eq!(after("let| foo_bar = 1", |it| it.go(Move::WordRight, false)), "let foo_bar| = 1");
        assert_eq!(after("one\n|two", |it| it.go(Move::Left, false)), "one|\ntwo");
        assert_eq!(after("|one", |it| it.go(Move::Left, false)), "|one");
    }

    #[test]
    fn moving_away_from_a_selection_goes_to_its_edge() {
        assert_eq!(after("a^bc|d", |it| it.go(Move::Left, false)), "a|bcd");
        assert_eq!(after("a|bc^d", |it| it.go(Move::Right, false)), "abc|d");
        assert_eq!(after("a^b|cd", |it| it.go(Move::Right, true)), "a^bc|d");
    }

    #[test]
    fn up_and_down_keep_the_column() {
        assert_eq!(
            after("long li|ne\nab\nlong line", |it| it.go(Move::Down(1), false)),
            "long line\nab|\nlong line"
        );
        let both = |it: &mut Buffer| {
            it.go(Move::Down(1), false);
            it.go(Move::Down(1), false);
        };
        assert_eq!(after("long li|ne\nab\nlong line", both), "long line\nab\nlong li|ne");
        assert_eq!(after("\tx|\nabcdefgh", |it| it.go(Move::Down(1), false)), "\tx\nabcde|fgh");
        assert_eq!(after("a|b\ncd", |it| it.go(Move::Up(1), false)), "|ab\ncd");
        assert_eq!(after("ab\nc|d", |it| it.go(Move::Down(9), false)), "ab\ncd|");
    }

    #[test]
    fn line_and_text_ends() {
        assert_eq!(after("ab\nc|d\n", |it| it.go(Move::LineStart, false)), "ab\n|cd\n");
        assert_eq!(after("ab\nc|d\n", |it| it.go(Move::LineEnd, false)), "ab\ncd|\n");
        assert_eq!(after("ab\nc|d\n", |it| it.go(Move::End, true)), "ab\nc^d\n|");
    }

    #[test]
    fn typing_replaces_the_selection() {
        assert_eq!(after("a^bc|d", |it| it.insert("X")), "aX|d");
        assert_eq!(after("ab|", |it| it.insert("\nc")), "ab\nc|");
        let mut it = buffer("ab|");
        it.insert("\nc\n");
        assert_eq!(it.lines(), [0..2, 3..4, 5..5]);
        assert_eq!((it.line_of(2), it.line_of(3), it.line_of(5)), (0, 1, 2));
    }

    #[test]
    fn deleting() {
        assert_eq!(after("ab|c", |it| it.delete(Move::Left)), "a|c");
        assert_eq!(after("a|bc", |it| it.delete(Move::Right)), "a|c");
        assert_eq!(after("one two|", |it| it.delete(Move::WordLeft)), "one |");
        assert_eq!(after("a^bc|d", |it| it.delete(Move::WordLeft)), "a|d");
        assert_eq!(after("|a", |it| it.delete(Move::Left)), "|a");
    }

    #[test]
    fn a_new_line_keeps_the_indent_and_tab_uses_the_same_kind() {
        assert_eq!(after("\t\tif x {|", |it| it.new_line()), "\t\tif x {\n\t\t|");
        assert_eq!(after("  a|", |it| it.new_line()), "  a\n  |");
        assert_eq!(after("|a\n\tb", |it| it.indent()), "\t|a\n\tb");
        assert_eq!(after("|a\n  b\n    c", |it| it.indent()), "  |a\n  b\n    c");
        assert_eq!(after("|a", |it| it.indent()), "    |a");
    }

    #[test]
    fn undo_takes_back_a_typed_word_at_once_and_redo_brings_it_back() {
        let mut it = buffer("a|");
        for letter in ["b", "c"] {
            it.insert(letter);
        }
        it.delete(Move::Left);
        it.undo();
        assert_eq!(show(&it), "abc|");
        it.undo();
        assert_eq!(show(&it), "a|");
        it.redo();
        assert_eq!(show(&it), "abc|");
        it.insert("d");
        it.redo();
        assert_eq!(show(&it), "abcd|");
        it.undo();
        it.undo();
        it.undo();
        assert_eq!(show(&it), "a|");
    }

    #[test]
    fn undo_brings_the_selection_back() {
        let mut it = buffer("a^bc|d");
        it.insert("");
        it.undo();
        assert_eq!(show(&it), "a^bc|d");
    }

    #[test]
    fn the_word_under_a_double_click() {
        let it = Buffer::new("let foo_bar = 1");
        assert_eq!((it.word_at(6), it.word_at(3)), (4..11, 3..4));
        assert_eq!(Buffer::new("").word_at(0), 0..0);
        assert_eq!(it.word_at(15), 14..15);
    }

    #[test]
    fn tabs_reach_to_the_next_stop() {
        let shown = Shown::new("\ta\tb");
        assert_eq!(shown.text, "    a   b");
        assert_eq!([0, 1, 2, 3, 4].map(|at| shown.to_shown(at)), [0, 4, 5, 8, 9]);
        assert_eq!([0, 1, 3, 4, 5, 6, 7, 8, 9].map(|at| shown.of_shown(at)), [0, 0, 1, 1, 2, 2, 3, 3, 4]);
        assert_eq!(Shown::new("é\tb").text, "é   b");
    }

    #[test]
    fn letters_that_could_hide_something_are_visible() {
        let shown = Shown::new("a\u{202e}b\r\0");
        assert_eq!(shown.text, "a▯b  ");
        assert_eq!(shown.to_shown(4), 4);
    }

    #[test]
    fn a_new_text_keeps_the_cursor_at_its_words() {
        assert_eq!(after("one\ntw|o\n", |it| it.renew("zero\none\ntwo\n")), "zero\none\ntw|o\n");
        assert_eq!(after("on|e\ntwo\n", |it| it.renew("one\ntwo\nthree\n")), "on|e\ntwo\nthree\n");
        assert_eq!(after("aa|a", |it| it.renew("aa")), "aa|");
        assert_eq!(after("é^x|é", |it| it.renew("éyé")), "é^y|é");
        let undone = after("one\ntw|o\n", |it| {
            it.insert("!");
            it.renew("zero\none\ntw!o\n");
            it.undo();
            it.undo();
        });
        assert_eq!(undone, "one\ntw|o\n");
    }
}
