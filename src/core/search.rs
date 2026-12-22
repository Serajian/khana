//! Searches the text and the names in a project.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use regex::bytes::RegexBuilder;

use super::syntax::{Lang, Symbol, symbols};

/// Bigger files are data, not code.
const LARGEST: u64 = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    /// Counted from zero.
    pub line: usize,
    pub text: String,
}

/// The names in every file, read again only where a file has changed.
#[derive(Default)]
pub struct Names(HashMap<String, (SystemTime, Vec<Symbol>)>);

/// Finds lines that contain `query`, whatever the case of the letters.
pub fn text(root: &Path, files: &[String], query: &str, limit: usize) -> Vec<Hit> {
    let Ok(pattern) = RegexBuilder::new(&regex::escape(query)).case_insensitive(true).build() else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for path in files {
        let Some(content) = read(&root.join(path)) else { continue };
        let (mut line, mut counted) = (0, 0);
        let mut from = 0;
        while let Some(found) = pattern.find_at(&content, from) {
            line += content[counted..found.start()].iter().filter(|byte| **byte == b'\n').count();
            counted = found.start();
            let start = content[..counted].iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
            let end = content[counted..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(content.len(), |at| counted + at);
            // A minified line would fill the memory with copies of itself.
            let shown = String::from_utf8_lossy(&content[start..end.min(start + 400)]);
            hits.push(Hit { path: path.clone(), line, text: shown.trim().to_string() });
            if hits.len() == limit {
                return hits;
            }
            from = end;
        }
    }
    hits
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok().filter(|meta| meta.is_file() && meta.len() <= LARGEST)?;
    let content = fs::read(path).ok()?;
    let start = &content[..content.len().min(8_000)];
    (meta.len() > 0 && !start.contains(&0)).then_some(content)
}

fn read_names(root: &Path, path: &str) -> Vec<Symbol> {
    let Some(lang) = Lang::of(path) else { return Vec::new() };
    read(&root.join(path)).map_or(Vec::new(), |content| symbols(lang, &String::from_utf8_lossy(&content)))
}

impl Names {
    /// Finds names that contain every word of `query`. Names that start with it come first.
    pub fn find(
        &mut self,
        root: &Path,
        files: &[String],
        query: &str,
        limit: usize,
    ) -> Vec<(String, Symbol)> {
        self.refresh(root, files);
        let asked = words(query);
        let first = asked.first().cloned().unwrap_or_default();
        let mut found: Vec<(bool, usize, &String, &Symbol)> = Vec::new();
        for path in files {
            let names = self.0.get(path).map_or(&[][..], |it| &it.1);
            let fitting = names.iter().filter(|symbol| fits(&symbol.name, &asked));
            found.extend(fitting.map(|symbol| {
                (!symbol.name.to_lowercase().starts_with(&first), symbol.name.len(), path, symbol)
            }));
        }
        found.sort_by(|a, b| (a.0, a.1, a.2, a.3.line).cmp(&(b.0, b.1, b.2, b.3.line)));
        found.into_iter().take(limit).map(|it| (it.2.clone(), it.3.clone())).collect()
    }

    fn refresh(&mut self, root: &Path, files: &[String]) {
        let time = |path: &String| fs::metadata(root.join(path)).and_then(|meta| meta.modified()).ok();
        let code = files.iter().filter(|path| Lang::of(path).is_some());
        let stale: Vec<(&String, SystemTime)> = code
            .filter_map(|path| Some((path, time(path)?)))
            .filter(|(path, time)| self.0.get(*path).is_none_or(|known| known.0 != *time))
            .collect();
        let workers = std::thread::available_parallelism().map_or(1, |count| count.get()).min(4);
        let size = stale.len().div_ceil(workers).max(1);
        std::thread::scope(|scope| {
            let read_part = |part: &[(&String, SystemTime)]| -> Vec<_> {
                part.iter().map(|(path, time)| (path.to_string(), (*time, read_names(root, path)))).collect()
            };
            let parts: Vec<_> = stale.chunks(size).map(|part| scope.spawn(move || read_part(part))).collect();
            for part in parts {
                self.0.extend(part.join().unwrap_or_default());
            }
        });
    }
}

/// Whether a text contains every word of a search.
pub fn fits(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|word| text.contains(word))
}

pub fn words(query: &str) -> Vec<String> {
    query.to_lowercase().split_whitespace().map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Vec<String>) {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        (folder, files.iter().map(|it| it.0.to_string()).collect())
    }

    #[test]
    fn text_is_found_in_any_case_with_its_line() {
        let (folder, files) =
            project(&[("a.go", "one\n\tErrExpired = 1\n"), ("b/c.txt", "errexpired\r\nسلام دنیا\n")]);
        let hits = text(folder.path(), &files, "errExpired", 10);
        let hit = |path: &str, line, text: &str| Hit { path: path.into(), line, text: text.into() };
        assert_eq!(hits, [hit("a.go", 1, "ErrExpired = 1"), hit("b/c.txt", 0, "errexpired")]);
        assert_eq!(text(folder.path(), &files, "سلام", 10).len(), 1);
    }

    #[test]
    fn a_search_stops_at_its_limit_and_skips_what_is_not_text() {
        let (folder, mut files) = project(&[("a.txt", &"x\n".repeat(50)), ("b.bin", "x\0x")]);
        files.push("gone.txt".into());
        assert_eq!(text(folder.path(), &files, "x", 10).len(), 10);
        assert_eq!(text(folder.path(), &files, "x", 100).len(), 50);
    }

    #[test]
    fn names_that_start_with_the_query_come_first() {
        let (folder, files) = project(&[("a.go", "package a\n\nfunc doNew() {}\nfunc New() {}\n")]);
        let found = Names::default().find(folder.path(), &files, "new", 10);
        let names: Vec<_> = found.iter().map(|it| (it.1.name.as_str(), it.1.line)).collect();
        assert_eq!(names, [("New", 3), ("doNew", 2)]);
    }

    #[test]
    fn names_follow_edits() {
        let (folder, files) = project(&[("a.go", "package a\nfunc Old() {}\n")]);
        let mut names = Names::default();
        assert_eq!(names.find(folder.path(), &files, "", 10).len(), 1);
        fs::write(folder.path().join("a.go"), "package a\nfunc First() {}\nfunc Second() {}\n").unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::open(folder.path().join("a.go")).unwrap().set_modified(later).unwrap();
        assert_eq!(names.find(folder.path(), &files, "", 10).len(), 2);
    }

    #[test]
    fn every_word_has_to_fit() {
        assert!(fits("Switch to project: api-server", &words("PROJ api")));
        assert!(!fits("Switch to project: web", &words("proj api")));
        assert!(fits("anything", &words("  ")));
    }
}
