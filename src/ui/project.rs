//! One open project: what the window knows about it and what happens to it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use gpui::{AnyWindowHandle, Context, Entity, Focusable, SharedString, Task, Window, prelude::*};
use serde::{Deserialize, Serialize};

use super::Khana;
use super::code::{View, Want};
use super::editor::{Editor, EditorEvent};
use super::history::History;
use super::pulls::{Pulls, Reading};
use super::terminal::Terminal;
use crate::core::document::Document;
use crate::core::engine::{Engine, Listing};
use crate::core::git::{Base, Change, Repo, Status};
use crate::core::processes::agent_in;
use crate::core::review::{Review, Viewed};
use crate::core::search::Names;
use crate::core::tree::{self, Node, flat, folders};
use crate::core::watch::{Event, Watch};

/// Wait this long for more file events before looking at the disk.
const SETTLE: Duration = Duration::from_millis(120);
/// Events for a file Khana has just written itself are not an agent's work.
const OWN_WRITE: Duration = Duration::from_millis(1500);
/// How long the user has to stop writing before the edit is saved.
const PAUSE: Duration = Duration::from_millis(500);

/// The part of a project that comes back after a restart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shown {
    pub tabs: Vec<Tab>,
    pub file: Option<String>,
    pub expanded: HashSet<String>,
    pub marks: Vec<Bookmark>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    pub path: String,
    /// Counted from zero.
    pub line: usize,
    /// What the line says, to find it again after edits above it.
    pub text: String,
}

/// An open file and where the user was in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tab {
    pub path: String,
    pub hunk: usize,
    pub row: usize,
    pub above: f32,
    /// `false` until the file has been on screen.
    pub seen: bool,
}

pub struct Project {
    pub root: PathBuf,
    pub engine: Option<Arc<Engine>>,
    /// Why the project could not be read.
    pub error: Option<SharedString>,
    pub listing: Listing,
    pub ready: bool,
    pub shown: Shown,
    pub nodes: Vec<Node>,
    /// The changed files as a tree.
    changed: Vec<Node>,
    /// The folders of that tree whose files are hidden. They are open again after a restart and when
    /// all their changes are gone, so that no new change stays out of sight.
    closed: HashSet<String>,
    /// The row of either tree that the arrow keys move.
    pub focus: String,
    pub document: Option<Arc<Document>>,
    want: Option<Want>,
    /// Open this file at its newest change once it is read.
    following: Option<String>,
    /// The last accept (`true`) or reject, to offer its way back.
    pub last: Option<(String, bool)>,
    pub message: Entity<Editor>,
    /// The names in its files, for searching.
    pub names: Arc<Mutex<Names>>,
    pub terminal: Option<Entity<Terminal>>,
    pub history: Option<History>,
    pub reading_history: Option<Task<()>>,
    pub pulls: Pulls,
    /// The pull request in front of the files.
    pub pull: Option<Reading>,
    pub busy: bool,
    pub agent: Option<&'static str>,
    /// Who was working here when a file changed.
    pub authors: HashMap<String, &'static str>,
    pub last_edit: Option<Instant>,
    /// Files changed and have not been quiet for long enough yet.
    pub working: bool,
    own: HashMap<String, Instant>,
    watch: Arc<Mutex<Option<Watch>>>,
    scanning: bool,
    again: bool,
    loading: Option<Task<()>>,
    /// The user wants to write in the file that is being read, in this window.
    edit_in: Option<AnyWindowHandle>,
    _live: Option<Task<()>>,
    _message: gpui::Subscription,
}

impl Project {
    pub fn change(&self, path: &str) -> Option<&Change> {
        self.listing.scan.changes.iter().find(|change| change.path == path)
    }

    pub fn viewed(&self, path: &str) -> Viewed {
        self.listing.viewed.get(path).copied().unwrap_or(Viewed::No)
    }

    /// The document of the file in front, once it is read.
    pub fn open_document(&self) -> Option<&Arc<Document>> {
        self.document.as_ref().filter(|it| self.shown.file.as_ref() == Some(&it.path))
    }

    /// What is on screen: a file of a pull request, or the file in front.
    pub fn front_document(&self) -> Option<&Arc<Document>> {
        match &self.pull {
            Some(reading) => reading.document.as_ref(),
            None => self.open_document(),
        }
    }

    pub fn has_git(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| engine.repo().is_some())
    }

    /// All changes in the order of the list, also those in closed folders.
    pub fn changes(&self, sort: Sort) -> Vec<&Change> {
        let mut changes: Vec<&Change> = self.listing.scan.changes.iter().collect();
        if sort == Sort::Time {
            let time = |change: &Change| {
                self.listing.times.get(&change.path).copied().unwrap_or(SystemTime::UNIX_EPOCH)
            };
            changes.sort_by_key(|change| std::cmp::Reverse(time(change)));
        }
        changes
    }

    /// The rows of the list of changes.
    pub fn rows(&self, sort: Sort) -> Cow<'_, [Node]> {
        if sort == Sort::Folder {
            return Cow::Borrowed(&self.changed);
        }
        let row = |change: &Change| Node {
            path: change.path.clone(),
            from: change.path.rfind('/').map_or(0, |slash| slash + 1),
            depth: 0,
            open: None,
            status: Some(change.status),
            changed: false,
        };
        self.changes(sort).into_iter().map(row).collect()
    }

    /// The row the keys are at: a folder, or else the file in front.
    pub fn row_in_front(&self, rows: &[Node]) -> Option<usize> {
        let at = |path: &String| rows.iter().position(|row| &row.path == path);
        at(&self.focus).or_else(|| at(self.shown.file.as_ref()?))
    }

    /// How many changed files of a folder are viewed, and how many there are.
    pub fn seen_in(&self, folder: &str) -> (usize, usize) {
        let inside = |path: &str| path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'));
        let changes = self.listing.scan.changes.iter().filter(|change| inside(&change.path));
        changes.fold((0, 0), |(seen, all), change| {
            (seen + usize::from(self.viewed(&change.path) == Viewed::Yes), all + 1)
        })
    }

    pub fn grow_tree(&mut self) {
        self.nodes = flat(&self.listing.scan.files, &self.listing.scan.changes, &self.shown.expanded);
        self.changed = tree::changed(&self.listing.scan.changes, &self.closed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Folder,
    Time,
}

impl Khana {
    pub fn current(&self) -> Option<&Project> {
        self.projects.get(self.workspace.open.as_ref()?)
    }

    pub fn current_mut(&mut self) -> Option<&mut Project> {
        self.projects.get_mut(self.workspace.open.as_ref()?)
    }

    pub fn is_open(&self, root: &Path) -> bool {
        self.workspace.open.as_deref() == Some(root)
    }

    pub fn add_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        // File events carry real paths, so the project has to have one too.
        let root = match path.canonicalize() {
            Ok(root) if root.is_dir() => root,
            _ => return self.fail(format!("{} is not a folder", path.display()), cx),
        };
        self.finish_edit(cx);
        self.leave(cx);
        if !self.projects.contains_key(&root) {
            self.start_project(root.clone(), Shown::default(), window, cx);
        }
        self.workspace.add(root);
        self.arrive(cx);
    }

    pub fn start_project(
        &mut self,
        root: PathBuf,
        shown: Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = cx.new(|cx| Editor::field("Commit message", window, cx));
        let _message = cx.subscribe_in(&message, window, |this, _, event, window, cx| match event {
            EditorEvent::Enter => this.commit(cx),
            EditorEvent::Escape => window.focus(&this.focus, cx),
            EditorEvent::Tab { back: false } => window.focus_next(cx),
            EditorEvent::Tab { back: true } => window.focus_prev(cx),
            _ => cx.notify(),
        });
        let project = Project {
            root: root.clone(),
            engine: None,
            error: None,
            listing: Listing::default(),
            ready: false,
            focus: shown.file.clone().unwrap_or_default(),
            shown,
            nodes: Vec::new(),
            changed: Vec::new(),
            closed: HashSet::new(),
            document: None,
            want: None,
            following: None,
            last: None,
            message,
            names: Arc::default(),
            terminal: None,
            history: None,
            reading_history: None,
            pulls: Pulls::default(),
            pull: None,
            busy: false,
            agent: None,
            authors: HashMap::new(),
            last_edit: None,
            working: false,
            own: HashMap::new(),
            watch: Arc::default(),
            scanning: false,
            again: false,
            loading: None,
            edit_in: None,
            _live: None,
            _message,
        };
        self.projects.insert(root.clone(), project);
        let data = self.data.clone();
        let open = cx.background_spawn({
            let root = root.clone();
            async move { Engine::open(&root, &data) }
        });
        cx.spawn(async move |this, cx| {
            let engine = open.await;
            this.update(cx, |this, cx| {
                let Some(project) = this.projects.get_mut(&root) else { return };
                match engine {
                    Ok(engine) => {
                        project.engine = Some(Arc::new(engine));
                        this.watch(&root, cx);
                        this.scan(&root, cx);
                    }
                    Err(error) => {
                        project.error = Some(format!("{error:#}").into());
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Remembers where the user is in the file in front.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx);
        let (place, hunk, shown) =
            (code.place(), code.hunk, code.document.as_ref().map(|it| it.path.clone()));
        let Some(project) = self.current_mut().filter(|project| project.pull.is_none()) else { return };
        if let Some(tab) = project.shown.tabs.iter_mut().find(|tab| Some(&tab.path) == shown.as_ref()) {
            tab.hunk = hunk;
            if let Some((row, above)) = place {
                (tab.row, tab.above, tab.seen) = (row, above, true);
            }
        }
    }

    /// Shows the open project after another one was in front.
    pub fn arrive(&mut self, cx: &mut Context<Self>) {
        self.follow = false;
        self.popup = None;
        self.code.update(cx, |code, cx| code.show(None, None, cx));
        if let Some(root) = self.workspace.open.clone() {
            self.notes.retain(|note| note.root != root);
            self.toast = self.toast.take().filter(|toast| toast != &root);
            self.show_file(None, cx);
        }
        self.wake_terminal(cx);
        if self.live {
            self.choose_server(cx);
        }
        self.show_problems(cx);
        self.read_history(cx);
        self.read_pulls(cx);
        self.remember(cx);
        cx.notify();
    }

    pub fn go_project(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.finish_edit(cx);
        self.leave(cx);
        self.workspace.go(root);
        self.arrive(cx);
    }

    pub fn close_project(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let gone = root.to_path_buf();
        self.ask_first(&[root.into()], window, cx, move |this, _, cx| this.drop_project(&gone, cx));
    }

    fn drop_project(&mut self, root: &Path, cx: &mut Context<Self>) {
        let was_open = self.is_open(root);
        self.leave(cx);
        self.workspace.close(root);
        self.projects.remove(root);
        self.editing.take_if(|editing| editing.root == root);
        self.notes.retain(|note| note.root != root);
        self.toast = self.toast.take().filter(|toast| toast != root);
        if was_open {
            self.arrive(cx);
        }
        self.remember(cx);
        cx.notify();
    }

    fn watch(&mut self, root: &Path, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get_mut(root).filter(|_| self.live) else { return };
        let Some(engine) = project.engine.clone() else { return };
        let (sender, events) = async_channel::unbounded();
        let (root, watch) = (root.to_path_buf(), project.watch.clone());
        let start = cx.background_spawn({
            let root = root.clone();
            async move {
                let git_dirs: Vec<&Path> =
                    engine.repo().map(|repo| repo.git_dirs().to_vec()).unwrap_or_default();
                let started = Watch::start(&root, &git_dirs, &[], sender)?;
                *watch.lock().unwrap_or_else(|error| error.into_inner()) = Some(started);
                anyhow::Ok(())
            }
        });
        project._live = Some(cx.spawn(async move |this, cx| {
            if let Err(error) = start.await {
                let text = format!("Live updates do not work here: {error:#}");
                this.update(cx, |this, cx| this.fail(text, cx)).ok();
            }
            while let Ok(first) = events.recv().await {
                cx.background_executor().timer(SETTLE).await;
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                if this.update(cx, |this, cx| this.saw(&root, batch, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Files or git changed on disk.
    pub fn saw(&mut self, root: &Path, events: Vec<Event>, cx: &mut Context<Self>) {
        let follow = self.follow && self.is_open(root);
        let Some(project) = self.projects.get_mut(root) else { return };
        project.own.retain(|_, time| time.elapsed() < OWN_WRITE);
        if let Some(client) =
            self.helper.as_mut().filter(|it| it.root == root).and_then(|it| it.client.as_mut())
        {
            let files = events.iter().filter_map(|event| match event {
                Event::File(path) => Some(path.clone()),
                Event::Git => None,
            });
            client.changed(&files.collect::<Vec<_>>());
        }
        // A checkout or a pull writes many files too, but nobody is working on them.
        let git = events.contains(&Event::Git);
        for event in events {
            let Event::File(path) = event else { continue };
            if git || project.own.contains_key(&path) {
                continue;
            }
            project.last_edit = Some(Instant::now());
            project.working = true;
            match project.agent {
                Some(agent) => project.authors.insert(path.clone(), agent),
                None => project.authors.remove(&path),
            };
            if follow {
                project.following = Some(path);
            }
        }
        if git && self.is_open(root) {
            self.read_history(cx);
        }
        self.scan(root, cx);
        cx.notify();
    }

    /// Looks at the disk in the background, one look at a time.
    pub fn scan(&mut self, root: &Path, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get_mut(root) else { return };
        let Some(engine) = project.engine.clone() else { return };
        if project.scanning {
            project.again = true;
            return;
        }
        project.scanning = true;
        let (root, watch) = (root.to_path_buf(), project.watch.clone());
        let look = cx.background_spawn(async move {
            let started = Instant::now();
            let listing = engine.list()?;
            let mut watch = watch.lock().unwrap_or_else(|error| error.into_inner());
            let again = watch.as_mut().is_some_and(|watch| watch.update(&listing.scan.ignored));
            anyhow::Ok((listing, again, started.elapsed()))
        });
        cx.spawn(async move |this, cx| {
            let result = look.await;
            // In a very big repository, leave most of the time to the agent.
            let rest = result.as_ref().map_or(Duration::ZERO, |it| it.2);
            this.update(cx, |this, cx| this.listed(&root, result, cx)).ok();
            if rest > SETTLE {
                cx.background_executor().timer(rest).await;
            }
            this.update(cx, |this, cx| {
                let Some(project) = this.projects.get_mut(&root) else { return };
                project.scanning = false;
                if std::mem::take(&mut project.again) {
                    this.scan(&root, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn listed(&mut self, root: &Path, result: Result<(Listing, bool, Duration)>, cx: &mut Context<Self>) {
        let is_open = self.is_open(root);
        let sort = self.settings.sort;
        let Some(project) = self.projects.get_mut(root) else { return };
        cx.notify();
        let listing = match result {
            Ok((listing, again, _)) => {
                project.again |= again;
                listing
            }
            Err(error) => {
                project.error = Some(format!("{error:#}").into());
                return;
            }
        };
        project.error = None;
        let first = !std::mem::replace(&mut project.ready, true);
        project.listing = listing;
        let changes = &mut project.listing.scan.changes;
        changes.sort_by_cached_key(|change| tree::place(&change.path));
        project
            .closed
            .retain(|folder| changes.iter().any(|it| folders(&it.path).any(|above| above == folder)));
        project.grow_tree();
        if is_open {
            if first {
                self.read_history(cx);
                self.read_pulls(cx);
            }
            if self.live {
                self.choose_server(cx);
            }
            self.feed_server(cx);
        }
        let Some(project) = self.projects.get_mut(root) else { return };
        if let Some(path) = project.following.clone() {
            if project.change(&path).is_some() && is_open {
                self.settings_view_diff();
                return self.open(&path, None, cx);
            }
            project.following = None;
        }
        if first && project.shown.tabs.is_empty() {
            let path = project.changes(sort).first().map(|change| change.path.clone());
            if let Some(path) = path.filter(|_| is_open) {
                return self.open(&path, None, cx);
            }
        }
        self.show_document_again(root, cx);
    }

    /// Reads the file in front again when it is not what is on screen any more.
    fn show_document_again(&mut self, root: &Path, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get(root) else { return };
        let Some(path) = &project.shown.file else { return };
        let old = project.open_document();
        let stale = match (old.map(|it| &it.change), project.change(path)) {
            (Some(Some(old)), Some(new)) => old != new,
            (Some(None), None) => true,
            _ => true,
        };
        if stale || project.want.is_some() {
            self.load(root, None, cx);
        }
    }

    /// Opens a file in a tab. Without `want`, at the place it was left.
    pub fn open(&mut self, path: &str, want: Option<Want>, cx: &mut Context<Self>) {
        self.finish_edit(cx);
        self.leave(cx);
        let Some(project) = self.current_mut() else { return };
        let was_reading = project.pull.take().is_some();
        project.edit_in = None;
        if !project.shown.tabs.iter().any(|tab| tab.path == path) {
            project.shown.tabs.push(Tab { path: path.into(), ..Default::default() });
        }
        project.shown.file = Some(path.into());
        project.focus = path.into();
        let mut hidden = false;
        for folder in folders(path) {
            hidden |= project.shown.expanded.insert(folder.into());
            hidden |= project.closed.remove(folder);
        }
        if hidden {
            project.grow_tree();
        }
        self.tree_follow = true;
        if was_reading {
            // The same path in the pull request is another text.
            self.code.update(cx, |code, cx| code.show(None, None, cx));
        }
        self.show_file(want, cx);
        self.show_problems(cx);
        self.remember(cx);
        cx.notify();
    }

    /// Opens a file because the user asked for it, which ends following the agent.
    pub fn pick(&mut self, path: &str, want: Option<Want>, cx: &mut Context<Self>) {
        self.follow = false;
        self.open(path, want, cx);
    }

    pub fn show_file(&mut self, want: Option<Want>, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        if let Some(reading) = &project.pull {
            let document = reading.document.clone();
            return self.code.update(cx, |code, cx| code.show(document, Some(Want::Hunk(0)), cx));
        }
        let Some(path) = project.shown.file.clone() else { return };
        let tab = project.shown.tabs.iter().find(|tab| tab.path == path).cloned().unwrap_or_default();
        let want = want.unwrap_or(if tab.seen { Want::Row(tab.row, tab.above) } else { Want::Hunk(0) });
        let (root, following) = (project.root.clone(), project.following.is_some());
        let ready = project.open_document().is_some_and(|it| it.change.as_ref() == project.change(&path));
        let marks = project.marked_lines(&path);
        if let Some(document) = project.document.clone().filter(|_| ready && !following) {
            // A file that was still being read must not come in front now.
            (project.loading, project.want) = (None, None);
            return self.code.update(cx, |code, cx| {
                code.marks = marks;
                code.show(Some(document), Some(want), cx);
                if tab.seen && matches!(want, Want::Row(..)) {
                    code.stand_on(tab.hunk);
                }
            });
        }
        self.load(&root, Some(want), cx);
    }

    fn load(&mut self, root: &Path, want: Option<Want>, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get_mut(root) else { return };
        project.want = want.or(project.want);
        let (Some(engine), Some(path)) = (project.engine.clone(), project.shown.file.clone()) else { return };
        let change = project.change(&path).cloned();
        let read = cx.background_spawn(async move { engine.document(&path, change.as_ref()) });
        let root = root.to_path_buf();
        project.loading = Some(cx.spawn(async move |this, cx| {
            let document = read.await;
            this.update(cx, |this, cx| this.loaded(&root, document, cx)).ok();
        }));
    }

    fn loaded(&mut self, root: &Path, document: Result<Document>, cx: &mut Context<Self>) {
        let is_open = self.is_open(root);
        let Some(project) = self.projects.get_mut(root) else { return };
        let document = match document {
            Ok(document) => Arc::new(document),
            Err(error) => {
                project.document = None;
                return self.fail(format!("{error:#}"), cx);
            }
        };
        let mut want = project.want.take();
        if project.following.take_if(|path| *path == document.path).is_some() {
            let before = project.document.as_ref().filter(|it| it.path == document.path);
            let newest = before.and_then(|before| document.newest_hunk(before));
            want = Some(Want::Hunk(newest.unwrap_or(usize::MAX)));
        }
        let tab = project.shown.tabs.iter().find(|tab| tab.path == document.path);
        let hunk = tab.filter(|tab| tab.seen && matches!(want, Some(Want::Row(..)))).map(|tab| tab.hunk);
        project.settle_marks(&document);
        project.document = Some(document.clone());
        self.renew_edit(root, &document, cx);
        let Some(project) = self.projects.get_mut(root) else { return };
        let edit_in = project.edit_in.take().filter(|_| is_open);
        let marks = project.marked_lines(&document.path);
        if is_open && project.pull.is_none() {
            self.code.update(cx, |code, cx| {
                code.marks = marks;
                code.show(Some(document), want, cx);
                if let Some(hunk) = hunk {
                    code.stand_on(hunk);
                }
            });
            self.show_problems(cx);
            self.feed_server(cx);
        }
        if let Some(window) = edit_in {
            let khana = cx.entity();
            cx.defer(move |cx| {
                window.update(cx, |_, window, cx| khana.update(cx, |it, cx| it.start_edit(window, cx))).ok();
            });
        }
        cx.notify();
    }

    pub fn close_tab(&mut self, path: &str, cx: &mut Context<Self>) {
        self.finish_edit(cx);
        self.leave(cx);
        // Only an edit that cannot be saved is still there.
        if self.editing.as_ref().is_some_and(|it| it.path == path && self.is_open(&it.root)) {
            self.save_edit(cx);
            return;
        }
        let Some(project) = self.current_mut() else { return };
        let reading = project.pull.is_some();
        let tabs = &mut project.shown.tabs;
        let Some(at) = tabs.iter().position(|tab| tab.path == path) else { return };
        tabs.remove(at);
        if project.shown.file.as_deref() == Some(path) {
            let next = tabs.get(at).or(tabs.last()).map(|tab| tab.path.clone());
            project.shown.file = next.clone();
            match next {
                // The pull request stays in front.
                _ if reading => {}
                Some(next) => self.open(&next, None, cx),
                None => {
                    project.document = None;
                    self.code.update(cx, |code, cx| code.show(None, None, cx));
                }
            }
        }
        self.remember(cx);
        cx.notify();
    }

    /// Goes to the next or the previous change, through all files.
    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.finish_edit(cx);
        self.settings_view_diff();
        self.follow = false;
        if self.current().is_some_and(|project| project.pull.is_some()) {
            self.show_view(cx);
            return self.step_pull(forward, cx);
        }
        let sort = self.settings.sort;
        let hunk = self.code.read(cx).hunk;
        let Some(project) = self.current() else { return };
        let paths: Vec<String> = project.changes(sort).iter().map(|change| change.path.clone()).collect();
        if paths.is_empty() {
            return;
        }
        let at = paths.iter().position(|path| Some(path) == project.shown.file.as_ref());
        let hunks = project.open_document().map_or(0, |it| it.hunks.len());
        let next = if forward { hunk + 1 } else { hunk.wrapping_sub(1) };
        if at.is_some() && next < hunks {
            self.show_view(cx);
            return self.code.update(cx, |code, cx| code.go(Want::Hunk(next), cx));
        }
        let next = match (at, forward) {
            (None, _) => 0,
            (Some(at), true) => (at + 1) % paths.len(),
            (Some(at), false) => (at + paths.len() - 1) % paths.len(),
        };
        self.open(&paths[next], Some(Want::Hunk(if forward { 0 } else { usize::MAX })), cx);
    }

    /// The change views start with the kind of diff the user prefers.
    pub fn settings_view_diff(&mut self) {
        if self.view == View::Code {
            self.view = self.settings.diff;
        }
    }

    /// Runs something slow on the review of the open project, then looks at the disk again.
    fn decide<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&Repo, &mut Review) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(project) = self.current_mut().filter(|project| !project.busy) else { return };
        let Some(engine) = project.engine.clone() else { return };
        project.busy = true;
        let root = project.root.clone();
        let work = cx.background_spawn(async move { engine.review(act) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                if let Some(project) = this.projects.get_mut(&root) {
                    project.busy = false;
                }
                match result {
                    Ok(value) => done(this, value, cx),
                    Err(error) => this.fail(format!("{error:#}"), cx),
                }
                this.load(&root, None, cx);
                this.scan(&root, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Accepts or rejects the change in front.
    pub fn resolve(&mut self, accept: bool, cx: &mut Context<Self>) {
        if self.editing_here().is_some() {
            return;
        }
        let at = self.code.read(cx).hunk;
        // A pull request in front hides the file this would change.
        let ready = |project: &&mut Project| !project.busy && project.pull.is_none();
        let Some(project) = self.current_mut().filter(ready) else { return };
        let Some(document) = project.open_document().cloned() else { return };
        let Some(change) = document.change.clone() else { return };
        // Without a hunk the whole file is meant, and only a file without any can mean that.
        if at >= document.hunks.len() && !document.hunks.is_empty() {
            return;
        }
        project.last = None;
        project.own.insert(change.path.clone(), Instant::now());
        let path = change.path.clone();
        let root = project.root.clone();
        self.decide(
            cx,
            move |repo, review| {
                let hunk = document.hunks.get(at);
                if accept {
                    review.accept(&change, &document.sides, hunk);
                    return Ok(());
                }
                review.reject(repo, &change, &document.sides, hunk)
            },
            move |this, (), _| {
                if let Some(project) = this.projects.get_mut(&root) {
                    project.last = Some((path, accept));
                    project.want = Some(Want::Hunk(at));
                }
            },
        );
    }

    /// Takes back the last accept or reject.
    pub fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        let Some((path, _)) = project.last.take() else { return };
        project.own.insert(path.clone(), Instant::now());
        let root = project.root.clone();
        self.decide(
            cx,
            move |repo, review| review.restore(repo, &path),
            move |this, path, cx| {
                if this.is_open(&root)
                    && this.current().is_some_and(|it| it.shown.file.as_ref() != Some(&path))
                {
                    this.open(&path, None, cx);
                }
            },
        );
    }

    /// Opens or closes a folder in the list of changes.
    pub fn turn_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        project.focus = folder.into();
        if !project.closed.remove(folder) {
            project.closed.insert(folder.into());
        }
        project.grow_tree();
        cx.notify();
    }

    pub fn set_viewed(&mut self, path: &str, viewed: bool, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        let (Some(change), Some(engine)) = (project.change(path).cloned(), project.engine.clone()) else {
            return;
        };
        match viewed {
            true => project.listing.viewed.insert(path.into(), Viewed::Yes),
            false => project.listing.viewed.remove(path),
        };
        cx.background_spawn(async move {
            engine.review(|_, review| {
                review.set_viewed(&change, viewed);
                Ok(())
            })
        })
        .detach_and_log_err(cx);
        cx.notify();
    }

    pub fn set_base(&mut self, base: Base, cx: &mut Context<Self>) {
        let done = |this: &mut Self, (), _: &mut Context<Self>| {
            if let Some(project) = this.current_mut() {
                project.last = None;
                project.want = Some(Want::Hunk(0));
            }
        };
        self.decide(
            cx,
            move |_, review| {
                review.base = base;
                Ok(())
            },
            done,
        );
    }

    /// From now on, only new changes count.
    pub fn count_from_now(&mut self, cx: &mut Context<Self>) {
        if !self.save_edit(cx) {
            return;
        }
        self.decide(
            cx,
            |repo, review| {
                repo.count_from_now()?;
                review.forget_snapshots();
                review.base = Base::Agent;
                Ok(())
            },
            |_, (), _| {},
        );
    }

    pub fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.current() else { return };
        let message = project.message.read(cx).text().trim().to_string();
        if message.is_empty() || project.listing.scan.pending == 0 {
            return;
        }
        let field = project.message.clone();
        if !self.save_edit(cx) {
            return;
        }
        self.decide(
            cx,
            move |repo, _| repo.commit(&message),
            move |this, (), cx| {
                field.update(cx, |field, cx| field.set("", cx));
                if let Some(project) = this.current_mut() {
                    project.last = None;
                }
            },
        );
    }

    pub fn toggle_mark(&mut self, cx: &mut Context<Self>) {
        let (line, hunk) = {
            let code = self.code.read(cx);
            (code.line.or(code.caret().map(|it| it.0)), code.hunk)
        };
        let view = self.view;
        let Some(project) = self.current_mut().filter(|project| project.pull.is_none()) else { return };
        let Some(document) = project.open_document() else { return };
        let of_hunk = document.hunks.get(hunk).filter(|_| view != View::Code).map(|hunk| hunk.new.start);
        let line = of_hunk.or(line).unwrap_or(0).min(document.new.lines.len().saturating_sub(1));
        let text = document.new.lines.get(line).map_or("", |_| document.new.line(line).trim());
        let mark = Bookmark { path: document.path.clone(), line, text: text.into() };
        let marks = &mut project.shown.marks;
        let old = marks.iter().position(|it| it.path == mark.path && it.line == mark.line);
        match old {
            Some(at) => drop(marks.remove(at)),
            None => marks.push(mark.clone()),
        }
        let lines = project.marked_lines(&mark.path);
        self.code.update(cx, |code, cx| {
            code.marks = lines;
            cx.notify();
        });
        if old.is_none() {
            self.side = Some(super::Side::Bookmarks);
        }
        self.remember(cx);
        cx.notify();
    }

    /// Opens a file to write in it, as soon as it has been read.
    pub fn edit_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(path, None, cx);
        let Some(project) = self.current_mut() else { return };
        match project.loading {
            Some(_) => project.edit_in = Some(window.window_handle()),
            None => self.start_edit(window, cx),
        }
    }

    pub fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_here().is_some() || !self.save_edit(cx) {
            return;
        }
        let Some(project) = self.current().filter(|project| project.pull.is_none()) else { return };
        let Some(document) = project.open_document() else { return };
        if !document.can_edit() {
            return self.fail(format!("{} cannot be edited here.", document.path), cx);
        }
        let (root, path, disk) = (project.root.clone(), document.path.clone(), document.new.text.to_string());
        let (line, byte) = self.code.read(cx).in_front().unwrap_or_default();
        let editor = cx.new(|cx| Editor::file(&path, &plain(&disk), window, cx));
        editor.update(cx, |editor, cx| editor.go_to(line, byte, cx));
        cx.subscribe(&editor, |this, _, event, cx| match event {
            EditorEvent::Changed => this.save_soon(cx),
            EditorEvent::Save => drop(this.save_edit(cx)),
            EditorEvent::Escape => this.finish_edit(cx),
            _ => {}
        })
        .detach();
        self.popup = None;
        window.focus(&editor.focus_handle(cx), cx);
        self.editing = Some(super::Editing { root, path, first: disk.clone(), disk, editor, pause: None });
        self.follow = false;
        cx.notify();
    }

    /// The edit of the file on screen.
    pub fn editing_here(&self) -> Option<&super::Editing> {
        let project = self.current().filter(|project| project.pull.is_none())?;
        let file = project.shown.file.as_ref()?;
        self.editing.as_ref().filter(|it| it.root == project.root && it.path == *file)
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else { return };
        editing.pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| this.save_edit(cx)).ok();
        }));
        cx.notify();
    }

    /// Writes the edit to disk, so that it is in the changes. Says whether nothing is left to save.
    pub fn save_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.editing.as_ref().map(|editing| editing.text(cx)) else { return true };
        let saved = self.put(text, cx);
        if let Err(error) = &saved {
            let what = "Your edit is not saved. Copy what you need of it, then press Cancel.";
            self.fail(format!("{error:#} {what}"), cx);
        }
        saved.is_ok()
    }

    /// Makes `text` the text of the edited file.
    fn put(&mut self, text: String, cx: &mut Context<Self>) -> Result<()> {
        let Some(editing) = &mut self.editing else { return Ok(()) };
        editing.pause = None;
        if text == editing.disk {
            return Ok(());
        }
        let (path, root) = (editing.path.clone(), editing.root.clone());
        let Some(project) = self.projects.get_mut(&root) else { return Ok(()) };
        let Some(engine) = project.engine.clone() else { return Ok(()) };
        project.own.insert(path.clone(), Instant::now());
        engine.save(&path, editing.disk.as_bytes(), &text)?;
        editing.disk = text;
        project.authors.remove(&path);
        project.last = None;
        if project.viewed(&path) == Viewed::Yes {
            self.set_viewed(&path, false, cx);
        }
        // This also drops a look at the text from before.
        self.load(&root, None, cx);
        self.scan(&root, cx);
        cx.notify();
        Ok(())
    }

    /// Saves the edit on screen and goes back to reading. An edit that cannot be saved stays.
    pub fn finish_edit(&mut self, cx: &mut Context<Self>) {
        let Some(line) = self.editing_here().map(|editing| editing.editor.read(cx).line()) else { return };
        if self.save_edit(cx) {
            self.editing = None;
            self.code.update(cx, |code, cx| code.go(Want::Line(line), cx));
            cx.notify();
        }
    }

    /// Ends the edit and puts back what was on disk before it.
    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing_here() else { return };
        let (first, waits) = (editing.first.clone(), editing.waits(cx));
        match self.put(first, cx) {
            // The user knows already that somebody else has written this file.
            _ if waits => self.notice = None,
            Err(error) => self.fail(format!("{error:#}"), cx),
            Ok(()) => {}
        }
        self.editing = None;
        cx.notify();
    }

    /// Takes what somebody else has written into the editor, unless the user has written too.
    fn renew_edit(&mut self, root: &Path, document: &Document, cx: &mut Context<Self>) {
        let edit = self.editing.as_mut().filter(|it| it.root == root && it.path == document.path);
        let Some(editing) = edit.filter(|it| it.text(cx) == it.disk) else { return };
        if !document.can_edit() {
            self.editing = None;
            return;
        }
        let disk = document.new.text.to_string();
        if disk != editing.disk {
            editing.editor.update(cx, |editor, cx| editor.renew(&plain(&disk), cx));
            editing.disk = disk;
        }
    }

    /// Runs every moment: who is working where, and who has stopped.
    pub fn look_at_agents(&mut self, cx: &mut Context<Self>) {
        let quiet = Duration::from_secs(self.settings.done_after);
        let mut finished = Vec::new();
        for (root, project) in &mut self.projects {
            let agent = agent_in(&self.sample.agents, root);
            // The name stays for the message when the agent has just ended.
            if agent.is_some() || !project.working {
                project.agent = agent;
            }
            if project.working && project.last_edit.is_none_or(|time| time.elapsed() >= quiet) {
                project.working = false;
                finished.push((root.clone(), project.agent));
            }
        }
        for (root, agent) in finished {
            if self.settings.notify && !self.is_open(&root) {
                self.notes.retain(|note| note.root != root);
                self.notes.insert(0, super::Note { root: root.clone(), agent, time: SystemTime::now() });
                self.toast = Some(root);
            }
        }
        cx.notify();
    }
}

/// Whether a text ends its lines the Windows way.
fn windows(text: &str) -> bool {
    text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count()
}

/// The text as the editor shows it.
fn plain(text: &str) -> String {
    if windows(text) { text.replace("\r\n", "\n") } else { text.into() }
}

impl super::Editing {
    /// What belongs on disk. It keeps Windows line ends.
    fn text(&self, cx: &gpui::App) -> String {
        let text = self.editor.read(cx).text();
        if windows(&self.disk) { text.replace('\n', "\r\n") } else { text.into() }
    }

    /// Whether the last words are not on disk yet.
    pub fn waits(&self, cx: &gpui::App) -> bool {
        self.text(cx) != self.disk
    }
}

impl Project {
    pub fn marked_lines(&self, path: &str) -> Vec<usize> {
        self.shown.marks.iter().filter(|mark| mark.path == path).map(|mark| mark.line).collect()
    }

    /// Moves the bookmarks of a file to where their lines are now.
    fn settle_marks(&mut self, document: &Document) {
        let side = &document.new;
        for mark in self.shown.marks.iter_mut().filter(|mark| mark.path == document.path) {
            let same = |line: &usize| side.line(*line).trim() == mark.text;
            if mark.text.is_empty() || (mark.line < side.lines.len() && same(&mark.line)) {
                continue;
            }
            let near = (0..side.lines.len()).filter(same).min_by_key(|line| line.abs_diff(mark.line));
            mark.line = near.unwrap_or(mark.line);
        }
    }

    /// `Edited by Codex, 2 min ago`.
    pub fn story(&self, change: &Change) -> String {
        let what = match change.status {
            Status::Modified => "Edited",
            Status::Added => "Created",
            Status::Deleted => "Deleted",
            Status::Renamed => "Renamed",
        };
        let who = self.authors.get(&change.path).map(|agent| format!(" by {agent}")).unwrap_or_default();
        let when = self.listing.times.get(&change.path).map(|time| format!(", {}", super::ago(*time)));
        match (who.is_empty(), when) {
            (_, None) => format!("{what}{who}"),
            (false, Some(when)) => format!("{what}{who}{when}"),
            (true, Some(when)) => format!("{what} {}", &when[2..]),
        }
    }
}
