//! The file tree as a flat list of visible rows.

use std::collections::HashSet;

use super::git::{Change, Status};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub path: String,
    /// Where its name starts in `path`, behind the folder it is shown in.
    pub from: usize,
    pub depth: usize,
    /// `None` for a file, otherwise whether the folder is open.
    pub open: Option<bool>,
    pub status: Option<Status>,
    /// A folder with a change somewhere below it.
    pub changed: bool,
}

impl Node {
    pub fn name(&self) -> &str {
        &self.path[self.from..]
    }

    /// The folder it is shown in.
    pub fn parent(&self) -> &str {
        self.path[..self.from].trim_end_matches('/')
    }
}

/// The rows of the tree. Deleted files stay visible while they are in `changes`.
pub fn flat(files: &[String], changes: &[Change], open: &HashSet<String>) -> Vec<Node> {
    let changed = states(changes);
    let mut all: Vec<&str> = files.iter().map(String::as_str).collect();
    all.extend(changed.iter().filter(|it| it.1 == Status::Deleted).map(|it| it.0));
    all.sort_unstable();
    all.dedup();
    let mut nodes = Vec::new();
    walk(&all, "", 0, &changed, &|folder| open.contains(folder), false, &mut nodes);
    nodes
}

/// The rows of the changed files. A folder with nothing in it but one other folder shares its row.
pub fn changed(changes: &[Change], closed: &HashSet<String>) -> Vec<Node> {
    let changed = states(changes);
    let all: Vec<&str> = changed.iter().map(|it| it.0).collect();
    let mut nodes = Vec::new();
    walk(&all, "", 0, &changed, &|folder| !closed.contains(folder), true, &mut nodes);
    nodes
}

/// Sorts paths the way the tree shows them: folders first, and names without a look at their case.
pub fn place(path: &str) -> Vec<(bool, String, String)> {
    let last = path.matches('/').count();
    path.split('/').enumerate().map(|(at, name)| (at == last, name.to_lowercase(), name.into())).collect()
}

fn states(changes: &[Change]) -> Vec<(&str, Status)> {
    let mut changed: Vec<_> = changes.iter().map(|it| (it.path.as_str(), it.status)).collect();
    changed.sort_unstable_by_key(|it| it.0);
    changed
}

/// `files` is sorted and holds only what is below `folder`, so each folder in it is one run of names.
fn walk(
    files: &[&str],
    folder: &str,
    depth: usize,
    changed: &[(&str, Status)],
    open: &dyn Fn(&str) -> bool,
    joined: bool,
    nodes: &mut Vec<Node>,
) {
    let mut folders = Vec::new();
    let mut plain = Vec::new();
    let mut rest = files;
    while let Some(first) = rest.first() {
        match first[folder.len()..].find('/') {
            Some(slash) => {
                let inside = &first[..folder.len() + slash + 1];
                let (these, others) = rest.split_at(rest.partition_point(|it| it.starts_with(inside)));
                folders.push((inside, these));
                rest = others;
            }
            None => {
                plain.push(*first);
                rest = &rest[1..];
            }
        }
    }
    // Without the slash: `a` comes before `a-b`, but `a/` comes after `a-b/`.
    folders.sort_by_cached_key(|it| (it.0.trim_end_matches('/').to_lowercase(), it.0));
    plain.sort_by_cached_key(|it| (it.to_lowercase(), *it));
    for (mut inside, these) in folders {
        if joined && let (Some(first), Some(last)) = (these.first(), these.last()) {
            // What the first and the last name have in common, all names between them have too.
            let same = first.bytes().zip(last.bytes()).take_while(|(a, b)| a == b).count();
            if let Some(slash) = first.as_bytes()[..same].iter().rposition(|it| *it == b'/') {
                inside = &first[..=slash];
            }
        }
        let path = inside.trim_end_matches('/');
        let from = changed.partition_point(|it| it.0 < inside);
        nodes.push(Node {
            path: path.into(),
            from: folder.len(),
            depth,
            open: Some(open(path)),
            status: None,
            changed: changed.get(from).is_some_and(|it| it.0.starts_with(inside)),
        });
        if open(path) {
            walk(these, inside, depth + 1, changed, open, joined, nodes);
        }
    }
    for path in plain {
        let status = changed.binary_search_by_key(&path, |it| it.0).ok().map(|at| changed[at].1);
        let from = folder.len();
        nodes.push(Node { path: path.into(), from, depth, open: None, status, changed: false });
    }
}

/// Every folder above a file.
pub fn folders(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::git::Kind;

    fn change(path: &str, status: Status) -> Change {
        Change {
            path: path.into(),
            from: None,
            status,
            old: None,
            new: None,
            added: 0,
            removed: 0,
            kind: Kind::Text,
            program: false,
        }
    }

    fn show(files: &[&str], changes: &[Change], open: &[&str]) -> Vec<String> {
        let files: Vec<_> = files.iter().map(|file| file.to_string()).collect();
        let open = open.iter().map(|path| path.to_string()).collect();
        lines(&flat(&files, changes, &open))
    }

    fn lines(nodes: &[Node]) -> Vec<String> {
        let line = |node: &Node| {
            let mark = match (node.open, node.status, node.changed) {
                (Some(true), _, true) => "v*",
                (Some(true), ..) => "v",
                (Some(false), _, true) => ">*",
                (Some(false), ..) => ">",
                (None, Some(Status::Deleted), _) => "D",
                (None, Some(_), _) => "M",
                (None, None, _) => "-",
            };
            format!("{}{mark} {}", "  ".repeat(node.depth), node.name())
        };
        nodes.iter().map(line).collect()
    }

    #[test]
    fn folders_come_first_and_names_ignore_case() {
        let files = ["README.md", "Zed/a", "api/b", "go.mod", "Makefile"];
        assert_eq!(show(&files, &[], &[]), ["> api", "> Zed", "- go.mod", "- Makefile", "- README.md"]);
    }

    #[test]
    fn only_open_folders_show_what_is_inside() {
        let files = ["a/b/c.go", "a/d.go", "a-b/x", "e"];
        assert_eq!(show(&files, &[], &["a"]), ["v a", "  > b", "  - d.go", "> a-b", "- e"]);
        assert_eq!(
            show(&files, &[], &["a", "a/b"]),
            ["v a", "  v b", "    - c.go", "  - d.go", "> a-b", "- e"]
        );
    }

    #[test]
    fn a_folder_shows_that_something_changed_below_it() {
        let files = ["a/b/c.go", "ab/d.go"];
        let changes = [change("a/b/c.go", Status::Modified)];
        assert_eq!(show(&files, &changes, &["a", "a/b"]), ["v* a", "  v* b", "    M c.go", "> ab"]);
    }

    #[test]
    fn a_deleted_file_stays_until_its_change_is_gone() {
        let changes = [change("old/gone.go", Status::Deleted)];
        assert_eq!(show(&["a"], &changes, &["old"]), ["v* old", "  D gone.go", "- a"]);
        assert_eq!(show(&["a"], &[], &["old"]), ["- a"]);
    }

    fn modified(paths: &[&str]) -> Vec<Change> {
        paths.iter().map(|path| change(path, Status::Modified)).collect()
    }

    #[test]
    fn changes_sit_in_their_folders_and_lonely_folders_share_a_row() {
        let paths = ["go.mod", "core/user/a.go", "core/user/b.go", "core/db/pg/c.go", "docs/d.md"];
        let changes = modified(&paths);
        let all = ["v* core", "  v* db/pg", "    M c.go", "  v* user", "    M a.go", "    M b.go"];
        let rest = ["v* docs", "  M d.md", "M go.mod"];
        assert_eq!(lines(&changed(&changes, &HashSet::new())), [&all[..], &rest].concat());
        let closed = HashSet::from(["core/db/pg".to_string(), "docs".to_string()]);
        assert_eq!(
            lines(&changed(&changes, &closed)),
            ["v* core", "  >* db/pg", "  v* user", "    M a.go", "    M b.go", ">* docs", "M go.mod"]
        );
        let one = changed(&changes[1..3], &HashSet::new());
        assert_eq!(lines(&one), ["v* core/user", "  M a.go", "  M b.go"]);
        assert_eq!((one[0].parent(), one[1].parent()), ("", "core/user"));
    }

    #[test]
    fn letters_of_more_than_one_byte_are_not_cut_apart() {
        let changes = modified(&["\u{e9}t\u{e9}/\u{e9}.go", "\u{e9}t\u{e9}/\u{e8}.go"]);
        assert_eq!(lines(&changed(&changes, &HashSet::new())).len(), 3);
    }

    #[test]
    fn a_list_sorted_by_place_has_the_order_of_the_tree() {
        let paths =
            ["a/x", "a-b/y", "B/z", "b/q", "a.go", "A.md", "a/B/c", "a/b/c/d", "Zed", "a/b.go", "b.go"];
        let changes = modified(&paths);
        let mut sorted = paths;
        sorted.sort_by_cached_key(|path| place(path));
        let nodes = changed(&changes, &HashSet::new());
        let files: Vec<_> = nodes.iter().filter(|it| it.open.is_none()).map(|it| it.path.as_str()).collect();
        assert_eq!(files, sorted);
    }

    #[test]
    fn the_folders_above_a_file() {
        assert_eq!(folders("a/b/c.go").collect::<Vec<_>>(), ["a", "a/b"]);
        assert_eq!(folders("c.go").count(), 0);
    }
}
