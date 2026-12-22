//! Accepting and rejecting single changes, and taking either back.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::ops::Range;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::diff::{Hunk, hunks};
use super::git::{Base, CHANGED, Change, Kind, Repo, look};

/// How many accepts and rejects can be undone.
const MAX_STEPS: usize = 50;

/// Both sides of a changed file. `None` means there is no file on that side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    pub base: Option<Vec<u8>>,
    pub disk: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewed {
    No,
    Yes,
    /// The file changed after the user had seen it.
    Again,
}

/// What the user decided about the changes of one project.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Review {
    pub base: Base,
    decided: BTreeMap<Base, Decided>,
    steps: Vec<Step>,
    /// Viewed files that Khana itself has just written.
    #[serde(skip)]
    own: HashSet<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Decided {
    accepted: HashMap<String, Accepted>,
    /// The object id each file had when the user saw it.
    viewed: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Accepted {
    /// The base this was accepted against. With another one it means nothing.
    old: Option<String>,
    /// The base plus the accepted changes.
    #[serde(with = "content")]
    text: Option<Vec<u8>>,
    /// The new side of a file that was accepted as a whole.
    whole: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Step {
    Accept {
        base: Base,
        path: String,
        before: Option<Accepted>,
        after: Accepted,
    },
    Reject {
        path: String,
        #[serde(with = "content")]
        before: Option<Vec<u8>>,
        #[serde(with = "content")]
        after: Option<Vec<u8>>,
        #[serde(default)]
        program: bool,
    },
    Whole {
        change: Change,
        snapshot: String,
    },
}

impl Step {
    fn path(&self) -> &str {
        match self {
            Step::Accept { path, .. } | Step::Reject { path, .. } => path,
            Step::Whole { change, .. } => &change.path,
        }
    }
}

/// File content as a JSON string when it is text, or as numbers when not.
mod content {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Content {
        Text(String),
        Bytes(Vec<u8>),
    }

    pub fn serialize<S: Serializer>(value: &Option<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error> {
        let content = value.as_ref().map(|bytes| match str::from_utf8(bytes) {
            Ok(text) => Content::Text(text.to_string()),
            Err(_) => Content::Bytes(bytes.clone()),
        });
        content.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<u8>>, D::Error> {
        Ok(Option::<Content>::deserialize(deserializer)?.map(|content| match content {
            Content::Text(text) => text.into_bytes(),
            Content::Bytes(bytes) => bytes,
        }))
    }
}

impl Review {
    /// Reads a changed file. Accepted changes are part of the base.
    pub fn sides(&self, repo: &Repo, change: &Change) -> Result<Sides> {
        if change.kind != Kind::Text {
            return Ok(Sides::default());
        }
        let base = match (self.accepted(change), &change.old) {
            (Some(accepted), _) => accepted.text.clone(),
            (None, Some(id)) => Some(repo.blob(id, change.from.as_ref().unwrap_or(&change.path))?),
            (None, None) => None,
        };
        Ok(Sides { base, disk: read(&repo.root().join(&change.path))? })
    }

    /// Keeps a change. Without a hunk, the whole file.
    pub fn accept(&mut self, change: &Change, seen: &Sides, hunk: Option<&Hunk>) {
        let after = match hunk {
            Some(hunk) => {
                let disk = seen.disk.as_deref().unwrap_or_default();
                let text = accept(seen.base.as_deref().unwrap_or_default(), disk, hunk);
                let text = if text == disk { seen.disk.clone() } else { Some(text) };
                Accepted { old: change.old.clone(), text, whole: None }
            }
            None => {
                let whole = Some(change.new.clone().unwrap_or_default());
                Accepted { old: change.old.clone(), text: seen.disk.clone(), whole }
            }
        };
        let before = self.accepted(change).cloned();
        let path = change.path.clone();
        self.decided().accepted.insert(path.clone(), after.clone());
        self.push(Step::Accept { base: self.base, path, before, after });
    }

    /// Takes a change back. `seen` is what the user was looking at: if the
    /// file is different by now, nothing is written.
    pub fn reject(&mut self, repo: &Repo, change: &Change, seen: &Sides, hunk: Option<&Hunk>) -> Result<()> {
        let step = match hunk {
            Some(hunk) => {
                let file = repo.root().join(&change.path);
                look(repo.root(), &change.path)?;
                if read(&file)? != seen.disk {
                    bail!("{} {CHANGED}", change.path);
                }
                let disk = seen.disk.as_deref().unwrap_or_default();
                let after = reject(seen.base.as_deref().unwrap_or_default(), disk, hunk);
                let after = if after.is_empty() { seen.base.clone().and(Some(after)) } else { Some(after) };
                write(&file, after.as_deref(), change.program)?;
                let (path, before) = (change.path.clone(), seen.disk.clone());
                Step::Reject { path, before, after, program: change.program }
            }
            None => Step::Whole { change: change.clone(), snapshot: repo.take_back(self.base, change)? },
        };
        if self.viewed(change) == Viewed::Yes {
            self.own.insert(change.path.clone());
        }
        self.push(step);
        Ok(())
    }

    #[cfg(test)]
    fn can_restore(&self) -> bool {
        !self.steps.is_empty()
    }

    /// Undoes the last accept or reject, if it was in the file the user was offered this for.
    pub fn restore(&mut self, repo: &Repo, offered: &str) -> Result<String> {
        let Some(step) = self.steps.last().filter(|step| step.path() == offered) else {
            bail!("There is nothing to restore in {offered}")
        };
        let path = match step.clone() {
            Step::Accept { base, path, before, after } => {
                let accepted = &mut self.decided.entry(base).or_default().accepted;
                if accepted.get(&path) == Some(&after) {
                    match before {
                        Some(before) => accepted.insert(path.clone(), before),
                        None => accepted.remove(&path),
                    };
                }
                path
            }
            Step::Reject { path, before, after, program } => {
                let file = repo.root().join(&path);
                look(repo.root(), &path)?;
                let now = read(&file)?;
                let text = match (&now, &before, &after) {
                    _ if now == after => before,
                    (Some(now), Some(before), Some(after)) => restore(now, before, after),
                    _ => None,
                };
                if text.is_none() && now != after {
                    bail!("{path} has changed too much to restore this");
                }
                write(&file, text.as_deref(), program)?;
                self.own.insert(path.clone());
                path
            }
            Step::Whole { change, snapshot } => {
                repo.bring_back(&snapshot, &change)?;
                self.own.insert(change.path.clone());
                change.path
            }
        };
        self.steps.pop();
        Ok(path)
    }

    /// Snapshots of whole files live only as long as the private objects.
    pub fn forget_snapshots(&mut self) {
        self.steps.retain(|step| !matches!(step, Step::Whole { .. }));
    }

    /// Takes accepted changes out of a fresh list.
    pub fn settle(&mut self, repo: &Repo, changes: Vec<Change>) -> Vec<Change> {
        let by_path: HashMap<&str, &Change> =
            changes.iter().map(|change| (change.path.as_str(), change)).collect();
        let own = std::mem::take(&mut self.own);
        let base = self.base;
        let decided = self.decided();
        decided.accepted.retain(|path, accepted| {
            by_path.get(path.as_str()).is_some_and(|change| change.old == accepted.old)
        });
        decided.viewed.retain(|path, id| {
            let Some(change) = by_path.get(path.as_str()) else { return false };
            if own.contains(path) {
                *id = change.new.clone().unwrap_or_default();
            }
            true
        });
        let accepted = decided.accepted.clone();
        self.steps.retain(|step| match step {
            Step::Accept { base: of, path, .. } => *of != base || accepted.contains_key(path),
            _ => true,
        });
        (changes.into_iter())
            .filter_map(|mut change| {
                let Some(accepted) = accepted.get(&change.path) else { return Some(change) };
                if accepted.whole.as_deref() == Some(change.new.as_deref().unwrap_or_default()) {
                    return None;
                }
                if change.kind != Kind::Text {
                    return Some(change);
                }
                let Ok(disk) = read(&repo.root().join(&change.path)) else { return Some(change) };
                if disk == accepted.text {
                    return None;
                }
                let left =
                    hunks(accepted.text.as_deref().unwrap_or_default(), disk.as_deref().unwrap_or_default());
                change.added = left.iter().map(|hunk| hunk.new.len()).sum();
                change.removed = left.iter().map(|hunk| hunk.old.len()).sum();
                Some(change)
            })
            .collect()
    }

    pub fn viewed(&self, change: &Change) -> Viewed {
        let seen = self.decided.get(&self.base).and_then(|decided| decided.viewed.get(&change.path));
        match seen {
            None => Viewed::No,
            Some(id) if id == change.new.as_deref().unwrap_or_default() => Viewed::Yes,
            Some(_) => Viewed::Again,
        }
    }

    pub fn set_viewed(&mut self, change: &Change, viewed: bool) {
        let marks = &mut self.decided().viewed;
        if viewed {
            marks.insert(change.path.clone(), change.new.clone().unwrap_or_default());
        } else {
            marks.remove(&change.path);
        }
    }

    fn accepted(&self, change: &Change) -> Option<&Accepted> {
        let accepted = self.decided.get(&self.base)?.accepted.get(&change.path)?;
        (accepted.old == change.old).then_some(accepted)
    }

    fn decided(&mut self) -> &mut Decided {
        self.decided.entry(self.base).or_default()
    }

    fn push(&mut self, step: Step) {
        self.steps.push(step);
        if self.steps.len() > MAX_STEPS {
            self.steps.remove(0);
        }
    }
}

/// Reads a file. `None` means there is none.
pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(fs::read(path)?)),
        Ok(_) => bail!("{} is not a file any more", path.display()),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

/// Writes in place, so the file keeps its permissions. Only a new one asks whether it is a program.
pub(super) fn write(path: &Path, text: Option<&[u8]>, program: bool) -> Result<()> {
    match text {
        Some(text) => {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let mode = if program { 0o777 } else { 0o666 };
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true).mode(mode).open(path)?.write_all(text)?;
        }
        None => fs::remove_file(path)?,
    }
    Ok(())
}

/// Copies the new lines of `hunk` into the base, so it stops being a change.
pub fn accept(base: &[u8], current: &[u8], hunk: &Hunk) -> Vec<u8> {
    replace(&split(base), &hunk.old, &split(current)[hunk.new.clone()])
}

/// Puts the old lines of `hunk` back into the current text.
pub fn reject(base: &[u8], current: &[u8], hunk: &Hunk) -> Vec<u8> {
    replace(&split(current), &hunk.new, &split(base)[hunk.old.clone()])
}

/// Takes the step from `before` to `after` back out of `now`. When `now` has
/// moved on since, the step is found again by the lines around it. `None`
/// means those lines are gone or appear more than once.
pub fn restore(now: &[u8], before: &[u8], after: &[u8]) -> Option<Vec<u8>> {
    if now == after {
        return Some(before.to_vec());
    }
    let (before_lines, after_lines) = (split(before), split(after));
    let mut text = now.to_vec();
    for hunk in hunks(before, after).iter().rev() {
        let lines = split(&text);
        let place = [3, 1].into_iter().find_map(|context| find(&lines, &after_lines, hunk, context))?;
        text = replace(&lines, &place, &before_lines[hunk.old.clone()]);
    }
    Some(text)
}

/// Where the new side of `hunk` is in `lines`, if `context` lines around it
/// point to exactly one place.
fn find(lines: &[&[u8]], after: &[&[u8]], hunk: &Hunk, context: usize) -> Option<Range<usize>> {
    let start = hunk.new.start.saturating_sub(context);
    let wanted = &after[start..(hunk.new.end + context).min(after.len())];
    if wanted.is_empty() {
        return None;
    }
    let mut places = (0..lines.len()).filter(|at| lines[*at..].starts_with(wanted));
    let place = places.next()? + hunk.new.start - start;
    places.next().is_none().then_some(place..place + hunk.new.len())
}

fn split(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|byte| *byte == b'\n').collect()
}

fn replace(lines: &[&[u8]], range: &Range<usize>, with: &[&[u8]]) -> Vec<u8> {
    [&lines[..range.start], with, &lines[range.end..]].concat().concat()
}

#[cfg(test)]
mod tests {
    use super::super::git::{Base, tests::Fixture};
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    const TEXT: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
    const EDITED: &str = "ONE\ntwo\nthree\nfour\nfive\nsix\nSEVEN\n";

    struct Desk {
        fixture: Fixture,
        repo: Repo,
        review: Review,
    }

    impl Desk {
        fn new(files: &[(&str, &str)]) -> Self {
            let fixture = Fixture::with(files);
            let repo = fixture.repo();
            Desk { fixture, repo, review: Review::default() }
        }

        fn changes(&mut self) -> Vec<Change> {
            let scan = self.repo.scan(Base::Commit).unwrap();
            self.review.settle(&self.repo, scan.changes)
        }

        fn names(&mut self) -> Vec<String> {
            self.changes().into_iter().map(|change| change.path).collect()
        }

        fn open(&mut self, path: &str) -> (Change, Sides, Vec<Hunk>) {
            let change = self.changes().into_iter().find(|change| change.path == path).unwrap();
            let sides = self.review.sides(&self.repo, &change).unwrap();
            let side = |side: &Option<Vec<u8>>| side.clone().unwrap_or_default();
            let hunks = hunks(&side(&sides.base), &side(&sides.disk));
            (change, sides, hunks)
        }

        fn accept(&mut self, path: &str, hunk: usize) {
            let (change, sides, hunks) = self.open(path);
            self.review.accept(&change, &sides, hunks.get(hunk));
        }

        fn reject(&mut self, path: &str, hunk: usize) {
            let (change, sides, hunks) = self.open(path);
            self.review.reject(&self.repo, &change, &sides, hunks.get(hunk)).unwrap();
        }

        fn restore(&mut self) -> String {
            let path = self.review.steps.last().unwrap().path().to_string();
            self.review.restore(&self.repo, &path).unwrap()
        }

        fn read(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.fixture.dir.path().join(path)).ok()
        }
    }

    #[test]
    fn accepting_every_change_empties_the_list_but_not_the_file() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", EDITED);
        desk.accept("a.txt", 0);
        let left = desk.changes();
        assert_eq!((left[0].added, left[0].removed), (1, 1));
        desk.accept("a.txt", 0);
        assert!(desk.names().is_empty());
        assert_eq!(desk.read("a.txt").unwrap(), EDITED);

        assert_eq!(desk.restore(), "a.txt");
        assert_eq!(desk.open("a.txt").2.len(), 1);
        desk.restore();
        assert_eq!(desk.open("a.txt").2.len(), 2);
        assert!(!desk.review.can_restore());
    }

    #[test]
    fn an_accepted_file_comes_back_with_only_the_new_change() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", TEXT.replace("one", "ONE"));
        desk.accept("a.txt", 0);
        desk.fixture.write("a.txt", EDITED);
        let (_, _, hunks) = desk.open("a.txt");
        assert_eq!(hunks, [Hunk { old: 6..7, new: 6..7 }]);
    }

    #[test]
    fn a_commit_ends_what_was_accepted() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", TEXT.replace("one", "ONE"));
        desk.accept("a.txt", 0);
        desk.fixture.commit("Second");
        desk.fixture.write("a.txt", TEXT);
        assert_eq!(desk.open("a.txt").2.len(), 1);
        assert!(!desk.review.can_restore());
    }

    #[test]
    fn a_rejected_change_comes_back_with_restore() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", EDITED);
        desk.reject("a.txt", 1);
        assert_eq!(desk.read("a.txt").unwrap(), TEXT.replace("one", "ONE"));
        desk.restore();
        assert_eq!(desk.read("a.txt").unwrap(), EDITED);
    }

    #[test]
    fn a_reject_never_overwrites_newer_work() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", EDITED);
        let (change, sides, hunks) = desk.open("a.txt");
        desk.fixture.write("a.txt", "the agent was faster\n");
        let error = desk.review.reject(&desk.repo, &change, &sides, Some(&hunks[0])).unwrap_err();
        assert!(error.to_string().contains("changed"), "{error}");
        assert_eq!(desk.read("a.txt").unwrap(), "the agent was faster\n");
        assert!(!desk.review.can_restore());
    }

    #[test]
    fn new_and_deleted_files_can_be_taken_back() {
        let mut desk = Desk::new(&[("gone.txt", TEXT)]);
        desk.fixture.remove("gone.txt");
        desk.fixture.write("dir/new.txt", "n\n");
        desk.reject("dir/new.txt", 0);
        desk.reject("gone.txt", 0);
        assert_eq!(desk.read("dir/new.txt"), None);
        assert_eq!(desk.read("gone.txt").as_deref(), Some(TEXT));
        assert!(desk.names().is_empty());

        desk.restore();
        desk.restore();
        assert_eq!(desk.names(), ["dir/new.txt", "gone.txt"]);
        desk.accept("dir/new.txt", 0);
        desk.accept("gone.txt", 0);
        assert!(desk.names().is_empty());
        assert_eq!(desk.read("dir/new.txt").as_deref(), Some("n\n"));
    }

    #[test]
    fn binary_files_are_taken_as_a_whole() {
        let mut desk = Desk::new(&[("a.bin", "a\0b")]);
        desk.fixture.write("a.bin", "a\0c");
        desk.fixture.write("new.bin", "n\0n");
        desk.reject("a.bin", 0);
        desk.reject("new.bin", 0);
        assert_eq!((desk.read("a.bin").as_deref(), desk.read("new.bin")), (Some("a\0b"), None));
        desk.restore();
        desk.restore();
        assert_eq!(desk.read("a.bin").as_deref(), Some("a\0c"));
        assert_eq!(desk.read("new.bin").as_deref(), Some("n\0n"));
        desk.accept("a.bin", 0);
        assert_eq!(desk.names(), ["new.bin"]);
        desk.fixture.write("a.bin", "a\0d");
        assert_eq!(desk.names(), ["a.bin", "new.bin"]);
    }

    #[test]
    fn a_binary_reject_never_overwrites_newer_work() {
        let mut desk = Desk::new(&[("a.bin", "a\0b")]);
        desk.fixture.write("a.bin", "a\0c");
        let (change, sides, _) = desk.open("a.bin");
        desk.fixture.write("a.bin", "a\0newer");
        assert!(desk.review.reject(&desk.repo, &change, &sides, None).is_err());
        assert_eq!(desk.read("a.bin").as_deref(), Some("a\0newer"));
    }

    #[test]
    fn a_rename_is_taken_back_as_a_whole() {
        let mut desk = Desk::new(&[("old.txt", TEXT)]);
        let dir = desk.fixture.dir.path().to_path_buf();
        fs::rename(dir.join("old.txt"), dir.join("new.txt")).unwrap();
        desk.reject("new.txt", 0);
        assert_eq!((desk.read("old.txt").as_deref(), desk.read("new.txt")), (Some(TEXT), None));
        desk.restore();
        assert_eq!((desk.read("old.txt"), desk.read("new.txt").as_deref()), (None, Some(TEXT)));
        desk.accept("new.txt", 0);
        assert!(desk.names().is_empty());
    }

    #[test]
    fn a_link_is_replaced_and_its_target_is_left_alone() {
        let mut desk = Desk::new(&[("a.txt", TEXT), ("target.txt", "t\n")]);
        let dir = desk.fixture.dir.path().to_path_buf();
        fs::remove_file(dir.join("a.txt")).unwrap();
        std::os::unix::fs::symlink("target.txt", dir.join("a.txt")).unwrap();
        desk.reject("a.txt", 0);
        assert_eq!(desk.read("a.txt").as_deref(), Some(TEXT));
        assert_eq!(desk.read("target.txt").as_deref(), Some("t\n"));
        assert!(!dir.join("a.txt").is_symlink());
    }

    #[test]
    fn a_viewed_file_says_when_it_changed_again() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", EDITED);
        let change = desk.changes().remove(0);
        assert_eq!(desk.review.viewed(&change), Viewed::No);
        desk.review.set_viewed(&change, true);
        assert_eq!(desk.review.viewed(&change), Viewed::Yes);
        desk.fixture.write("a.txt", "again\n");
        let change = desk.changes().remove(0);
        assert_eq!(desk.review.viewed(&change), Viewed::Again);
        desk.review.set_viewed(&change, false);
        assert_eq!(desk.review.viewed(&change), Viewed::No);
    }

    #[test]
    fn the_users_own_reject_keeps_the_viewed_mark() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", EDITED);
        let change = desk.changes().remove(0);
        desk.review.set_viewed(&change, true);
        desk.reject("a.txt", 0);
        let change = desk.changes().remove(0);
        assert_eq!(desk.review.viewed(&change), Viewed::Yes);
    }

    #[test]
    fn decisions_survive_a_restart() {
        let mut desk = Desk::new(&[("a.txt", TEXT)]);
        desk.fixture.write("a.txt", [EDITED.as_bytes(), b"\xff\n"].concat());
        desk.accept("a.txt", 0);
        desk.reject("a.txt", 0);
        let saved = serde_json::to_string(&desk.review).unwrap();
        desk.review = serde_json::from_str(&saved).unwrap();
        desk.restore();
        assert_eq!(desk.open("a.txt").2.len(), 1);
        assert!(fs::read(desk.fixture.dir.path().join("a.txt")).unwrap().ends_with(b"SEVEN\n\xff\n"));
    }

    const BASE: &[u8] = b"one\ntwo\nthree\nfour\nfive\n";
    const NOW: &[u8] = b"one\nTWO\nthree\nfour\nFIVE\nsix\n";

    #[test]
    fn an_accepted_change_leaves_the_others() {
        let found = hunks(BASE, NOW);
        let base = accept(BASE, NOW, &found[0]);
        assert_eq!(base, b"one\nTWO\nthree\nfour\nfive\n");
        assert_eq!(hunks(&base, NOW).len(), 1);
    }

    #[test]
    fn a_rejected_change_brings_the_old_lines_back() {
        let found = hunks(BASE, NOW);
        assert_eq!(reject(BASE, NOW, &found[1]), b"one\nTWO\nthree\nfour\nfive\n");
        assert_eq!(reject(BASE, NOW, &found[0]), b"one\ntwo\nthree\nfour\nFIVE\nsix\n");
    }

    #[test]
    fn rejecting_every_change_gives_the_base_back_byte_for_byte() {
        let (base, mut now) = (b"a\r\nb\xff\nlast".to_vec(), b"x\r\na\r\nB\nlast\n".to_vec());
        while let Some(hunk) = hunks(&base, &now).first().cloned() {
            now = reject(&base, &now, &hunk);
        }
        assert_eq!(now, base);
    }

    #[test]
    fn restore_undoes_a_step_exactly() {
        let after = reject(BASE, NOW, &hunks(BASE, NOW)[0]);
        assert_eq!(restore(&after, NOW, &after).as_deref(), Some(NOW));
    }

    #[test]
    fn restore_keeps_edits_made_since() {
        let after = reject(BASE, NOW, &hunks(BASE, NOW)[0]);
        let mut moved = b"// new first line\n".to_vec();
        moved.extend_from_slice(&after);
        assert_eq!(
            restore(&moved, NOW, &after).as_deref(),
            Some(&b"// new first line\none\nTWO\nthree\nfour\nFIVE\nsix\n"[..])
        );
    }

    #[test]
    fn restore_refuses_when_the_lines_are_gone() {
        let after = reject(BASE, NOW, &hunks(BASE, NOW)[0]);
        assert_eq!(restore(b"something else\n", NOW, &after), None);
    }

    #[test]
    fn restore_refuses_when_the_place_is_not_clear() {
        let before = b"x\nnew\ny\n";
        let after = b"x\ny\n";
        assert_eq!(restore(b"x\ny\nx\ny\n", before, after), None);
    }

    /// Everything on disk below a folder, with `*` after the name of a program.
    fn all(folder: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(folder).unwrap().flatten().filter(|it| it.file_name() != ".git") {
            let name = entry.file_name().into_string().unwrap();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                found.extend(
                    all(&entry.path()).into_iter().map(|(path, text)| (format!("{name}/{path}"), text)),
                );
            } else {
                let star = if meta.permissions().mode() & 0o100 != 0 && meta.is_file() { "*" } else { "" };
                let text = String::from_utf8_lossy(&fs::read(entry.path()).unwrap_or_default()).into_owned();
                found.insert(name + star, text);
            }
        }
        found
    }

    /// Rejects the first hunk, or the whole file when it has none.
    fn try_reject(desk: &mut Desk, path: &str) -> Result<()> {
        let (change, sides, hunks) = desk.open(path);
        desk.review.reject(&desk.repo, &change, &sides, hunks.first())
    }

    #[test]
    fn rejecting_a_whole_file_never_clears_the_way() {
        let refused = |desk: &mut Desk, path: &str| {
            let before = all(desk.fixture.dir.path());
            assert!(try_reject(desk, path).is_err(), "{path}");
            assert_eq!(all(desk.fixture.dir.path()), before, "{path}");
        };
        // A database that git has let go of, but that is still in use.
        let mut desk = Desk::new(&[("dev.db", "v1\0")]);
        desk.fixture.git(&["rm", "-q", "--cached", "dev.db"]);
        desk.fixture.write(".gitignore", "dev.db\n");
        desk.fixture.write("dev.db", "v2 with my data\0");
        refused(&mut desk, "dev.db");
        // The old name is taken by a file that git ignores.
        let mut desk = Desk::new(&[(".env", TEXT)]);
        desk.fixture.git(&["mv", ".env", ".env.example"]);
        desk.fixture.write(".gitignore", ".env\n");
        desk.fixture.write(".env", "KEY=secret\n");
        refused(&mut desk, ".env.example");
        // The file has become a folder with new files.
        let mut desk = Desk::new(&[("deploy", TEXT), (".gitignore", ".env\n")]);
        desk.fixture.remove("deploy");
        desk.fixture.write("deploy/main.sh", TEXT);
        desk.fixture.write("deploy/.env", "KEY=secret\n");
        refused(&mut desk, "deploy/main.sh");
        // The folder has become a new file.
        let mut desk = Desk::new(&[("conf/b.bin", "x\0y")]);
        fs::remove_dir_all(desk.fixture.dir.path().join("conf")).unwrap();
        desk.fixture.write("conf", "all new work\n");
        refused(&mut desk, "conf/b.bin");
    }

    #[test]
    fn a_folder_that_is_a_link_now_is_not_followed() {
        let mut desk = Desk::new(&[("conf/a.txt", TEXT)]);
        let away = tempfile::tempdir().unwrap();
        fs::write(away.path().join("a.txt"), "someone else's\n").unwrap();
        fs::remove_dir_all(desk.fixture.dir.path().join("conf")).unwrap();
        std::os::unix::fs::symlink(away.path(), desk.fixture.dir.path().join("conf")).unwrap();
        assert!(try_reject(&mut desk, "conf/a.txt").is_err());
        assert_eq!(fs::read_to_string(away.path().join("a.txt")).unwrap(), "someone else's\n");
    }

    #[test]
    fn a_name_that_changed_only_its_case_loses_nothing() {
        let long = "0123456789\n".repeat(200) + "\0";
        let mut desk = Desk::new(&[("Logo.png", &long)]);
        desk.fixture.git(&["mv", "Logo.png", "logo.png"]);
        desk.fixture.write("logo.png", long.clone() + "my work");
        let mine = all(desk.fixture.dir.path());
        // Where both names are one file, git itself has to change the name.
        match try_reject(&mut desk, "logo.png") {
            Ok(()) => assert_eq!(desk.restore(), "logo.png"),
            Err(error) => assert!(error.to_string().contains("Logo.png"), "{error}"),
        }
        assert_eq!(all(desk.fixture.dir.path()), mine);
    }

    #[test]
    fn a_program_stays_a_program() {
        let mut desk = Desk::new(&[("run.sh", TEXT)]);
        let program = |desk: &Desk, path: &str| {
            fs::set_permissions(desk.fixture.dir.path().join(path), fs::Permissions::from_mode(0o755))
                .unwrap()
        };
        program(&desk, "run.sh");
        desk.fixture.commit("Mode");
        desk.fixture.remove("run.sh");
        desk.reject("run.sh", 0);
        assert!(all(desk.fixture.dir.path()).contains_key("run.sh*"));
        desk.fixture.write("new.sh", TEXT);
        program(&desk, "new.sh");
        desk.reject("new.sh", 0);
        assert!(!desk.fixture.dir.path().join("new.sh").exists());
        desk.restore();
        assert!(all(desk.fixture.dir.path()).contains_key("new.sh*"));
    }

    /// `git-lfs` keeps a short text in the repository and the real content somewhere else.
    /// Where it is installed, as on GitHub's computers, it takes the place of the scripts here.
    #[test]
    fn a_file_that_git_lfs_keeps_gets_its_content_back() {
        let store = tempfile::tempdir().unwrap();
        let at = store.path().display();
        let clean = format!("t={at}/in; cat > $t; h=$(git hash-object $t); cp $t {at}/$h; echo oid $h");
        let smudge =
            format!("read a h; if [ -n \"$GIT_LFS_SKIP_SMUDGE\" ]; then echo oid $h; else cat {at}/$h; fi");
        fs::write(store.path().join("clean.sh"), clean).unwrap();
        fs::write(store.path().join("smudge.sh"), smudge).unwrap();
        let mut desk = Desk::new(&[(".gitattributes", "*.png filter=lfs -text\n*.csv filter=lfs -text\n")]);
        for name in ["clean", "smudge"] {
            desk.fixture.git(&["config", &format!("filter.lfs.{name}"), &format!("sh {at}/{name}.sh")]);
        }
        desk.fixture.git(&["config", "filter.lfs.required", "true"]);
        let texts =
            [("logo.png", "real \0 one", "real \0 two"), ("data.csv", "a,b\n1,2\n", "a,b\n1,2\n3,4\n")];
        texts.iter().for_each(|it| desk.fixture.write(it.0, it.1));
        desk.fixture.commit("Assets");
        desk.repo = desk.fixture.repo();
        for (path, old, new) in texts {
            desk.fixture.write(path, new);
            desk.reject(path, 0);
            assert_eq!(desk.read(path).as_deref(), Some(old));
            desk.restore();
            assert_eq!(desk.read(path).as_deref(), Some(new));
        }
    }

    #[test]
    fn a_restore_for_one_file_leaves_the_others_alone() {
        let mut desk = Desk::new(&[("a.txt", TEXT), ("b.txt", TEXT)]);
        desk.fixture.write("a.txt", EDITED);
        desk.fixture.write("b.txt", EDITED);
        desk.reject("a.txt", 0);
        desk.accept("b.txt", 0);
        // With the commit, what was accepted in `b.txt` is no longer a step.
        desk.fixture.commit("The agent commits");
        desk.changes();
        let before = all(desk.fixture.dir.path());
        assert!(desk.review.restore(&desk.repo, "b.txt").is_err());
        assert_eq!(all(desk.fixture.dir.path()), before);
        assert!(desk.review.restore(&desk.repo, "a.txt").is_ok());
    }
}
