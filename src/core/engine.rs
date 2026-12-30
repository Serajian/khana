//! One open project: its repository, the review and what is on disk.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

use super::document::Document;
use super::git::{Base, CHANGED, Change, Kind, Repo, Scan, look};
use super::review::{Review, Sides, Viewed, read, write};
use super::store;

/// A folder without git is listed up to this many files.
const MAX_FILES: usize = 20_000;

pub struct Engine {
    root: PathBuf,
    repo: Option<Repo>,
    review: Mutex<Review>,
    file: PathBuf,
}

/// The state of a project after a look at the disk.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub scan: Scan,
    pub base: Base,
    /// Files the user has seen, and those that changed after that.
    pub viewed: HashMap<String, Viewed>,
    /// When each changed file was written last. A deleted file has no time.
    pub times: HashMap<String, SystemTime>,
}

impl Engine {
    /// `root` has to be a real path. A folder without git opens too, without changes.
    pub fn open(root: &Path, data: &Path) -> Result<Engine> {
        let folder = store::project_folder(data, root);
        let repo = Repo::open(root, &folder)?;
        let file = folder.join("review.json");
        let mut review: Review = store::load(&file);
        if repo.as_ref().is_some_and(|repo| !repo.has_snapshots()) {
            review.forget_snapshots();
        }
        Ok(Engine { root: root.to_path_buf(), repo, review: Mutex::new(review), file })
    }

    pub fn repo(&self) -> Option<&Repo> {
        self.repo.as_ref()
    }

    /// Takes a while: call it in the background.
    pub fn list(&self) -> Result<Listing> {
        let Some(repo) = &self.repo else {
            let (files, ignored) = walk(&self.root);
            return Ok(Listing { scan: Scan { files, ignored, ..Default::default() }, ..Default::default() });
        };
        let base = self.lock().base;
        let mut scan = repo.scan(base)?;
        let mut review = self.lock();
        let changes = std::mem::take(&mut scan.changes);
        scan.changes = review.settle(repo, changes);
        let viewed = scan.changes.iter().map(|change| (change.path.clone(), review.viewed(change)));
        let viewed = viewed.filter(|it| it.1 != Viewed::No).collect();
        let time = |change: &Change| {
            let time =
                fs::symlink_metadata(self.root.join(&change.path)).and_then(|meta| meta.modified()).ok()?;
            Some((change.path.clone(), time))
        };
        let times = scan.changes.iter().filter_map(time).collect();
        Ok(Listing { base, viewed, times, scan })
    }

    /// Changes the review and remembers it on disk.
    pub fn review<T>(&self, act: impl FnOnce(&Repo, &mut Review) -> Result<T>) -> Result<T> {
        let Some(repo) = &self.repo else { bail!("This folder is not a git repository") };
        let mut review = self.lock();
        let result = act(repo, &mut review);
        store::save(&self.file, &*review)?;
        result
    }

    pub fn document(&self, path: &str, change: Option<&Change>) -> Result<Document> {
        let sides = match (change, &self.repo) {
            (Some(change), Some(repo)) => self.lock().sides(repo, change)?,
            _ => {
                let file = self.root.join(path);
                // A link or a submodule has no text of its own.
                let is_file = fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file());
                Sides { base: None, disk: if is_file { read(&file)? } else { None } }
            }
        };
        Ok(Document::new(path, change.cloned(), sides))
    }

    /// A changed file of a commit or a pull request. Both sides come from git, not from the disk.
    pub fn past(&self, change: &Change) -> Result<Document> {
        let Some(repo) = self.repo.as_ref().filter(|_| change.kind == Kind::Text) else {
            return Ok(Document::new(&change.path, Some(change.clone()), Sides::default()));
        };
        let read = |id: &Option<String>, path: &str| id.as_ref().map(|id| repo.blob(id, path)).transpose();
        let base = read(&change.old, change.from.as_ref().unwrap_or(&change.path))?;
        let sides = Sides { base, disk: read(&change.new, &change.path)? };
        Ok(Document::new(&change.path, Some(change.clone()), sides))
    }

    /// Writes an edit, unless the file is no longer what the user started from.
    pub fn save(&self, path: &str, before: &[u8], text: &str) -> Result<()> {
        let file = self.root.join(path);
        look(&self.root, path)?;
        if read(&file)?.as_deref() != Some(before) {
            bail!("{path} {CHANGED}");
        }
        write(&file, Some(text.as_bytes()), false).with_context(|| format!("{path} could not be saved"))
    }

    fn lock(&self) -> MutexGuard<'_, Review> {
        self.review.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// Writes a file that is in no project. `before` is what Khana has written there. Without it the user has
/// just picked the place.
pub fn save_alone(file: &Path, before: Option<&str>, text: &str) -> Result<()> {
    if before.is_some_and(|before| fs::read(file).ok().as_deref() != Some(before.as_bytes())) {
        bail!("{} {CHANGED}", file.display());
    }
    write(file, Some(text.as_bytes()), false)
        .with_context(|| format!("{} could not be saved.", file.display()))
}

/// The files of a folder without git, and the folders left out.
fn walk(root: &Path) -> (Vec<String>, Vec<String>) {
    let (mut files, mut ignored) = (Vec::new(), Vec::new());
    let mut waiting = vec![String::new()];
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let path = format!("{folder}{name}");
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                files.push(path);
            } else if name.starts_with('.') || ["node_modules", "target"].contains(&name.as_str()) {
                ignored.push(path);
            } else {
                waiting.push(path + "/");
            }
        }
        if files.len() >= MAX_FILES {
            break;
        }
    }
    files.sort_unstable();
    (files, ignored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::document::Body;
    use crate::core::git::tests::Fixture;

    fn open(fixture: &Fixture) -> Engine {
        Engine::open(&fixture.dir.path().canonicalize().unwrap(), fixture.private.path()).unwrap()
    }

    fn paths(listing: &Listing) -> Vec<&str> {
        listing.scan.changes.iter().map(|change| change.path.as_str()).collect()
    }

    #[test]
    fn decisions_are_there_after_opening_the_project_again() {
        let fixture = Fixture::with(&[("a.go", "one\n"), ("b.go", "one\n")]);
        fixture.write("a.go", "two\n");
        fixture.write("b.go", "two\n");
        let engine = open(&fixture);
        let listing = engine.list().unwrap();
        assert_eq!(paths(&listing), ["a.go", "b.go"]);
        let (a, b) = (&listing.scan.changes[0], &listing.scan.changes[1]);
        engine
            .review(|repo, review| {
                let seen = review.sides(repo, a)?;
                review.accept(a, &seen, None);
                review.set_viewed(b, true);
                Ok(())
            })
            .unwrap();
        drop(engine);
        let listing = open(&fixture).list().unwrap();
        assert_eq!(paths(&listing), ["b.go"]);
        assert_eq!(listing.viewed.get("b.go"), Some(&Viewed::Yes));
        assert_eq!(listing.scan.pending, 2);
    }

    #[test]
    fn a_changed_file_is_read_against_its_base_and_any_other_file_as_it_is() {
        let fixture = Fixture::with(&[("a.go", "one\n"), ("b.go", "same\n")]);
        fixture.write("a.go", "two\n");
        let engine = open(&fixture);
        let listing = engine.list().unwrap();
        let changed = engine.document("a.go", listing.scan.changes.first()).unwrap();
        assert_eq!((changed.hunks.len(), changed.old.line(0), changed.new.line(0)), (1, "one", "two"));
        let plain = engine.document("b.go", None).unwrap();
        assert_eq!((plain.hunks.len(), plain.new.line(0)), (0, "same"));
        assert_eq!(engine.document("no.go", None).unwrap().body, Body::Missing);
    }

    #[test]
    fn a_folder_without_git_still_opens() {
        let folder = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("node_modules/x")).unwrap();
        fs::create_dir_all(folder.path().join("src")).unwrap();
        fs::write(folder.path().join("node_modules/x/y.js"), "").unwrap();
        fs::write(folder.path().join("src/a.js"), "let a\n").unwrap();
        fs::write(folder.path().join("b.md"), "# b\n").unwrap();
        let engine = Engine::open(folder.path(), data.path()).unwrap();
        assert!(engine.repo().is_none());
        assert_eq!(engine.list().unwrap().scan.files, ["b.md", "src/a.js"]);
        assert_eq!(engine.document("src/a.js", None).unwrap().new.line(0), "let a");
        assert!(engine.review(|_, _| Ok(())).is_err());
    }

    #[test]
    fn saving_does_not_overwrite_what_an_agent_wrote_in_the_meantime() {
        let fixture = Fixture::with(&[("a.go", "one\n")]);
        let engine = open(&fixture);
        engine.save("a.go", b"one\n", "mine\n").unwrap();
        fixture.write("a.go", "agent\n");
        let error = engine.save("a.go", b"mine\n", "mine again\n").unwrap_err();
        assert!(error.to_string().contains("changed in the meantime"), "{error}");
        assert_eq!(fs::read_to_string(fixture.dir.path().join("a.go")).unwrap(), "agent\n");
    }
}
