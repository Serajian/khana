//! The window and everything in it.

mod bottom;
mod code;
mod editor;
mod header;
mod history;
mod kit;
mod main_area;
mod menu;
mod notices;
mod page;
mod palette;
mod project;
mod pulls;
mod servers;
mod settings;
#[cfg(all(test, target_os = "macos"))]
mod shots;
mod side;
mod terminal;
#[cfg(test)]
pub mod tests;
mod updates;
mod usage;

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use gpui::{
    Action, App, Bounds, Context, Decorations, Entity, ExternalPaths, FocusHandle, Focusable, KeyBinding,
    KeyBindingContextPredicate, KeyContext, KeyDownEvent, Menu, MenuItem, Modifiers, ModifiersChangedEvent,
    OsAction, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString, Subscription, Task,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowDecorations, WindowOptions,
    actions, div, point, prelude::*, px, size,
};
use serde::{Deserialize, Serialize};

use self::bottom::Bottom;
use self::code::{CodeEvent, CodeView, View};
use self::editor::Editor;
use self::kit::{CODE_SIZE, Look, UI_FONT, theme};
use self::page::{Page, Unsaved};
use self::project::{Project, Shown, Sort};
use self::servers::Helper;
use self::updates::{Step, Update};
use crate::core::instance::First;
use crate::core::processes::{Monitor, Sample};
use crate::core::store;
use crate::core::update::{self, Place, Release};
use crate::core::workspace::Workspace;
use crate::keymap::{COMMANDS, Command, DOUBLE_SHIFT, Keymap, Keys};
use crate::theme::ThemeId;

/// Two presses of Shift within this time are one command.
const DOUBLE: Duration = Duration::from_millis(400);
/// How often to look at running programs.
const LOOK: Duration = Duration::from_secs(3);
/// Wait this long before writing the session, so scrolling does not write a file each time.
const REMEMBER: Duration = Duration::from_millis(600);

actions!(khana, [Quit, FocusNext, FocusPrevious, Minimize, Zoom, LookForUpdate]);

/// Runs a command of the keymap.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = khana, no_json)]
pub struct Run(pub Command);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Project,
    Changes,
    Git,
    Structure,
    Bookmarks,
    Pulls,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeId,
    /// The size of code, in pixels.
    pub text_size: f32,
    pub keys: Keys,
    pub wrap: bool,
    pub fold: bool,
    pub notify: bool,
    /// Whether to look for a newer Khana.
    pub updates: bool,
    /// Seconds without an edit after which an agent counts as done.
    pub done_after: u64,
    pub diff: View,
    pub sort: Sort,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeId::default(),
            text_size: CODE_SIZE,
            keys: Keys::default(),
            wrap: false,
            fold: true,
            notify: true,
            updates: true,
            done_after: 10,
            diff: View::Unified,
            sort: Sort::Folder,
        }
    }
}

/// The sizes of code to choose from.
pub const TEXT_SIZES: &[f32] = &[11., 12., 13.5, 15., 17., 19., 22., 25., 28.];

impl Settings {
    fn load(path: &Path) -> Self {
        let mut settings: Settings = store::load(path);
        settings.text_size = settings.text_size.clamp(TEXT_SIZES[0], TEXT_SIZES[TEXT_SIZES.len() - 1]);
        settings
    }

    fn resize_text(&mut self, larger: bool) {
        let now = self.text_size;
        let next = if larger {
            TEXT_SIZES.iter().find(|size| **size > now)
        } else {
            TEXT_SIZES.iter().rfind(|size| **size < now)
        };
        self.text_size = next.copied().unwrap_or(now);
    }
}

/// What comes back when Khana starts again.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Session {
    workspace: Workspace,
    projects: HashMap<PathBuf, Shown>,
    side: Option<Side>,
    bottom: Option<Bottom>,
    view: View,
    /// Language servers the user does not want to be asked about again.
    dismissed: HashSet<String>,
    /// Left, top, width and height.
    window: Option<[f32; 4]>,
    /// When Khana has asked for a newer version last.
    looked: Option<SystemTime>,
    /// The newer version it has found, which is not installed yet.
    newer: Option<Release>,
    page: Option<Unsaved>,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            workspace: Workspace::default(),
            projects: HashMap::new(),
            side: Some(Side::Project),
            bottom: None,
            view: View::Unified,
            dismissed: HashSet::new(),
            window: None,
            looked: None,
            newer: None,
            page: None,
        }
    }
}

/// An agent finished in a project that is not in front.
pub struct Note {
    root: PathBuf,
    agent: Option<&'static str>,
    time: SystemTime,
}

/// The file the user writes in. It is saved by itself after a short pause.
pub struct Editing {
    root: PathBuf,
    path: String,
    /// What was on disk before the edit, for Cancel.
    first: String,
    /// What is on disk, as far as Khana knows.
    disk: String,
    editor: Entity<Editor>,
    /// Waits for a pause to save.
    pause: Option<Task<()>>,
}

struct Rename {
    slot: usize,
    editor: Entity<Editor>,
    _events: Subscription,
}

pub enum Popup {
    Palette(palette::Palette),
    Menu(menu::Menu),
    Bell,
    Usage,
}

/// Something a menu item or a palette row does.
pub type Act = Rc<dyn Fn(&mut Khana, &mut Window, &mut Context<Khana>)>;

pub struct Khana {
    data: PathBuf,
    /// Watches files and programs. Tests say themselves what changes.
    live: bool,
    settings: Settings,
    workspace: Workspace,
    projects: HashMap<PathBuf, Project>,
    side: Option<Side>,
    bottom: Option<Bottom>,
    /// The panels that come back when the user shows them again.
    last_side: Side,
    last_bottom: Bottom,
    view: View,
    /// The program that terminals start.
    shell: OsString,
    /// The language server of the open project.
    helper: Option<Helper>,
    dismissed: HashSet<String>,
    /// The browser sign-in that is under way.
    signing: Option<pulls::Signing>,
    /// The server that shows how to give it a token.
    asking_token: Option<String>,
    usage_by: usage::By,
    popup: Option<Popup>,
    settings_open: bool,
    follow: bool,
    notes: Vec<Note>,
    /// The project of the message in the corner.
    toast: Option<PathBuf>,
    /// Something that went wrong.
    notice: Option<SharedString>,
    code: Entity<CodeView>,
    editing: Option<Editing>,
    /// The new file of a user without a project.
    page: Option<Page>,
    rename: Option<Rename>,
    /// The command that waits for its new key.
    recording: Option<Command>,
    sample: Sample,
    focus: FocusHandle,
    tree_focus: FocusHandle,
    tree_scroll: UniformListScrollHandle,
    changes_focus: FocusHandle,
    changes_scroll: UniformListScrollHandle,
    /// Scroll the tree to the focused row with the next frame.
    tree_follow: bool,
    tabs_scroll: ScrollHandle,
    projects_scroll: ScrollHandle,
    shift: Option<Instant>,
    window: Option<[f32; 4]>,
    /// Where this Khana is installed, if it can be updated.
    place: Option<Place>,
    update: Option<Update>,
    looked: Option<SystemTime>,
    saving: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Khana {
    pub fn new(data: PathBuf, live: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load(&data.join("settings.json"));
        let session: Session = store::load(&data.join("session.json"));
        let code = cx.new(CodeView::new);
        let focus = cx.focus_handle();
        let this = cx.weak_entity();
        let _subscriptions = vec![
            cx.subscribe_in(&code, window, Self::on_code),
            // Something always has the focus, or no key would arrive.
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.observe_pending_input(window, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.window = Some(rect(window.window_bounds().get_bounds()));
                this.remember(cx);
            }),
            cx.intercept_keystrokes(move |event, _, cx| {
                this.update(cx, |this, cx| {
                    // Shift that belongs to another key is not half of a double Shift. gpui also sends
                    // Shift itself, when it was pressed alone.
                    if event.keystroke.key != "shift" {
                        this.shift = None;
                    }
                    if this.recording.is_some() {
                        this.record(&event.keystroke, cx);
                        cx.stop_propagation();
                    }
                })
                .ok();
            }),
            cx.on_app_quit(|this, cx| {
                this.save_session(cx);
                async {}
            }),
        ];
        window.focus(&focus, cx);
        let mut khana = Khana {
            data,
            live,
            settings,
            workspace: session.workspace,
            projects: HashMap::new(),
            side: session.side,
            bottom: session.bottom,
            last_side: Side::Project,
            last_bottom: Bottom::Terminal,
            view: session.view,
            shell: std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into()),
            helper: None,
            dismissed: session.dismissed,
            signing: None,
            asking_token: None,
            usage_by: usage::By::default(),
            popup: None,
            settings_open: false,
            follow: false,
            notes: Vec::new(),
            toast: None,
            notice: None,
            code,
            editing: None,
            page: None,
            rename: None,
            recording: None,
            sample: Sample::default(),
            focus,
            tree_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            tree_scroll: UniformListScrollHandle::new(),
            changes_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            changes_scroll: UniformListScrollHandle::new(),
            tree_follow: true,
            tabs_scroll: ScrollHandle::new(),
            projects_scroll: ScrollHandle::new(),
            shift: None,
            window: session.window,
            place: update::place().filter(|_| live),
            update: session.newer.filter(Release::is_newer).map(|release| Update {
                release,
                step: Step::Offered,
                later: true,
            }),
            looked: session.looked,
            saving: None,
            _subscriptions,
        };
        khana.apply_settings(cx);
        let mut shown = session.projects;
        let roots: Vec<PathBuf> = khana.workspace.projects().cloned().collect();
        for root in roots {
            let shown = shown.remove(&root).unwrap_or_default();
            khana.start_project(root, shown, window, cx);
        }
        if let Some(page) = session.page {
            khana.open_page(page, window, cx);
        }
        khana.wake_terminal(cx);
        if live {
            khana.look_around(cx);
            khana.watch_updates(cx);
        }
        khana
    }

    /// Looks at running programs from time to time.
    fn look_around(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut monitor = Monitor::default();
            loop {
                let Ok(started) = this.read_with(cx, |this, cx| this.started(cx)) else { break };
                let look = cx.background_spawn(async move {
                    let sample = monitor.sample(&started);
                    (monitor, sample)
                });
                let (back, sample) = look.await;
                monitor = back;
                let seen = this.update(cx, |this, cx| {
                    this.sample = sample;
                    this.look_at_agents(cx);
                });
                if seen.is_err() {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    fn on_code(
        &mut self,
        _: &Entity<CodeView>,
        event: &CodeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CodeEvent::Picked => cx.notify(),
            CodeEvent::Definition { line, column } => self.define(*line, *column, window, cx),
        }
    }

    fn roots(&self) -> Vec<PathBuf> {
        self.projects.keys().cloned().collect()
    }

    /// Shows a problem in the corner until the user closes it.
    pub fn fail(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        cx.notify();
    }

    /// Writes the session a moment later.
    pub fn remember(&mut self, cx: &mut Context<Self>) {
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REMEMBER).await;
            this.update(cx, |this, cx| this.save_session(cx)).ok();
        }));
    }

    fn save_session(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.write_session(cx) {
            self.fail(format!("The session was not saved: {error:#}"), cx);
        }
    }

    fn write_session(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.leave(cx);
        let session = Session {
            workspace: self.workspace.clone(),
            projects: self
                .projects
                .iter()
                .map(|(root, project)| (root.clone(), project.shown.clone()))
                .collect(),
            side: self.side,
            bottom: self.bottom,
            view: self.view,
            dismissed: self.dismissed.clone(),
            window: self.window,
            looked: self.looked,
            newer: self.update.as_ref().filter(|it| it.step == Step::Offered).map(|it| it.release.clone()),
            page: self.page.as_ref().and_then(|page| page.unsaved(cx)),
        };
        store::save(&self.data.join("session.json"), &session)
    }

    pub fn change_settings(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        let keys = self.settings.keys.clone();
        change(&mut self.settings);
        self.apply_settings(cx);
        if self.settings.keys != keys {
            cx.set_menus(menus());
        }
        if let Err(error) = store::save(&self.data.join("settings.json"), &self.settings) {
            self.fail(format!("The settings were not saved: {error:#}"), cx);
        }
    }

    fn apply_settings(&mut self, cx: &mut Context<Self>) {
        cx.set_global(Look { theme: self.settings.theme, text: self.settings.text_size });
        bind_keys(&self.settings.keys, cx);
        self.show_view(cx);
        cx.refresh_windows();
    }

    pub fn show_view(&mut self, cx: &mut Context<Self>) {
        let (view, wrap, fold) = (self.view, self.settings.wrap, self.settings.fold);
        self.code.update(cx, |code, cx| code.set(view, wrap, fold, cx));
        cx.notify();
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.finish_edit(cx);
        self.view = view;
        if view != View::Code && self.settings.diff != view {
            self.change_settings(cx, |settings| settings.diff = view);
        }
        self.show_view(cx);
        self.remember(cx);
    }

    pub fn show_side(&mut self, side: Option<Side>, cx: &mut Context<Self>) {
        self.last_side = self.side.unwrap_or(self.last_side);
        self.side = side;
        self.tree_follow = true;
        self.read_history(cx);
        self.read_pulls(cx);
        self.remember(cx);
        cx.notify();
    }

    /// Runs a command that came from a key or the palette.
    pub fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use palette::Mode;
        let flip = |side: Side, now: Option<Side>| if now == Some(side) { None } else { Some(side) };
        match command {
            Command::Palette => {
                let mode = if self.settings.keys.jetbrains() { Mode::All } else { Mode::Actions };
                self.open_palette(mode, window, cx);
            }
            Command::Action => self.open_palette(Mode::Actions, window, cx),
            Command::Open => self.open_folder(window, cx),
            Command::New => self.new_page(window, cx),
            Command::CloseProject => {
                if let Some(root) = self.workspace.open.clone() {
                    self.close_project(&root, window, cx);
                }
            }
            Command::NextProject => self.turn_project(true, cx),
            Command::PreviousProject => self.turn_project(false, cx),
            Command::Rename | Command::MoveOut | Command::Ungroup => self.run_group(command, window, cx),
            Command::Accept => self.resolve(true, cx),
            Command::Reject => self.resolve(false, cx),
            Command::Restore => self.restore(cx),
            Command::Edit if self.editing_here().is_some() => self.finish_edit(cx),
            Command::Edit => self.start_edit(window, cx),
            Command::Save if self.page_here().is_some() => self.save_page(false, cx),
            Command::Save => drop(self.save_edit(cx)),
            Command::Cancel => self.cancel_edit(cx),
            Command::Unified => self.set_view(View::Unified, cx),
            Command::Split => self.set_view(View::Split, cx),
            Command::Code => self.set_view(View::Code, cx),
            Command::Fold => self.change_settings(cx, |settings| settings.fold = !settings.fold),
            Command::Compare => {
                let Some(project) = self.current() else { return };
                let items = match project.pull {
                    Some(_) => self.pull_bases(project),
                    None if project.has_git() => self.base_items(project.listing.base),
                    None => return,
                };
                let at = point(window.viewport_size().width / 2. - px(116.), px(120.));
                self.open_menu(at, items, window, cx);
            }
            Command::FromNow => self.count_from_now(cx),
            Command::Sort => self.change_settings(cx, |settings| {
                settings.sort = if settings.sort == Sort::Folder { Sort::Time } else { Sort::Folder };
            }),
            // The first press goes to the message, and the second one commits.
            Command::Commit => {
                let Some(project) = self.current() else { return };
                let field = project.message.focus_handle(cx);
                let (can, writing) = (project.listing.scan.pending > 0, field.is_focused(window));
                if writing {
                    return self.commit(cx);
                }
                self.popup = None;
                self.show_side(Some(Side::Changes), cx);
                if can {
                    window.focus(&field, cx);
                }
            }
            Command::Browser => {
                if let Some(reading) = self.current().and_then(|project| project.pull.as_ref()) {
                    cx.open_url(&reading.pull.url);
                }
            }
            Command::Pulls => self.show_side(flip(Side::Pulls, self.side), cx),
            Command::SidePanel => {
                let next = if self.side.is_some() { None } else { Some(self.last_side) };
                self.show_side(next, cx);
            }
            Command::BottomPanel => {
                let next = if self.bottom.is_some() { None } else { Some(self.last_bottom) };
                self.show_bottom(next, window, cx);
            }
            Command::Usage => self.show_usage(cx),
            Command::Notifications => {
                let open = matches!(self.popup, Some(Popup::Bell));
                self.popup = if open { None } else { Some(Popup::Bell) };
                self.toast = None;
                cx.notify();
            }
            Command::News => {
                let news = self.toast.clone().or_else(|| self.notes.first().map(|note| note.root.clone()));
                if let Some(root) = news {
                    self.review(&root, window, cx);
                }
            }
            Command::Dismiss => self.dismiss(window, cx),
            Command::Theme => self.change_settings(cx, |settings| {
                let at = ThemeId::ALL.iter().position(|it| *it == settings.theme).unwrap_or(0);
                settings.theme = ThemeId::ALL[(at + 1) % ThemeId::ALL.len()];
            }),
            Command::Notify => {
                self.change_settings(cx, |settings| settings.notify = !settings.notify);
                let text = match self.settings.notify {
                    true => "Khana tells you when an agent finishes in another project.",
                    false => "Khana does not tell you any more when an agent finishes.",
                };
                self.fail(text, cx);
            }
            Command::Server => self.install_server(cx),
            Command::Update => self.run_update(window, cx),
            Command::Files => self.open_palette(Mode::Files, window, cx),
            Command::Symbols => self.open_palette(Mode::Symbols, window, cx),
            Command::Text => self.open_palette(Mode::Text, window, cx),
            Command::Line => self.open_palette(Mode::Line, window, cx),
            Command::Next => self.step(true, cx),
            Command::Previous => self.step(false, cx),
            Command::Toggle => {
                let view = if self.view == View::Code { self.settings.diff } else { View::Code };
                self.set_view(view, cx);
            }
            Command::Viewed => {
                let Some(project) = self.current().filter(|it| it.pull.is_none()) else { return };
                let Some(path) = project.shown.file.clone() else { return };
                let viewed = project.viewed(&path) == crate::core::review::Viewed::Yes;
                self.set_viewed(&path, !viewed, cx);
            }
            Command::Follow => self.toggle_follow(cx),
            Command::Wrap => self.change_settings(cx, |settings| settings.wrap = !settings.wrap),
            Command::Larger => self.change_settings(cx, |settings| settings.resize_text(true)),
            Command::Smaller => self.change_settings(cx, |settings| settings.resize_text(false)),
            Command::Bookmark => self.toggle_mark(cx),
            // The first press goes to the tree, and only the second one hides it.
            Command::Project if self.side == Some(Side::Project) && !self.tree_focus.is_focused(window) => {
                window.focus(&self.tree_focus, cx);
                cx.notify();
            }
            Command::Project => {
                self.show_side(flip(Side::Project, self.side), cx);
                let next = if self.side.is_some() { &self.tree_focus } else { &self.focus };
                window.focus(next, cx);
            }
            // The same goes for the list of changes, which also brings a change in front.
            Command::Changes => {
                let there = self.side == Some(Side::Changes)
                    && self.changes_focus.is_focused(window)
                    && self.change_to_open().is_none();
                if there {
                    self.show_side(None, cx);
                    window.focus(&self.focus, cx);
                } else {
                    self.go_changes(window, cx);
                }
            }
            Command::Bookmarks => self.show_side(flip(Side::Bookmarks, self.side), cx),
            Command::NextTab | Command::PreviousTab => {
                let Some(project) = self.current() else { return };
                let tabs = &project.shown.tabs;
                let at = tabs.iter().position(|tab| Some(&tab.path) == project.shown.file.as_ref());
                let next = at.map_or(0, |at| turn(at, tabs.len(), command == Command::NextTab));
                if let Some(path) = tabs.get(next).map(|tab| tab.path.clone()) {
                    self.pick(&path, None, cx);
                }
            }
            Command::CloseTab if self.page_here().is_some() => self.close_page(window, cx),
            Command::CloseTab => {
                let reading = self.current().filter(|it| it.pull.is_some());
                if let Some(root) = reading.map(|project| project.root.clone()) {
                    self.close_pull(&root, cx);
                } else if let Some(path) = self.current().and_then(|project| project.shown.file.clone()) {
                    self.close_tab(&path, cx);
                }
            }
            Command::Settings => {
                self.settings_open = !self.settings_open;
                self.recording = None;
                cx.notify();
            }
            Command::Structure => self.show_side(flip(Side::Structure, self.side), cx),
            Command::Problems => {
                let next = if self.bottom == Some(Bottom::Problems) { None } else { Some(Bottom::Problems) };
                self.show_bottom(next, window, cx);
            }
            Command::Terminal => self.flip_terminal(window, cx),
            Command::Definition => {
                let place = match self.editing_here() {
                    Some(editing) => Some(editing.editor.read(cx).place()),
                    None => self.code.read(cx).caret(),
                };
                match place {
                    Some((line, column)) => self.define(line, column, window, cx),
                    None => self.fail("Click a name in the code first, then go to its definition.", cx),
                }
            }
            Command::Git => self.show_side(flip(Side::Git, self.side), cx),
        }
    }

    /// Goes to the project next to the open one, also through the groups.
    fn turn_project(&mut self, forward: bool, cx: &mut Context<Self>) {
        let all: Vec<PathBuf> = self.workspace.projects().cloned().collect();
        let Some(at) = all.iter().position(|root| self.is_open(root)) else { return };
        self.go_project(&all[turn(at, all.len(), forward)], cx);
    }

    /// Closes the list that is open, or else the message in the corner.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.is_some() {
            return self.close_popup(window, cx);
        }
        cx.notify();
        if self.notice.take().is_some() || self.toast.take().is_some() || self.put_off_update(cx) {
            return;
        }
        // Then the key is for somebody else.
        cx.propagate();
    }

    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        cx.notify();
    }

    pub fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Open project".into()),
        };
        let paths = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let chosen = paths.await;
            this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(paths))) => paths.iter().for_each(|path| this.add_project(path, window, cx)),
                Ok(Err(error)) => this.fail(format!("The folder dialog did not open: {error:#}"), cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Gives the keys back to the text the user writes in, after a search, a closed panel or a click.
    fn keep_writing(&self, window: &mut Window, cx: &mut Context<Self>) {
        let edit = self.editing_here().map(|editing| &editing.editor);
        let editor = edit.or(self.page_here().map(|page| &page.editor));
        let Some(editor) = editor.filter(|_| self.popup.is_none()) else { return };
        // A click on a button leaves the keys there. Somebody who has come with Tab wants them there.
        let on_button = || {
            let lists = [&self.tree_focus, &self.changes_focus];
            !window.last_input_was_keyboard()
                && self.focus.contains_focused(window, cx)
                && !lists.iter().any(|list| list.is_focused(window))
                && !window.context_stack().iter().any(writes)
        };
        if self.focus.is_focused(window) || on_button() {
            window.focus(&editor.focus_handle(cx), cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if self.popup.is_some() {
            if key == "escape" {
                self.close_popup(window, cx);
            }
            return;
        }
        // The keys nobody has used, wherever the last click was: the arrows are for the open list of changes,
        // and otherwise they move the file on screen.
        let arrow = matches!(key, "up" | "down" | "home" | "end");
        let page = matches!(key, "pageup" | "pagedown");
        let other = !(arrow || page) || event.keystroke.modifiers.modified();
        if other || window.context_stack().iter().any(writes) {
            return;
        }
        let Some(project) = self.current() else { return };
        let (reading, file) = (project.pull.is_some(), project.front_document().is_some());
        match self.side {
            Some(Side::Changes) if arrow && !reading => {
                window.focus(&self.changes_focus, cx);
                self.changes_key(event, window, cx);
            }
            Some(Side::Project) if arrow && !file => {
                window.focus(&self.tree_focus, cx);
                self.tree_key(event, window, cx);
            }
            _ if file => {
                window.focus(&self.code.focus_handle(cx), cx);
                self.code.update(cx, |code, cx| code.key(event, window, cx));
            }
            _ => {}
        }
    }

    fn modifiers(&mut self, event: &ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.modifiers == Modifiers::shift() {
            let twice = self.shift.take().is_some_and(|time| time.elapsed() < DOUBLE);
            if !twice {
                self.shift = Some(Instant::now());
            } else if let Some(command) = self.recording.take() {
                self.give_key(command, DOUBLE_SHIFT, cx);
            } else if let Some((command, ..)) =
                COMMANDS.iter().find(|it| self.settings.keys.key(it.0) == DOUBLE_SHIFT)
            {
                self.run(*command, window, cx);
            }
        } else if event.modifiers.modified() {
            self.shift = None;
        }
    }

    /// Does something to this window from inside a plain click handler.
    fn press(
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> kit::Press {
        let this = cx.weak_entity();
        Rc::new(move |window, cx| {
            this.update(cx, |this, cx| act(this, window, cx)).ok();
        })
    }

    fn status_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let project = self.current();
        let agent = project.and_then(|project| project.agent);
        let live = match (self.follow, agent) {
            (false, _) => "Live".to_string(),
            (true, Some(agent)) => format!("Following {agent}"),
            (true, None) => "Following, no agent is working here".into(),
        };
        let item = || div().flex().flex_none().items_center().gap(px(6.));
        let git = project.filter(|project| project.has_git());
        let keys = &self.settings.keys;
        let keymap = match keys.keymap {
            Keymap::JetBrains => "JetBrains keys",
            Keymap::VsCode => "VS Code keys",
            Keymap::Custom => "Custom keys",
        };
        let first = if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(18.))
            .h(px(28.))
            .px(px(14.))
            .bg(t.chrome)
            .border_t_1()
            .border_color(t.border)
            .text_size(px(12.))
            .text_color(t.muted)
            .whitespace_nowrap()
            .overflow_hidden()
            .children(project.map(|_| {
                item().child(kit::dot(7., if self.follow { t.accent } else { t.added })).child(live)
            }))
            .children(self.server_status(cx))
            .when(window.has_pending_keystrokes(), |it| {
                it.child(item().child(format!("{first} pressed, waiting for the next key")))
            })
            .child(div().flex_1())
            .children(self.update_status(cx))
            .child(self.usage_button(cx))
            .children(git.map(|project| item().child(format!("Branch: {}", project.listing.scan.head))))
            .children(git.map(|project| {
                let base = match &project.pull {
                    Some(reading) => reading.into.clone(),
                    None => base_name(project.listing.base).into(),
                };
                item().child(format!("Compared with: {base}"))
            }))
            .child(item().child(keymap))
            .child(item().child(format!("Khana {}", update::VERSION)))
    }
}

/// Whether keys are letters here and not commands.
fn writes(context: &KeyContext) -> bool {
    context.contains("Editor") || context.contains("Terminal")
}

/// The place after or before `at` in a round of `count`.
fn turn(at: usize, count: usize, forward: bool) -> usize {
    (at + if forward { 1 } else { count - 1 }) % count
}

pub fn base_name(base: crate::core::git::Base) -> &'static str {
    use crate::core::git::Base;
    match base {
        Base::Commit => "last commit",
        Base::Main => "main branch",
        Base::Agent => "start of agent's work",
    }
}

/// `2 min ago`.
pub fn ago(time: SystemTime) -> String {
    let seconds = time.elapsed().unwrap_or_default().as_secs();
    let (count, unit) = match seconds {
        0..60 => return "just now".into(),
        60..3_600 => (seconds / 60, "min"),
        3_600..86_400 => (seconds / 3_600, "h"),
        86_400..172_800 => return "yesterday".into(),
        172_800..2_592_000 => (seconds / 86_400, "days"),
        2_592_000..5_184_000 => return "last month".into(),
        5_184_000..31_536_000 => (seconds / 2_592_000, "months"),
        31_536_000..63_072_000 => return "last year".into(),
        _ => (seconds / 31_536_000, "years"),
    };
    format!("{count} {unit} ago")
}

pub fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from)
}

impl Focusable for Khana {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Khana {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_writing(window, cx);
        let t = theme(cx);
        let own_frame =
            matches!(window.window_decorations(), Decorations::Client { .. }) && !cfg!(target_os = "macos");
        let title = self.workspace.open.as_ref().map_or("Khana".into(), |root| self.workspace.label(root));
        window.set_window_title(&title);
        div()
            .id("khana")
            .key_context("Khana")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, run: &Run, window, cx| this.run(run.0, window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                this.ask_to_end(window, cx, |_, _, cx| cx.quit());
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_action(cx.listener(|this, _: &LookForUpdate, _, cx| this.look_for_update(true, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_key_down(cx.listener(Self::key))
            .on_modifiers_changed(cx.listener(Self::modifiers))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.shift = None))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                paths.paths().iter().for_each(|path| this.add_project(path, window, cx));
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.bg)
            .text_color(t.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .child(self.header(window, cx))
            .children(self.group_row(cx))
            .child(
                div().flex_1().min_h_0().flex().child(self.rail(cx)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .children(self.side_panel(window, cx))
                                .child(self.main_area(window, cx))
                                .children(self.settings_panel(window, cx)),
                        )
                        .children(self.bottom_panel(cx)),
                ),
            )
            .child(self.status_bar(window, cx))
            .child(self.notices(cx))
            .children(self.popup_view(window, cx))
            .when(own_frame, |it| it.border_1().border_color(t.border).child(header::resize_borders()))
    }
}

/// A key binding from text. `secondary` is Cmd on a Mac and Ctrl on Linux.
fn bind(keys: &str, action: impl Action, context: Option<&str>, cx: &App) -> Option<KeyBinding> {
    let context = context.and_then(|context| KeyBindingContextPredicate::parse(context).ok());
    KeyBinding::load(keys, Box::new(action), context.map(Rc::new), false, None, cx)
        .inspect_err(|error| eprintln!("khana: {error}"))
        .ok()
}

/// The keys every text field knows.
pub fn bind_edit_keys(cx: &mut App) {
    use editor::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    let keys = [
        bind("secondary-z", Undo, None, cx),
        bind("secondary-shift-z", Redo, None, cx),
        bind("secondary-x", Cut, None, cx),
        bind("secondary-c", Copy, None, cx),
        bind("secondary-v", Paste, None, cx),
        bind("secondary-a", SelectAll, None, cx),
    ];
    cx.bind_keys(keys.into_iter().flatten());
}

fn bind_keys(keys: &Keys, cx: &mut App) {
    cx.clear_key_bindings();
    bind_edit_keys(cx);
    let quiet = Some("!Terminal && !Editor");
    // Not in a search or a message, but in a file that is being edited.
    let in_files = Some("!Terminal && (!Editor || File)");
    let mut all = vec![
        bind("secondary-q", Quit, None, cx),
        bind("tab", FocusNext, quiet, cx),
        bind("shift-tab", FocusPrevious, quiet, cx),
    ];
    if cfg!(target_os = "macos") {
        all.push(bind("cmd-m", Minimize, None, cx));
    }
    if let Some(main) = keys.key(Command::Larger).strip_suffix('=') {
        // The plus is on this key, and some keyboards have one of its own. A key set below goes first.
        all.push(bind(&format!("{main}+"), Run(Command::Larger), None, cx));
    }
    for (command, ..) in COMMANDS {
        let key = keys.key(*command);
        if key.is_empty() || key == DOUBLE_SHIFT {
            continue;
        }
        let context = match command {
            // A shell uses many of these keys itself, but there has to be a way out of it.
            Command::Terminal
            | Command::Project
            | Command::Changes
            | Command::Git
            | Command::Structure
            | Command::Bookmarks
            | Command::Pulls
            | Command::Problems
            | Command::BottomPanel
            | Command::Larger
            | Command::Smaller => None,
            // These are for while the user writes, or do not get in the way of it.
            Command::Palette
            | Command::Action
            | Command::Files
            | Command::Symbols
            | Command::Text
            | Command::Line
            | Command::Definition
            | Command::Edit
            | Command::Save
            | Command::Cancel
            | Command::Commit
            | Command::SidePanel
            | Command::Settings
            | Command::Open
            | Command::New
            | Command::CloseProject
            | Command::NextProject
            | Command::PreviousProject
            | Command::CloseTab
            | Command::Rename => Some("!Terminal"),
            Command::Next
            | Command::Previous
            | Command::Bookmark
            | Command::Toggle
            | Command::NextTab
            | Command::PreviousTab => in_files,
            // Most of these are Option and a letter, which writes a sign on many keyboards.
            _ => quiet,
        };
        all.push(bind(key, Run(*command), context, cx));
    }
    // The keys most Mac programs have for this. gpui knows `Shift+]` as the sign it writes.
    let more = if cfg!(target_os = "macos") { ["cmd-}", "cmd-{"] } else { ["ctrl-pagedown", "ctrl-pageup"] };
    for (key, command) in more.into_iter().zip([Command::NextTab, Command::PreviousTab]) {
        // A key the user has given to something else goes first.
        if COMMANDS.iter().all(|it| keys.key(it.0) != key) {
            all.push(bind(key, Run(command), in_files, cx));
        }
    }
    cx.bind_keys(all.into_iter().flatten());
}

/// The menu bar. A Mac runs its keys also when the terminal has not used them, so nothing is here that
/// would be a surprise then.
fn menus() -> Vec<Menu> {
    use editor::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    vec![
        Menu::new("Khana").items([
            // Not the command for updates, because that one also installs.
            MenuItem::action("Check for Updates…", LookForUpdate),
            MenuItem::separator(),
            MenuItem::action("Settings…", Run(Command::Settings)),
            MenuItem::separator(),
            MenuItem::action("Quit Khana", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open Project…", Run(Command::Open)),
            MenuItem::action("Close Project", Run(Command::CloseProject)),
            MenuItem::separator(),
            MenuItem::action("Go to File…", Run(Command::Files)),
            MenuItem::action("Close File Tab", Run(Command::CloseTab)),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Edit This File", Run(Command::Edit)),
        ]),
        Menu::new("Review").items([
            MenuItem::action("Next Change", Run(Command::Next)),
            MenuItem::action("Previous Change", Run(Command::Previous)),
            MenuItem::action("Mark File as Viewed", Run(Command::Viewed)),
            MenuItem::action("Follow the Agent", Run(Command::Follow)),
        ]),
        Menu::new("View").items([
            MenuItem::action("Unified", Run(Command::Unified)),
            MenuItem::action("Side by Side", Run(Command::Split)),
            MenuItem::action("Code", Run(Command::Code)),
            MenuItem::separator(),
            MenuItem::action("Larger Text", Run(Command::Larger)),
            MenuItem::action("Smaller Text", Run(Command::Smaller)),
        ]),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize), MenuItem::action("Zoom", Zoom)]),
    ]
}

/// Fonts and colours every window needs.
pub fn prepare(cx: &mut App) {
    let fonts: [&'static [u8]; 5] = [
        include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
        include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
        include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
        include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
        include_bytes!("../../assets/fonts/JetBrainsMono-Medium.ttf"),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts.map(Into::into).into()) {
        eprintln!("khana: the fonts did not load: {error:#}");
    }
    cx.set_global(Look { theme: ThemeId::default(), text: CODE_SIZE });
}

/// Opens the window, with the project folders given on the command line.
pub fn launch(paths: Vec<PathBuf>, first: Option<First>, cx: &mut App) {
    prepare(cx);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let data = store::folder();
    let bounds = match store::load::<Session>(&data.join("session.json")).window {
        Some([x, y, width, height]) => Bounds::new(point(px(x), px(y)), size(px(width), px(height))),
        None => Bounds::centered(None, size(px(1440.), px(900.)), cx),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Khana".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(13.), px(23.))),
        }),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(960.), px(640.))),
        app_id: Some("khana".into()),
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    };
    let window = cx.open_window(options, move |window, cx| {
        let khana = cx.new(|cx| {
            let mut khana = Khana::new(data, true, window, cx);
            for path in &paths {
                khana.add_project(path, window, cx);
            }
            khana
        });
        // After the settings have been read, because the menus show the keys.
        cx.set_menus(menus());
        window.on_window_should_close(cx, {
            let khana = khana.clone();
            move |window, cx| {
                khana.update(cx, |khana, cx| {
                    khana.ask_to_end(window, cx, |_, window, _| window.remove_window());
                });
                false
            }
        });
        khana
    });
    cx.spawn(async move |cx| {
        let window = window.await?;
        let Some(first) = first else { return Ok(()) };
        while let Ok(paths) = first.asked.recv().await {
            window.update(cx, |khana, window, cx| {
                for path in &paths {
                    khana.add_project(path, window, cx);
                }
                window.activate_window();
                cx.activate(true);
            })?;
        }
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}
