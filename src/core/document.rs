//! One file as the code view shows it: both sides, their colours and their changes.

use std::ops::Range;

use super::diff::{self, Hunk, Row};
use super::git::{Change, Kind};
use super::review::Sides;
use super::syntax::{self, Lang, Role, Span, Symbol};

/// Above this many bytes a file is not shown.
const TOO_LARGE: usize = 20_000_000;
/// Above this many bytes a file has no colours.
const NO_COLOURS: usize = 2_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Body {
    #[default]
    Text,
    Binary,
    TooLarge,
    Submodule,
    /// The file is not on disk and is not a change either.
    Missing,
}

#[derive(Clone, Debug, Default)]
pub struct Side {
    pub text: String,
    pub lines: Vec<Range<usize>>,
    spans: Vec<Span>,
}

#[derive(Clone, Debug, Default)]
pub struct Document {
    pub path: String,
    pub change: Option<Change>,
    pub sides: Sides,
    pub body: Body,
    pub old: Side,
    pub new: Side,
    pub hunks: Vec<Hunk>,
    pub rows: Vec<Row>,
    /// What the file on disk defines.
    pub outline: Vec<Symbol>,
}

/// A piece of a line with one look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Bytes from the start of the line.
    pub range: Range<usize>,
    pub role: Option<Role>,
    /// Whether this is a marked word, such as a changed one.
    pub word: bool,
}

/// The colours of a text, unless it is too long for them.
pub fn colours(lang: Lang, text: &str) -> Vec<Span> {
    if text.len() <= NO_COLOURS { syntax::highlight(lang, text) } else { Vec::new() }
}

impl Side {
    fn new(path: &str, bytes: &[u8]) -> Side {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let lines = diff::lines(&text);
        let spans = Lang::of(path).map(|lang| colours(lang, &text)).unwrap_or_default();
        Side { text, lines, spans }
    }

    pub fn line(&self, line: usize) -> &str {
        &self.text[self.lines[line].clone()]
    }

    pub fn pieces(&self, line: usize, words: &[Range<usize>]) -> Vec<Piece> {
        pieces(&self.spans, self.lines[line].clone(), words)
    }
}

/// Splits a line where its colour or its word marks change.
pub fn pieces(spans: &[Span], whole: Range<usize>, words: &[Range<usize>]) -> Vec<Piece> {
    let from = spans.partition_point(|span| span.range.end <= whole.start);
    let spans = spans[from..].iter().take_while(|span| span.range.start < whole.end);
    let spans: Vec<(Range<usize>, Role)> = spans
        .map(|span| {
            let start = span.range.start.max(whole.start) - whole.start;
            (start..span.range.end.min(whole.end) - whole.start, span.role)
        })
        .collect();
    let mut cuts = vec![0, whole.len()];
    cuts.extend(spans.iter().map(|span| &span.0).chain(words).flat_map(|range| [range.start, range.end]));
    cuts.sort_unstable();
    cuts.dedup();
    let mut pieces = Vec::with_capacity(cuts.len());
    let (mut span, mut word) = (0, 0);
    for cut in cuts.windows(2) {
        let range = cut[0]..cut[1];
        while spans.get(span).is_some_and(|it| it.0.end <= range.start) {
            span += 1;
        }
        while words.get(word).is_some_and(|it| it.end <= range.start) {
            word += 1;
        }
        pieces.push(Piece {
            role: spans.get(span).filter(|it| it.0.start <= range.start).map(|it| it.1),
            word: words.get(word).is_some_and(|it| it.start <= range.start),
            range,
        });
    }
    pieces
}

impl Document {
    pub fn new(path: &str, change: Option<Change>, sides: Sides) -> Document {
        let size = |side: &Option<Vec<u8>>| side.as_ref().map_or(0, Vec::len);
        let binary = |side: &Option<Vec<u8>>| {
            side.as_ref().is_some_and(|bytes| bytes[..bytes.len().min(8000)].contains(&0))
        };
        let body = match change.as_ref().map(|change| change.kind) {
            Some(Kind::Submodule) => Body::Submodule,
            Some(Kind::Whole) => Body::Binary,
            None if sides.disk.is_none() => Body::Missing,
            _ if size(&sides.base).max(size(&sides.disk)) > TOO_LARGE => Body::TooLarge,
            _ if binary(&sides.base) || binary(&sides.disk) => Body::Binary,
            _ => Body::Text,
        };
        let mut document = Document { path: path.into(), body, change, sides, ..Default::default() };
        if body != Body::Text {
            return document;
        }
        let disk = document.sides.disk.as_deref().unwrap_or_default();
        document.new = Side::new(path, disk);
        if let Some(lang) = Lang::of(path).filter(|_| disk.len() <= NO_COLOURS) {
            document.outline = syntax::symbols(lang, &document.new.text);
        }
        if let Some(change) = &document.change {
            let base = document.sides.base.as_deref().unwrap_or_default();
            document.old = Side::new(change.from.as_deref().unwrap_or(path), base);
            document.hunks = diff::hunks(base, disk);
            document.rows = diff::rows(&document.old.text, &document.new.text, &document.hunks);
        } else {
            document.rows = diff::rows(&document.new.text, &document.new.text, &[]);
        }
        document
    }

    /// Saving must not damage what the editor cannot show.
    pub fn can_edit(&self) -> bool {
        let disk = self.sides.disk.as_deref();
        self.body == Body::Text && disk.is_some_and(|text| std::str::from_utf8(text).is_ok())
    }

    /// The change that holds the last difference between this text and an older one.
    pub fn newest_hunk(&self, before: &Document) -> Option<usize> {
        let bytes = |document: &'_ Document| document.sides.disk.clone().unwrap_or_default();
        let edits = diff::hunks(&bytes(before), &bytes(self));
        let edit = &edits.last()?.new;
        self.hunks.iter().rposition(|hunk| hunk.new.start <= edit.end && edit.start <= hunk.new.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::git::Status;

    fn sides(base: Option<&str>, disk: Option<&str>) -> Sides {
        Sides { base: base.map(Into::into), disk: disk.map(Into::into) }
    }

    fn change(path: &str, status: Status, kind: Kind) -> Change {
        Change {
            path: path.into(),
            from: None,
            status,
            old: None,
            new: None,
            added: 0,
            removed: 0,
            kind,
            program: false,
        }
    }

    fn modified(base: &str, disk: &str) -> Document {
        let change = change("a.go", Status::Modified, Kind::Text);
        Document::new("a.go", Some(change), sides(Some(base), Some(disk)))
    }

    #[test]
    fn a_changed_file_has_rows_and_hunks() {
        let document = modified("package a\nvar x = 1\n", "package a\nvar x = 2\nvar y = 3\n");
        assert_eq!((document.body, document.hunks.len(), document.rows.len()), (Body::Text, 1, 4));
        assert_eq!(document.new.line(2), "var y = 3");
    }

    #[test]
    fn a_file_without_changes_has_plain_rows() {
        let document = Document::new("a.go", None, sides(None, Some("package a\n")));
        assert_eq!((document.body, document.hunks.len(), document.rows.len()), (Body::Text, 0, 1));
        assert_eq!(document.rows[0].mark, diff::Mark::Same);
    }

    #[test]
    fn what_cannot_be_shown_as_text_says_why() {
        let binary = Document::new("a.png", None, sides(None, Some("a\0b")));
        assert_eq!((binary.body, binary.rows.len()), (Body::Binary, 0));
        let whole = change("link", Status::Modified, Kind::Whole);
        assert_eq!(Document::new("link", Some(whole), sides(None, None)).body, Body::Binary);
        let module = change("lib", Status::Modified, Kind::Submodule);
        assert_eq!(Document::new("lib", Some(module), sides(None, None)).body, Body::Submodule);
        assert_eq!(Document::new("gone.go", None, sides(None, None)).body, Body::Missing);
        let huge = Sides { base: None, disk: Some(vec![b'a'; TOO_LARGE + 1]) };
        assert_eq!(Document::new("big.sql", None, huge).body, Body::TooLarge);
    }

    #[test]
    fn a_line_is_cut_where_its_look_changes() {
        let document = modified("", "var x = \"hi\" // two words\n");
        let pieces = document.new.pieces(0, &[4..5, 16..19]);
        let shown: Vec<_> = pieces
            .iter()
            .map(|piece| (&document.new.line(0)[piece.range.clone()], piece.role, piece.word))
            .collect();
        assert_eq!(
            shown,
            [
                ("var", Some(Role::Keyword), false),
                (" ", None, false),
                ("x", None, true),
                (" = ", None, false),
                ("\"hi\"", Some(Role::String), false),
                (" ", None, false),
                ("// ", Some(Role::Comment), false),
                ("two", Some(Role::Comment), true),
                (" words", Some(Role::Comment), false),
            ]
        );
    }

    #[test]
    fn a_comment_over_many_lines_colours_each_of_them() {
        let document = Document::new("a.go", None, sides(None, Some("/* one\n\ntwo */\nvar x int\n")));
        assert_eq!(document.new.pieces(1, &[]), []);
        assert_eq!(
            document.new.pieces(2, &[]),
            [Piece { range: 0..6, role: Some(Role::Comment), word: false }]
        );
    }

    #[test]
    fn a_file_with_broken_letters_is_shown_but_not_edited() {
        let broken = Sides { base: None, disk: Some(b"ok \xff\n".to_vec()) };
        let document = Document::new("a.txt", None, broken);
        assert_eq!((document.body, document.new.line(0)), (Body::Text, "ok \u{fffd}"));
        assert!(!document.can_edit());
        assert!(Document::new("a.txt", None, sides(None, Some("ok\n"))).can_edit());
        assert!(Document::new("a.txt", None, sides(None, Some(""))).can_edit());
        assert!(!Document::new("a.txt", None, sides(None, None)).can_edit());
    }

    #[test]
    fn following_goes_to_the_newest_change() {
        let base = "a\nb\nc\nd\ne\nf\n";
        let before = modified(base, "a\nb\nc\nd\nE\nf\n");
        let after = modified(base, "a\nB\nc\nd\nE\nf\n");
        assert_eq!((after.hunks.len(), after.newest_hunk(&before)), (2, Some(0)));
        assert_eq!(after.newest_hunk(&after), None);
        let shorter = modified(base, "a\nc\nd\nE\nf\n");
        assert_eq!(shorter.newest_hunk(&after), Some(0));
    }
}
