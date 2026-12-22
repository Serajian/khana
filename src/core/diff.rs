//! Line changes, the words inside them, and how both are laid out in rows.

use std::collections::HashSet;
use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput, sources::byte_lines};

/// One block of changed lines. The ranges count lines from zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub mark: Mark,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub hunk: Option<usize>,
    /// Byte ranges of the changed words inside the line.
    pub words: Vec<Range<usize>>,
}

/// What a view draws, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Row(usize),
    Fold { start: usize, len: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pair {
    Both(usize),
    Change { left: Option<usize>, right: Option<usize> },
    Fold { start: usize, len: usize },
}

/// Unchanged lines kept around a change.
const CONTEXT: usize = 3;
/// A fold has to hide at least this many lines to be worth a click.
const MIN_FOLD: usize = 4;
/// Longer lines are generated code. Word marks would only slow them down.
const MAX_WORD_LINE: usize = 2_000;

pub fn hunks(old: &[u8], new: &[u8]) -> Vec<Hunk> {
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks()
        .map(|hunk| Hunk {
            old: hunk.before.start as usize..hunk.before.end as usize,
            new: hunk.after.start as usize..hunk.after.end as usize,
        })
        .collect()
}

/// Splits text into lines without their line endings.
pub fn lines(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let range = start..start + line.trim_end_matches('\n').trim_end_matches('\r').len();
            start += line.len();
            range
        })
        .collect()
}

pub fn rows(old: &str, new: &str, hunks: &[Hunk]) -> Vec<Row> {
    let (old_lines, new_lines) = (lines(old), lines(new));
    let row = |mark, old, new, hunk| Row { mark, old, new, hunk, words: Vec::new() };
    let mut rows = Vec::with_capacity(new_lines.len());
    let (mut old_line, mut new_line) = (0, 0);
    for (index, hunk) in hunks.iter().enumerate() {
        while new_line < hunk.new.start {
            rows.push(row(Mark::Same, Some(old_line), Some(new_line), None));
            old_line += 1;
            new_line += 1;
        }
        let first = rows.len();
        for line in hunk.old.clone() {
            rows.push(row(Mark::Removed, Some(line), None, Some(index)));
        }
        for line in hunk.new.clone() {
            rows.push(row(Mark::Added, None, Some(line), Some(index)));
        }
        for pair in 0..hunk.old.len().min(hunk.new.len()) {
            let before = &old[old_lines[hunk.old.start + pair].clone()];
            let after = &new[new_lines[hunk.new.start + pair].clone()];
            if let Some((removed, added)) = words(before, after) {
                rows[first + pair].words = removed;
                rows[first + hunk.old.len() + pair].words = added;
            }
        }
        (old_line, new_line) = (hunk.old.end, hunk.new.end);
    }
    while new_line < new_lines.len() {
        rows.push(row(Mark::Same, Some(old_line), Some(new_line), None));
        old_line += 1;
        new_line += 1;
    }
    rows
}

/// Words, runs of spaces, and single signs.
fn tokens(line: &str) -> Vec<&str> {
    let kind = |c: char| match c {
        c if c.is_alphanumeric() || c == '_' => 1,
        c if c.is_whitespace() => 2,
        _ => 0,
    };
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        let end = chars.peek().map_or(line.len(), |next| next.0);
        let joined = kind(c) != 0 && chars.peek().is_some_and(|next| kind(next.1) == kind(c));
        if !joined {
            tokens.push(&line[start..end]);
            start = end;
        }
    }
    tokens
}

/// The parts of a line that changed, in bytes.
pub type Words = Vec<Range<usize>>;

/// The words that differ between two versions of a line, or `None` when the
/// lines have too little in common for word marks to help.
pub fn words(old: &str, new: &str) -> Option<(Words, Words)> {
    if old.len().max(new.len()) > MAX_WORD_LINE {
        return None;
    }
    let (old_tokens, new_tokens) = (tokens(old), tokens(new));
    let mut input = InternedInput::default();
    input.update_before(old_tokens.iter().copied());
    input.update_after(new_tokens.iter().copied());
    let diff = Diff::compute(Algorithm::MyersMinimal, &input);

    let size = |token: &str| if token.trim().is_empty() { 0 } else { token.chars().count() };
    let total = |tokens: &[&str]| tokens.iter().map(|token| size(token)).sum::<usize>();
    let shared: usize = (old_tokens.iter().enumerate())
        .filter(|(index, _)| !diff.is_removed(*index as u32))
        .map(|(_, token)| size(token))
        .sum();
    if shared * 5 < total(&old_tokens).max(total(&new_tokens)) * 2 {
        return None;
    }

    let marks = |tokens: &[&str], changed: &dyn Fn(u32) -> bool| {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut start = 0;
        let mut only_space_since = false;
        for (index, token) in tokens.iter().enumerate() {
            let end = start + token.len();
            if changed(index as u32) {
                match ranges.last_mut() {
                    Some(last) if last.end == start || only_space_since => last.end = end,
                    _ => ranges.push(start..end),
                }
                only_space_since = true;
            } else if !token.trim().is_empty() {
                only_space_since = false;
            }
            start = end;
        }
        ranges
    };
    Some((
        marks(&old_tokens, &|index| diff.is_removed(index)),
        marks(&new_tokens, &|index| diff.is_added(index)),
    ))
}

/// Hides long unchanged parts. `opened` holds the first row of every fold the
/// user has opened. A file without changes is shown whole.
pub fn fold(rows: &[Row], opened: &HashSet<usize>) -> Vec<Item> {
    let mut near = vec![false; rows.len()];
    for (index, row) in rows.iter().enumerate() {
        if row.mark != Mark::Same {
            let end = (index + CONTEXT + 1).min(rows.len());
            near[index.saturating_sub(CONTEXT)..end].fill(true);
        }
    }
    let nothing_changed = !near.contains(&true);
    let mut items = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        let len = near[index..].iter().take_while(|near| !**near).count();
        if len >= MIN_FOLD && !nothing_changed && !opened.contains(&index) {
            items.push(Item::Fold { start: index, len });
            index += len;
        } else {
            let end = index + len.max(1);
            items.extend((index..end).map(Item::Row));
            index = end;
        }
    }
    items
}

/// Lines both sides up for the side by side view.
pub fn pairs(items: &[Item], rows: &[Row]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut index = 0;
    while index < items.len() {
        let first = match items[index] {
            Item::Fold { start, len } => {
                pairs.push(Pair::Fold { start, len });
                index += 1;
                continue;
            }
            Item::Row(row) => row,
        };
        let Some(hunk) = rows[first].hunk else {
            pairs.push(Pair::Both(first));
            index += 1;
            continue;
        };
        let len = rows[first..].iter().take_while(|row| row.hunk == Some(hunk)).count();
        let removed = rows[first..first + len].iter().take_while(|row| row.mark == Mark::Removed).count();
        let added = len - removed;
        pairs.extend((0..removed.max(added)).map(|line| Pair::Change {
            left: (line < removed).then_some(first + line),
            right: (line < added).then_some(first + removed + line),
        }));
        index += len;
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(old: &str, new: &str) -> String {
        let hunks = hunks(old.as_bytes(), new.as_bytes());
        rows(old, new, &hunks)
            .iter()
            .map(|row| match row.mark {
                Mark::Same => ' ',
                Mark::Added => '+',
                Mark::Removed => '-',
            })
            .collect()
    }

    fn marked<'a>(line: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
        ranges.iter().map(|range| &line[range.clone()]).collect()
    }

    #[test]
    fn separate_changes_are_separate_hunks() {
        let found = hunks(b"a\nb\nc\nd\n", b"a\nB\nc\nd\ne\n");
        assert_eq!(found, vec![Hunk { old: 1..2, new: 1..2 }, Hunk { old: 4..4, new: 4..5 }]);
    }

    #[test]
    fn equal_texts_have_no_hunks() {
        assert!(hunks(b"a\n", b"a\n").is_empty());
        assert!(hunks(b"", b"").is_empty());
    }

    #[test]
    fn a_missing_last_newline_is_a_change() {
        assert_eq!(hunks(b"a\nb", b"a\nb\n"), vec![Hunk { old: 1..2, new: 1..2 }]);
    }

    #[test]
    fn lines_drop_unix_and_windows_endings() {
        let text = "a\r\nbc\n\nd";
        let found: Vec<_> = lines(text).into_iter().map(|line| &text[line]).collect();
        assert_eq!(found, ["a", "bc", "", "d"]);
        assert!(lines("").is_empty());
        assert_eq!(lines("a\n").len(), 1);
    }

    #[test]
    fn rows_put_removed_lines_before_added_lines() {
        assert_eq!(marks("a\nb\nc\n", "a\nx\ny\nc\n"), " -++ ");
        assert_eq!(marks("", "a\nb\n"), "++");
        assert_eq!(marks("a\nb\n", ""), "--");
    }

    #[test]
    fn rows_number_each_side() {
        let (old, new) = ("a\nb\nc\n", "a\nc\n");
        let rows = rows(old, new, &hunks(old.as_bytes(), new.as_bytes()));
        let numbers: Vec<_> = rows.iter().map(|row| (row.old, row.new, row.hunk)).collect();
        assert_eq!(numbers, [(Some(0), Some(0), None), (Some(1), None, Some(0)), (Some(2), Some(1), None)]);
    }

    #[test]
    fn words_mark_only_what_changed() {
        let (old, new) = ("return s.Expires.Sub(now)", "return s.Expires.Add(now)");
        let (a, b) = words(old, new).unwrap();
        assert_eq!(marked(old, &a), ["Sub"]);
        assert_eq!(marked(new, &b), ["Add"]);
    }

    #[test]
    fn words_join_marks_across_a_space() {
        let (old, new) = ("let total = one two;", "let total = three four;");
        let (a, b) = words(old, new).unwrap();
        assert_eq!(marked(old, &a), ["one two"]);
        assert_eq!(marked(new, &b), ["three four"]);
    }

    #[test]
    fn unrelated_lines_get_no_word_marks() {
        assert_eq!(words("return nil", "log.Printf(\"%s\", session)"), None);
    }

    #[test]
    fn words_keep_persian_letters_whole() {
        let (old, new) = ("// سلام دنیا بزرگ", "// سلام دنیا کوچک");
        let (a, b) = words(old, new).unwrap();
        assert_eq!(marked(old, &a), ["بزرگ"]);
        assert_eq!(marked(new, &b), ["کوچک"]);
    }

    fn numbered(count: usize) -> String {
        (0..count).map(|n| format!("line {n}\n")).collect()
    }

    #[test]
    fn folds_keep_three_lines_around_a_change() {
        let old = numbered(20);
        let new = old.replace("line 10\n", "changed\n");
        let rows = rows(&old, &new, &hunks(old.as_bytes(), new.as_bytes()));
        let items = fold(&rows, &HashSet::new());
        assert_eq!(items[0], Item::Fold { start: 0, len: 7 });
        assert_eq!(items[1], Item::Row(7));
        assert_eq!(items[8], Item::Row(14));
        assert_eq!(items[9], Item::Fold { start: 15, len: 6 });
        assert_eq!(items.len(), 10);
    }

    #[test]
    fn an_opened_fold_shows_its_lines() {
        let old = numbered(20);
        let new = old.replace("line 10\n", "changed\n");
        let rows = rows(&old, &new, &hunks(old.as_bytes(), new.as_bytes()));
        let items = fold(&rows, &HashSet::from([0]));
        assert_eq!(items[0], Item::Row(0));
        assert_eq!(items.last(), Some(&Item::Fold { start: 15, len: 6 }));
    }

    #[test]
    fn short_gaps_and_unchanged_files_are_not_folded() {
        let old = numbered(12);
        let new = old.replace("line 0\n", "x\n").replace("line 10\n", "y\n");
        let changed = rows(&old, &new, &hunks(old.as_bytes(), new.as_bytes()));
        assert!(fold(&changed, &HashSet::new()).iter().all(|item| matches!(item, Item::Row(_))));

        let same = rows(&old, &old, &[]);
        assert_eq!(fold(&same, &HashSet::new()).len(), 12);
    }

    #[test]
    fn pairs_line_up_both_sides() {
        let (old, new) = ("a\nb\nc\nz\n", "a\nx\nz\n");
        let rows = rows(old, new, &hunks(old.as_bytes(), new.as_bytes()));
        let items = fold(&rows, &HashSet::new());
        assert_eq!(
            pairs(&items, &rows),
            [
                Pair::Both(0),
                Pair::Change { left: Some(1), right: Some(3) },
                Pair::Change { left: Some(2), right: None },
                Pair::Both(4),
            ]
        );
    }
}
