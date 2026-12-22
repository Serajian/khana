//! Says when a file of a project changes, without the noise of builds.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::Result;
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A file changed. The path is relative to the project.
    File(String),
    /// The branch, the index or a commit changed.
    Git,
}

pub struct Watch {
    watcher: RecommendedWatcher,
    root: PathBuf,
    ignored: Arc<RwLock<HashSet<PathBuf>>>,
    folders: HashSet<PathBuf>,
}

impl Watch {
    /// `root` has to be a real path without symbolic links.
    pub fn start(
        root: &Path,
        git_dirs: &[&Path],
        ignored: &[String],
        events: async_channel::Sender<Event>,
    ) -> Result<Watch> {
        let ignored = Arc::new(RwLock::new(paths(root, ignored)));
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let handler = {
            let (root, ignored) = (root.to_path_buf(), ignored.clone());
            let git_dirs: Vec<PathBuf> = git_dirs.iter().map(|dir| dir.to_path_buf()).collect();
            move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                let ignored = ignored.read().unwrap_or_else(|error| error.into_inner());
                for path in &event.paths {
                    if let Some(event) = classify(path, &root, &git_dirs, &ignored) {
                        let _ = events.try_send(event);
                    }
                }
            }
        };
        let watcher = RecommendedWatcher::new(handler, config)?;
        let mut watch = Watch { watcher, root: root.to_path_buf(), ignored, folders: HashSet::new() };
        if cfg!(target_os = "macos") {
            watch.watcher.watch(root, RecursiveMode::Recursive)?;
        } else {
            watch.watch_folders();
        }
        let unique: HashSet<&&Path> = git_dirs.iter().collect();
        for dir in unique {
            if cfg!(target_os = "macos") && dir.starts_with(root) {
                continue;
            }
            watch.watcher.watch(dir, RecursiveMode::NonRecursive)?;
            let refs = dir.join("refs");
            if refs.exists() {
                watch.watcher.watch(&refs, RecursiveMode::Recursive)?;
            }
        }
        Ok(watch)
    }

    /// Takes the ignored folders of a new scan. `true` means a new folder is
    /// watched only from now on, so one more scan is needed.
    pub fn update(&mut self, ignored: &[String]) -> bool {
        *self.ignored.write().unwrap_or_else(|error| error.into_inner()) = paths(&self.root, ignored);
        cfg!(target_os = "linux") && self.watch_folders()
    }

    /// Linux watches single folders. Going through them here keeps the big
    /// ignored ones, like `node_modules`, out of its limited list.
    fn watch_folders(&mut self) -> bool {
        let ignored = self.ignored.read().unwrap_or_else(|error| error.into_inner()).clone();
        let mut found = HashSet::new();
        let mut waiting = vec![self.root.clone()];
        while let Some(folder) = waiting.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if is_folder && entry.file_name() != ".git" && !ignored.contains(&path) {
                    waiting.push(path);
                }
            }
            found.insert(folder);
        }
        let new: Vec<PathBuf> = found.difference(&self.folders).cloned().collect();
        for folder in &new {
            if let Err(error) = self.watcher.watch(folder, RecursiveMode::NonRecursive) {
                eprintln!("khana: {} is not watched: {error}", folder.display());
            }
        }
        // Watches of deleted folders end on their own.
        self.folders = found;
        !new.is_empty()
    }
}

fn paths(root: &Path, ignored: &[String]) -> HashSet<PathBuf> {
    ignored.iter().map(|path| root.join(path.trim_end_matches('/'))).collect()
}

fn classify(path: &Path, root: &Path, git_dirs: &[PathBuf], ignored: &HashSet<PathBuf>) -> Option<Event> {
    for dir in git_dirs {
        if let Ok(inside) = path.strip_prefix(dir) {
            let name = inside.to_string_lossy();
            let matters = ["HEAD", "index", "packed-refs", "MERGE_HEAD"].contains(&name.as_ref())
                || (name.starts_with("refs/") && !name.ends_with(".lock"));
            return matters.then_some(Event::Git);
        }
    }
    let inside = path.strip_prefix(root).ok()?;
    let hidden = inside.components().any(|part| part.as_os_str() == ".git")
        || path.ancestors().take_while(|folder| *folder != root).any(|folder| ignored.contains(folder));
    if hidden || inside.as_os_str().is_empty() {
        return None;
    }
    Some(Event::File(inside.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::super::git::{Base, tests::Fixture};
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    struct Desk {
        fixture: Fixture,
        watch: Watch,
        events: async_channel::Receiver<Event>,
        _root: PathBuf,
    }

    impl Desk {
        fn new() -> Desk {
            let fixture = Fixture::with(&[(".gitignore", "target/\n*.log\n"), ("src/a.txt", "a\n")]);
            fixture.write("target/x.o", "x");
            let root = fixture.dir.path().canonicalize().unwrap();
            let git = root.join(".git");
            let ignored = fixture.repo().scan(Base::Commit).unwrap().ignored;
            let (sender, events) = async_channel::unbounded();
            let watch = Watch::start(&root, &[&git, &git], &ignored, sender).unwrap();
            let desk = Desk { fixture, watch, events, _root: root };
            // The system may still deliver what happened before the start.
            while desk.next(Duration::from_millis(700)).is_some() {}
            desk
        }

        fn next(&self, limit: Duration) -> Option<Event> {
            let end = Instant::now() + limit;
            while Instant::now() < end {
                if let Ok(event) = self.events.try_recv() {
                    return Some(event);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        }

        fn wait_for(&self, wanted: Event) {
            let end = Instant::now() + Duration::from_secs(10);
            let mut seen = Vec::new();
            while Instant::now() < end {
                match self.next(Duration::from_millis(200)) {
                    Some(event) if event == wanted => return,
                    Some(event) => seen.push(event),
                    None => {}
                }
            }
            panic!("no {wanted:?}, only {seen:?}");
        }
    }

    #[test]
    fn edits_new_files_and_deletes_are_reported() {
        let desk = Desk::new();
        desk.fixture.write("src/a.txt", "b\n");
        desk.wait_for(Event::File("src/a.txt".into()));
        desk.fixture.write("src/b.txt", "b\n");
        desk.wait_for(Event::File("src/b.txt".into()));
        desk.fixture.remove("src/b.txt");
        desk.wait_for(Event::File("src/b.txt".into()));
    }

    #[test]
    fn builds_are_quiet() {
        let desk = Desk::new();
        for n in 0..50 {
            desk.fixture.write(&format!("target/{n}.o"), "x");
        }
        desk.fixture.write(".git/objects/aa/bb", "x");
        assert_eq!(desk.next(Duration::from_millis(1500)), None);
    }

    #[test]
    fn a_commit_is_a_git_event() {
        let desk = Desk::new();
        desk.fixture.write("src/a.txt", "b\n");
        desk.fixture.commit("Second");
        desk.wait_for(Event::Git);
    }

    #[test]
    fn a_new_folder_is_watched_after_the_next_scan() {
        let mut desk = Desk::new();
        fs::create_dir_all(desk.fixture.dir.path().join("new/deep")).unwrap();
        desk.wait_for(Event::File("new".into()));
        desk.watch.update(&["target/".into()]);
        while desk.next(Duration::from_millis(500)).is_some() {}
        desk.fixture.write("new/deep/c.txt", "c\n");
        desk.wait_for(Event::File("new/deep/c.txt".into()));
    }
}
