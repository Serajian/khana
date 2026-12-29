//! The rail of buttons on the left and the panel next to it.

use std::rc::Rc;

use gpui::accesskit::{Role, Toggled};
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ScrollStrategy,
    Window, div, prelude::*, px, relative, uniform_list,
};

use super::bottom::Bottom;
use super::kit::{
    button, checkbox, icon, icon_button, line, not_yet, note, primary, quiet_checkbox, segments, select, tap,
    theme, tip,
};
use super::menu::{Item, item};
use super::project::{Project, Sort};
use super::{Act, Command, Khana, Side, counted};
use crate::core::git::{Base, Status};
use crate::core::review::Viewed;
use crate::core::syntax::{Symbol, SymbolKind};
use crate::core::tree::Node;
use crate::icons::Icon;
use crate::theme::Theme;
use crate::ui::code::Want;

/// Height of a row of the tree with the space below it.
const TREE_ROW: f32 = 29.;

pub fn status_letter(status: Status) -> &'static str {
    match status {
        Status::Modified => "M",
        Status::Added => "A",
        Status::Deleted => "D",
        Status::Renamed => "R",
    }
}

pub fn status_color(status: Status, t: &Theme) -> gpui::Rgba {
    match status {
        Status::Modified => t.modified,
        Status::Added => t.added,
        Status::Deleted => t.removed,
        Status::Renamed => t.accent,
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn folder_name(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |it| it.0)
}

/// The last folders of a path that leave room for a name behind them. They say more than the first
/// ones, which many paths share.
fn tail(path: &str) -> String {
    let mut rest = path;
    while rest.len() > 15
        && let Some((_, below)) = rest.split_once('/')
    {
        rest = below;
    }
    if rest == path { path.into() } else { format!("…/{rest}") }
}

/// Two letters for the kind of a file.
fn badge(name: &str, t: &Theme) -> (&'static str, gpui::Rgba) {
    let end = name.rsplit('.').next().unwrap_or("");
    match (name, end) {
        ("go.mod" | "go.sum", _) => ("GO", t.muted),
        ("Dockerfile", _) => ("DO", t.function),
        ("Makefile" | "makefile", _) => ("MK", t.muted),
        (_, "go") => ("GO", t.function),
        (_, "ts" | "mts" | "cts") => ("TS", t.function),
        (_, "tsx") => ("TX", t.function),
        (_, "js" | "mjs" | "cjs") => ("JS", t.kind),
        (_, "jsx") => ("JX", t.kind),
        (_, "rs") => ("RS", t.modified),
        (_, "py" | "pyi") => ("PY", t.function),
        (_, "kt" | "kts") => ("KT", t.keyword),
        (_, "java") => ("JV", t.modified),
        (_, "tf" | "tfvars" | "hcl") => ("TF", t.keyword),
        (_, "proto") => ("PB", t.string),
        (_, "sql") => ("DB", t.kind),
        (_, "sh" | "bash" | "zsh") => ("SH", t.string),
        (_, "html" | "htm") => ("HT", t.modified),
        (_, "css" | "scss" | "less") => ("CS", t.keyword),
        (_, "json" | "jsonc") => ("{}", t.kind),
        (_, "yaml" | "yml") => ("YM", t.kind),
        (_, "toml") => ("TO", t.kind),
        (_, "md" | "markdown") => ("MD", t.muted),
        _ => ("··", t.muted),
    }
}

/// The kind of a file in front of its name.
fn kind_of(name: &str, t: &Theme) -> gpui::Div {
    let (letters, color) = badge(name, t);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(20.))
        .h(px(15.))
        .border_1()
        .border_color(color)
        .rounded(px(3.))
        .text_color(color)
        .text_size(px(9.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(letters)
}

impl Khana {
    /// The buttons that show and hide the panels.
    pub fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let left = self.current().map_or(0, |project| {
            let changes = &project.listing.scan.changes;
            changes.iter().filter(|change| project.viewed(&change.path) != Viewed::Yes).count()
        });
        let entry = |name: &'static str, shape: Icon, command: Command, on: bool, flip: Act| {
            let badge = (command == Command::Changes && left > 0).then(|| {
                div()
                    .absolute()
                    .top(px(3.))
                    .right(px(8.))
                    .min_w(px(16.))
                    .h(px(16.))
                    .px(px(4.))
                    .rounded(px(8.))
                    .bg(t.modified)
                    .text_color(t.on_modified)
                    .text_size(px(10.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(left.to_string())
            });
            tap(name, name, t)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .relative()
                .h(px(50.))
                .flex_none()
                .flex_col()
                .justify_center()
                .gap(px(3.))
                .rounded(px(8.))
                .when(on, |it| it.bg(t.sel))
                .when(!on, |it| it.hover(|style| style.bg(t.panel)))
                .tooltip(tip(self.hint(name, command)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| flip(this, window, cx)))
                .child(icon(shape).text_color(if on { t.strong } else { t.muted }))
                .child(div().text_size(px(11.)).text_color(if on { t.strong } else { t.muted }).child(name))
                .children(badge)
        };
        let side = |side: Side, name, shape, command| {
            let on = self.side == Some(side);
            let next = if on { None } else { Some(side) };
            entry(name, shape, command, on, Rc::new(move |this, window, cx| this.turn_side(next, window, cx)))
        };
        let bottom = |bottom: Bottom, name, shape, command| {
            let on = self.bottom == Some(bottom);
            let next = if on { None } else { Some(bottom) };
            entry(
                name,
                shape,
                command,
                on,
                Rc::new(move |this, window, cx| this.show_bottom(next, window, cx)),
            )
        };
        let top = [
            side(Side::Project, "Project", Icon::Project, Command::Project),
            side(Side::Changes, "Changes", Icon::Changes, Command::Changes),
            side(Side::Git, "Git", Icon::Git, Command::Git),
            side(Side::Structure, "Structure", Icon::Structure, Command::Structure),
            side(Side::Bookmarks, "Bookmarks", Icon::Bookmarks, Command::Bookmarks),
            side(Side::Pulls, "Pulls", Icon::Pulls, Command::Pulls),
        ];
        let low = [
            bottom(Bottom::Problems, "Problems", Icon::Problems, Command::Problems),
            bottom(Bottom::Terminal, "Terminal", Icon::Terminal, Command::Terminal),
        ];
        div()
            .id("rail")
            .role(Role::Navigation)
            .aria_label("Tool windows")
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(2.))
            .w(px(72.))
            .py(px(8.))
            .px(px(4.))
            .bg(t.chrome)
            .border_r_1()
            .border_color(t.border)
            .children(top)
            .child(div().flex_1())
            .children(low)
    }

    pub fn side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let side = self.side?;
        let root = self.workspace.open.clone()?;
        let title = match side {
            Side::Project => self.workspace.label(&root),
            Side::Changes => "Changes".into(),
            Side::Git => "Git".into(),
            Side::Pulls => "Pull requests".into(),
            Side::Structure => "Structure".into(),
            Side::Bookmarks => "Bookmarks".into(),
        };
        let body = match side {
            Side::Project => self.tree(window, cx)?,
            Side::Changes => self.changes(window, cx)?,
            Side::Git => self.history_panel(cx)?,
            Side::Pulls => self.pulls_panel(cx)?,
            Side::Structure => self.structure(cx)?,
            Side::Bookmarks => self.bookmarks(cx)?,
        };
        Some(
            div()
                .id("side")
                .role(Role::Complementary)
                .aria_label(title.clone())
                .flex()
                .flex_none()
                .flex_col()
                .w(px(272.))
                .bg(t.panel)
                .border_r_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .h(px(44.))
                        .pl(px(16.))
                        .pr(px(8.))
                        .child(line(title).text_color(t.strong).font_weight(gpui::FontWeight::SEMIBOLD))
                        .child(
                            icon_button(
                                "hide-side",
                                Icon::Hide,
                                28.,
                                self.hint("Hide panel", Command::SidePanel),
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.show_side(None, cx))),
                        ),
                )
                .child(body),
        )
    }

    fn tree(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let follow = std::mem::take(&mut self.tree_follow);
        let project = self.current()?;
        if let Some(error) = &project.error {
            return Some(
                note(format!("This project cannot be read: {error}"), t).mx(px(16.)).into_any_element(),
            );
        }
        if project.ready && project.nodes.is_empty() {
            return Some(note("This folder has no files.", t).mx(px(16.)).into_any_element());
        }
        if follow && let Some(at) = project.nodes.iter().position(|node| node.path == project.focus) {
            self.tree_scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        let focused = self.tree_focus.is_focused(window);
        let list = uniform_list(
            "tree",
            project.nodes.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|at| this.tree_row(at, focused, cx)).collect::<Vec<_>>()
            }),
        );
        Some(
            div()
                .id("files")
                .role(Role::Tree)
                .aria_label("Project files")
                .track_focus(&self.tree_focus)
                .on_key_down(cx.listener(Self::tree_key))
                .flex_1()
                .min_h_0()
                .px(px(8.))
                .pb(px(12.))
                .child(list.track_scroll(&self.tree_scroll).size_full())
                .into_any_element(),
        )
    }

    fn tree_row(&self, at: usize, focused: bool, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let t = theme(cx);
        let project = self.current()?;
        let node = project.nodes.get(at)?;
        let name = node.name().to_string();
        let on = project.shown.file.as_ref() == Some(&node.path);
        let gone = node.status == Some(Status::Deleted);
        let shape = match node.open {
            Some(_) => icon(Icon::Folder).text_color(t.muted).into_any_element(),
            None => kind_of(&name, t).into_any_element(),
        };
        let arrow =
            node.open.map(|open| icon(if open { Icon::Opened } else { Icon::Closed }).text_color(t.muted));
        let state = match node.status {
            Some(status) => Some((status_letter(status), status_color(status, t))),
            None => node.changed.then_some(("•", t.modified)),
        };
        let (path, menu, file) = (node.path.clone(), node.path.clone(), node.open.is_none());
        let row = div()
            .id(("row", at))
            .role(Role::TreeItem)
            .aria_label(name.clone())
            .aria_selected(on)
            .aria_level(node.depth + 1)
            .when_some(node.open, |it, open| it.aria_expanded(open))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .pr(px(8.))
            .pl(px(8. + node.depth as f32 * 14.))
            .rounded(px(6.))
            .border_1()
            .border_color(if focused && node.path == project.focus {
                t.accent
            } else {
                gpui::Rgba::default()
            })
            .cursor_pointer()
            .text_color(match () {
                _ if on => t.strong,
                _ if gone => t.muted,
                _ => t.text,
            })
            .when(on, |it| it.bg(t.sel))
            .when(!on, |it| it.hover(|style| style.bg(t.sel)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.tree_focus, cx);
                match event.click_count() {
                    2 if file => this.edit_file(&path, window, cx),
                    _ => this.activate(&path, cx),
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let items = this.file_items(&menu);
                    this.open_menu(event.position, items, window, cx);
                }),
            )
            .child(div().w(px(10.)).flex_none().children(arrow))
            .child(shape)
            .child(line(name).flex_1().when(gone, |it| it.line_through()))
            .children(state.map(|(letter, color)| {
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(letter)
            }));
        Some(div().h(px(TREE_ROW)).w_full().child(row))
    }

    /// Opens a file, or opens and closes a folder.
    fn activate(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        let folder =
            project.nodes.iter().find(|node| node.path == path).is_some_and(|node| node.open.is_some());
        if !folder {
            return self.pick(path, None, cx);
        }
        project.focus = path.into();
        if !project.shown.expanded.remove(path) {
            project.shown.expanded.insert(path.into());
        }
        project.grow_tree();
        self.remember(cx);
        cx.notify();
    }

    pub fn tree_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let press = &event.keystroke;
        if press.modifiers.modified() {
            return;
        }
        let Some(project) = self.current_mut() else { return };
        let at = project.nodes.iter().position(|node| node.path == project.focus).unwrap_or(0);
        let Some(node) = project.nodes.get(at) else { return };
        let (path, open) = (node.path.clone(), node.open);
        let last = project.nodes.len() - 1;
        let to = match press.key.as_str() {
            "down" => Some((at + 1).min(last)),
            "up" => Some(at.saturating_sub(1)),
            "home" => Some(0),
            "end" => Some(last),
            "right" if open == Some(true) => Some((at + 1).min(last)),
            "right" if open.is_none() => None,
            "left" if open != Some(true) => {
                let parent = node.parent().to_string();
                project.nodes.iter().position(|node| node.path == parent)
            }
            "right" | "left" | "enter" | "space" => {
                self.activate(&path, cx);
                self.tree_follow = true;
                return cx.stop_propagation();
            }
            _ => return,
        };
        if let Some(to) = to {
            project.focus = project.nodes[to].path.clone();
            self.tree_follow = true;
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Opens or closes a panel for somebody who wants to work in it.
    pub fn turn_side(&mut self, side: Option<Side>, window: &mut Window, cx: &mut Context<Self>) {
        match side {
            Some(Side::Changes) => self.go_changes(window, cx),
            Some(Side::Project) => {
                self.show_side(side, cx);
                window.focus(&self.tree_focus, cx);
            }
            _ => self.show_side(side, cx),
        }
    }

    /// The first change, as long as the file in front is not one.
    pub fn change_to_open(&self) -> Option<String> {
        let project = self.current().filter(|project| project.pull.is_none())?;
        let changes = project.changes(self.settings.sort);
        let open = changes.iter().any(|change| Some(&change.path) == project.shown.file.as_ref());
        changes.first().filter(|_| !open).map(|change| change.path.clone())
    }

    /// Goes to the list of changes, with a change in front, so that the arrow keys go on from there.
    pub fn go_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_side(Some(Side::Changes), cx);
        window.focus(&self.changes_focus, cx);
        if let Some(first) = self.change_to_open() {
            self.pick_change(&first, cx);
        } else {
            self.settings_view_diff();
            self.show_view(cx);
        }
        // The keys may have left the file for a folder, or for another row of the file tree.
        if let Some(project) = self.current_mut() {
            project.focus = project.shown.file.clone().unwrap_or_default();
        }
    }

    /// The keys of the list of changes.
    pub fn changes_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let sort = self.settings.sort;
        let Some(project) = self.current() else { return };
        let rows = project.rows(sort);
        let Some(last) = rows.len().checked_sub(1) else { return };
        let at = project.row_in_front(&rows);
        let open = at.and_then(|at| rows[at].open);
        // Every press shows a file. Only a closed folder is a stop, because it hides some.
        let stop = |at: &usize| rows[*at].open != Some(true);
        let to = match (event.keystroke.key.as_str(), at) {
            ("down", Some(at)) => (at + 1..=last).find(stop).unwrap_or(at),
            ("right", Some(at)) if open == Some(true) => (at + 1..=last).find(stop).unwrap_or(at),
            ("up", Some(at)) => (0..at).rev().find(stop).unwrap_or(at),
            ("down" | "up" | "home", _) => (0..=last).find(stop).unwrap_or(0),
            ("end", _) => last,
            ("left", Some(at)) if open != Some(true) && rows[at].depth > 0 => {
                rows.iter().position(|row| row.path == rows[at].parent()).unwrap_or(at)
            }
            ("left" | "right" | "enter" | "space", Some(at)) if open.is_some() => {
                let folder = rows[at].path.clone();
                self.turn_folder(&folder, cx);
                return cx.stop_propagation();
            }
            ("space", Some(_)) => {
                self.run(Command::Viewed, window, cx);
                return cx.stop_propagation();
            }
            ("enter", Some(_)) => {
                self.start_edit(window, cx);
                return cx.stop_propagation();
            }
            _ => return,
        };
        let (path, folder) = (rows[to].path.clone(), rows[to].open.is_some());
        self.tree_follow = true;
        match self.current_mut() {
            Some(project) if folder => project.focus = path,
            _ => self.pick_change(&path, cx),
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Shows what has changed in a file.
    fn pick_change(&mut self, path: &str, cx: &mut Context<Self>) {
        self.settings_view_diff();
        self.show_view(cx);
        self.pick(path, Some(Want::Hunk(0)), cx);
    }

    pub fn base_items(&self, base: Base) -> Vec<Item> {
        let choice =
            |label, it| Item { on: it == base, ..item(label, move |this, _, cx| this.set_base(it, cx)) };
        vec![
            choice("Last commit", Base::Commit),
            choice("Main branch", Base::Main),
            choice("Start of agent's work", Base::Agent),
        ]
    }

    fn changes(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let follow = std::mem::take(&mut self.tree_follow);
        let project = self.current()?;
        if let Some(error) = &project.error {
            return Some(
                note(format!("This project cannot be read: {error}"), t).mx(px(16.)).into_any_element(),
            );
        }
        if !project.ready {
            return Some(note("Reading…", t).mx(px(16.)).into_any_element());
        }
        if !project.has_git() {
            let text = "This folder has no Git repository, so there is nothing to compare with.";
            return Some(note(text, t).mx(px(16.)).into_any_element());
        }
        let listing = &project.listing;
        let base = listing.base;
        let sort = self.settings.sort;
        let changes = project.changes(sort);
        let seen = changes.iter().filter(|change| project.viewed(&change.path) == Viewed::Yes).count();
        let share = if changes.is_empty() { 0. } else { seen as f32 / changes.len() as f32 };
        let base_label = match base {
            Base::Commit => "Last commit",
            Base::Main => "Main branch",
            Base::Agent => "Start of agent's work",
        };
        let count_text =
            if base == Base::Agent { "Counting from here. Start again" } else { "Count from now" };
        let order = |label: &'static str, about: &str, it: Sort| {
            let press =
                Self::press(cx, move |this, _, cx| this.change_settings(cx, |settings| settings.sort = it));
            (label.into(), sort == it, press, Some(self.hint(about, Command::Sort)))
        };
        let sorts = [
            order("Folder", "Files in their folders", Sort::Folder),
            order("Time", "The newest edit first", Sort::Time),
        ];
        let top = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(12.))
            .px(px(8.))
            .pb(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(div().text_size(px(12.)).text_color(t.muted).child("Compare with"))
                    .child(
                        select("base", "Compare with", base_label, t)
                            .tooltip(tip(self.hint("Compare with something else", Command::Compare)))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                let items = this.base_items(base);
                                this.open_menu(event.position(), items, window, cx);
                            })),
                    ),
            )
            .child(
                button("count", count_text, t)
                    .tooltip(tip(
                        self.hint("Only changes made after this moment are listed", Command::FromNow)
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.count_from_now(cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child("Sort by")
                    .child(segments("sort", 26., false, sorts, t)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(format!("{seen} of {} files viewed", changes.len())),
                    )
                    .child(
                        div()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(t.sel)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(share)).rounded(px(2.)).bg(t.added)),
                    ),
            );
        let rows = project.rows(sort);
        let count = rows.len();
        if let Some(at) = project.row_in_front(&rows).filter(|_| follow) {
            self.changes_scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        // Only the rows on screen are made, because an agent can change thousands of files.
        let focused = self.changes_focus.is_focused(window);
        let list = uniform_list(
            "changes",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(project) = this.current() else { return Vec::new() };
                let rows = project.rows(sort);
                let front = project.row_in_front(&rows).filter(|_| focused);
                let shown = rows.get(range.clone()).unwrap_or_default();
                let row = |(row, at)| this.change_row(project, row, at, front == Some(at), cx);
                shown.iter().zip(range).filter_map(row).collect()
            }),
        );
        let empty = match listing.scan.pending {
            0 => "No changes. New edits show up here by themselves.".to_string(),
            pending => {
                let files = counted(pending, "file is", "files are");
                format!("Nothing is left to review here. {files} not committed yet.")
            }
        };
        Some(
            div()
                .id("changed-files")
                .when(sort == Sort::Folder, |it| it.role(Role::Tree).aria_label("Changed files"))
                .track_focus(&self.changes_focus)
                .on_key_down(cx.listener(Self::changes_key))
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .px(px(8.))
                .pb(px(12.))
                .child(top)
                .when(count == 0, |it| it.child(note(empty, t)))
                .when(count > 0, |it| it.child(list.track_scroll(&self.changes_scroll).flex_1().min_h_0()))
                .when(listing.scan.pending > 0, |it| it.child(self.commit_box(project, cx)))
                .into_any_element(),
        )
    }

    /// A folder of the changes.
    fn folder_row(
        &self,
        project: &Project,
        row: &Node,
        at: usize,
        open: bool,
        front: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = theme(cx);
        let (seen, all) = project.seen_in(&row.path);
        let about = format!("{}: {seen} of {} viewed", row.path, counted(all, "file", "files"));
        let (above, name) =
            row.name().rsplit_once('/').map_or(("", row.name()), |(above, name)| (above, name));
        let above = (!above.is_empty())
            .then(|| line(format!("{}/", tail(above))).text_ellipsis_start().text_color(t.muted));
        let (path, menu) = (row.path.clone(), row.path.clone());
        let row = div()
            .id(("folder", at))
            .role(Role::TreeItem)
            .aria_label(about.clone())
            .aria_level(row.depth + 1)
            .aria_expanded(open)
            .tooltip(tip(about))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .pr(px(8.))
            .pl(px(8. + row.depth as f32 * 14.))
            .rounded(px(6.))
            .border_1()
            .border_color(if front { t.accent } else { gpui::Rgba::default() })
            .cursor_pointer()
            .hover(|style| style.bg(t.sel))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.changes_focus, cx);
                this.turn_folder(&path, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let items = this.file_items(&menu);
                    this.open_menu(event.position, items, window, cx);
                }),
            )
            .child(icon(if open { Icon::Opened } else { Icon::Closed }).text_color(t.muted))
            .child(icon(Icon::Folder).text_color(t.muted))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .children(above)
                    .child(line(name.to_string()).flex_none().max_w_full()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.5))
                    .text_color(if seen == all { t.added } else { t.muted })
                    .child(format!("{seen}/{all}")),
            );
        div().h(px(TREE_ROW)).w_full().child(row).into_any_element()
    }

    /// A row of the list of changes. By time it says in which folder a file is, and in the tree the
    /// rows above it do.
    fn change_row(
        &self,
        project: &Project,
        row: &Node,
        at: usize,
        front: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(open) = row.open {
            return Some(self.folder_row(project, row, at, open, front, cx));
        }
        let t = theme(cx);
        let tree = self.settings.sort == Sort::Folder;
        let change = project.change(&row.path)?;
        let path = &change.path;
        let on = project.shown.file.as_ref() == Some(path);
        let viewed = project.viewed(path);
        let seen = viewed == Viewed::Yes;
        let name = row.name().to_string();
        let (tick, pick, menu) = (path.clone(), path.clone(), path.clone());
        let mark = if seen { "Mark as not viewed" } else { "Mark as viewed" };
        let mark = if on { self.hint(mark, Command::Viewed) } else { mark.into() };
        let (id, label) = (("viewed", at), format!("Viewed: {name}"));
        let check = if tree { quiet_checkbox(id, label, seen, t) } else { checkbox(id, label, seen, t) };
        let check = check
            .tooltip(tip(mark))
            .on_click(cx.listener(move |this, _, _, cx| this.set_viewed(&tick, !seen, cx)));
        let press = tap(("change", at), name.clone(), t)
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(if tree { 6. } else { 8. }))
            .text_color(match () {
                _ if seen && tree => t.faint,
                _ if seen => t.muted,
                _ if tree && !on => t.text,
                _ => t.strong,
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.changes_focus, cx);
                match event.click_count() {
                    2 => this.edit_file(&pick, window, cx),
                    _ => this.pick_change(&pick, cx),
                }
            }));
        let letter = div()
            .w(px(12.))
            .flex_none()
            .text_right()
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(status_color(change.status, t))
            .child(status_letter(change.status));
        let gone = change.status == Status::Deleted;
        let shell = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(8.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(if front { t.accent } else { gpui::Rgba::default() })
            .when(on, |it| it.bg(t.sel))
            .when(!on, |it| it.hover(|style| style.bg(t.sel)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let items = this.file_items(&menu);
                    this.open_menu(event.position, items, window, cx);
                }),
            );
        if tree {
            let again = (viewed == Viewed::Again)
                .then(|| div().flex_none().text_size(px(11.)).text_color(t.modified).child("Again"));
            let was = change.from.as_ref().map(|from| format!(", was {from}")).unwrap_or_default();
            let since = if again.is_some() { ", changed again after you viewed it" } else { "" };
            let row = shell
                .id(("file", at))
                .role(Role::TreeItem)
                .aria_label(name.clone())
                .aria_level(row.depth + 1)
                .aria_selected(on)
                .h(px(28.))
                .gap(px(6.))
                .pl(px(8. + row.depth as f32 * 14.))
                .child(
                    press
                        .tooltip(tip(format!("{path}{was}{since}")))
                        .child(div().w(px(10.)).flex_none())
                        .child(kind_of(&name, t))
                        .child(line(name).flex_1().when(gone, |it| it.line_through()))
                        .children(again)
                        .child(letter),
                )
                .child(check);
            return Some(div().h(px(TREE_ROW)).w_full().child(row).into_any_element());
        }
        let (below, color) = match (viewed, &change.from) {
            (Viewed::Again, _) => ("Changed again".to_string(), t.modified),
            (_, Some(from)) => (format!("was {from}"), t.muted),
            _ => (folder_name(path).to_string(), t.muted),
        };
        let counts = div()
            .flex()
            .flex_none()
            .gap(px(5.))
            .text_size(px(11.5))
            .font_weight(gpui::FontWeight::NORMAL)
            .child(div().text_color(t.added).child(format!("+{}", change.added)))
            .child(div().text_color(t.removed).child(format!("−{}", change.removed)));
        let names = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .line_height(relative(1.3))
            .gap(px(2.))
            .child(line(name).max_w_full().when(gone, |it| it.line_through()))
            .when(!below.is_empty(), |it| {
                it.child(line(below).max_w_full().text_size(px(11.)).text_color(color))
            });
        let row = shell.h(px(46.)).child(check).child(press.child(names).child(counts).child(letter));
        Some(row.into_any_element())
    }

    fn commit_box(&self, project: &Project, cx: &Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let ready = !project.message.read(cx).text().trim().is_empty() && !project.busy;
        let label = format!("Commit {}", counted(project.listing.scan.pending, "file", "files"));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(8.))
            .mt(px(14.))
            .mx(px(8.))
            .pt(px(14.))
            .border_t_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(div().text_size(px(12.)).text_color(t.muted).child("Commit message"))
                    .child(field_box(t).child(project.message.clone())),
            )
            .child(
                if ready { primary("commit", label, t) } else { not_yet("commit", label, t) }
                    .tooltip(tip(
                        self.hint("Commit every file that differs from the last commit", Command::Commit)
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.commit(cx))),
            )
    }

    /// What the file in front defines.
    fn structure(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let project = self.current()?;
        let document = project.front_document();
        let about = match (&project.shown.file, document) {
            (_, Some(document)) if document.outline.is_empty() => {
                format!("Nothing to outline in {}", file_name(&document.path))
            }
            (_, Some(document)) => format!("In {}", file_name(&document.path)),
            (None, None) => "Open a file to see its outline".into(),
            (Some(path), None) => format!("In {}", file_name(path)),
        };
        let count = document.map_or(0, |document| document.outline.len());
        let rows = uniform_list(
            "outline",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let document = this.current().and_then(|project| project.front_document());
                let symbols = document.map_or(&[][..], |document| &document.outline);
                let symbols = range.filter_map(|at| Some((at, symbols.get(at)?)));
                symbols.map(|(at, symbol)| symbol_row(at, symbol, cx)).collect::<Vec<_>>()
            }),
        );
        Some(
            div()
                .id("structure")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .px(px(8.))
                .pb(px(12.))
                .child(div().mx(px(8.)).mb(px(8.)).text_size(px(12.)).text_color(t.muted).child(about))
                .child(rows.flex_1())
                .into_any_element(),
        )
    }

    fn bookmarks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let project = self.current()?;
        let marks = project.shown.marks.iter().enumerate().map(|(at, mark)| {
            let label = format!("{}:{}", file_name(&mark.path), mark.line + 1);
            let (path, row) = (mark.path.clone(), mark.line);
            tap(("mark", at), label.clone(), t)
                .flex_col()
                .items_start()
                .gap(px(3.))
                .p(px(8.))
                .rounded(px(6.))
                .hover(|style| style.bg(t.sel))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(&path, Some(Want::Line(row)), cx)))
                .child(div().child(label))
                .child(
                    line(mark.text.clone())
                        .max_w_full()
                        .font_family(super::kit::CODE_FONT)
                        .text_size(px(11.5))
                        .text_color(t.muted),
                )
        });
        let key = self.settings.keys.text(Command::Bookmark);
        let hint = match key.is_empty() {
            true => "Run “Bookmark this change” from the command palette to add or remove one.".to_string(),
            false => format!("Press {key} on a change to add or remove a bookmark."),
        };
        Some(
            div()
                .id("marks")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(8.))
                .pb(px(12.))
                .children(marks)
                .child(note(hint, t).text_size(px(12.)))
                .into_any_element(),
        )
    }
}

fn symbol_row(at: usize, symbol: &Symbol, cx: &Context<Khana>) -> impl IntoElement + use<> {
    let t = theme(cx);
    let (letter, color) = match symbol.kind {
        SymbolKind::Function => ("f", t.function),
        SymbolKind::Type => ("T", t.kind),
        SymbolKind::Value => ("v", t.keyword),
    };
    let row = symbol.line;
    let go = move |this: &mut Khana, _: &ClickEvent, _: &mut Window, cx: &mut Context<Khana>| {
        this.follow = false;
        this.code.update(cx, |code, cx| code.go(Want::Line(row), cx));
        cx.notify();
    };
    tap(("symbol", at), symbol.name.clone(), t)
        .gap(px(10.))
        .w_full()
        .h(px(30.))
        .px(px(8.))
        .rounded(px(6.))
        .hover(|style| style.bg(t.sel))
        .on_click(cx.listener(go))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(18.))
                .rounded(px(4.))
                .bg(t.sel)
                .text_color(color)
                .font_family(super::kit::CODE_FONT)
                .text_size(px(11.))
                .child(letter),
        )
        .child(line(symbol.name.clone()).flex_1())
        .child(div().text_size(px(11.)).text_color(t.muted).child((row + 1).to_string()))
}

/// The frame around a text field.
pub fn field_box(t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(8.))
        .border_1()
        .border_color(t.border)
        .rounded(px(6.))
        .bg(t.bg)
        .text_color(t.text)
}

#[cfg(test)]
mod tests {
    use super::tail;

    #[test]
    fn a_long_path_keeps_its_last_folders() {
        assert_eq!(tail("adapters/driven"), "adapters/driven");
        assert_eq!(tail("core/domain/reference"), "…/reference");
        assert_eq!(tail("one_folder_with_a_long_name"), "one_folder_with_a_long_name");
    }
}
