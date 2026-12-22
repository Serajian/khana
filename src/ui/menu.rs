//! Small menus: options of a project or a group, and lists to choose from.

use std::path::Path;
use std::rc::Rc;

use gpui::accesskit::Role;
use gpui::{
    ClipboardItem, Context, FocusHandle, IntoElement, KeyDownEvent, Pixels, Point, ScrollHandle,
    SharedString, Window, anchored, div, prelude::*, px,
};

use super::kit::{icon, line, shadow, theme};
use super::{Act, Command, Khana, Popup};
use crate::core::git::Status;
use crate::core::review::Viewed;
use crate::core::workspace::Slot;
use crate::icons::Icon;

pub struct Item {
    pub label: SharedString,
    /// The choice in use, in a list of choices.
    pub on: bool,
    /// The keys that do the same.
    pub key: SharedString,
    pub act: Act,
}

pub struct Menu {
    at: Point<Pixels>,
    items: Vec<Item>,
    index: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

pub fn item(
    label: impl Into<SharedString>,
    act: impl Fn(&mut Khana, &mut Window, &mut Context<Khana>) + 'static,
) -> Item {
    Item { label: label.into(), on: false, key: SharedString::default(), act: Rc::new(act) }
}

impl Khana {
    pub fn open_menu(
        &mut self,
        at: Point<Pixels>,
        items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if items.is_empty() {
            return;
        }
        let focus = cx.focus_handle();
        // After the click that opened the menu has given the focus away.
        window.defer(cx, {
            let focus = focus.clone();
            move |window, cx| window.focus(&focus, cx)
        });
        let index = items.iter().position(|item| item.on).unwrap_or(0);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(index);
        self.popup = Some(Popup::Menu(Menu { at, items, index, focus, scroll }));
        cx.notify();
    }

    /// The keys of a command, when `root` is the project they work on.
    fn key_here(&self, root: &Path, command: Command) -> SharedString {
        if self.is_open(root) { self.settings.keys.text(command).into() } else { SharedString::default() }
    }

    /// Options of a file or a folder of the open project.
    pub fn file_items(&self, path: &str) -> Vec<Item> {
        let Some(project) = self.current() else { return Vec::new() };
        let front = project.pull.is_none() && project.shown.file.as_deref() == Some(path);
        let key = |command: Command| -> SharedString {
            if front { self.settings.keys.text(command).into() } else { SharedString::default() }
        };
        let file = project.nodes.iter().find(|node| node.path == path).is_none_or(|node| node.open.is_none());
        let change = project.change(path);
        let gone = change.is_some_and(|change| change.status == Status::Deleted);
        let mut items = Vec::new();
        if file && !gone {
            let to = path.to_string();
            let edit = item("Edit", move |this, window, cx| this.edit_file(&to, window, cx));
            items.push(Item { key: key(Command::Edit), ..edit });
        }
        if change.is_some() {
            let (to, viewed) = (path.to_string(), project.viewed(path) == Viewed::Yes);
            let label = if viewed { "Mark as not viewed" } else { "Mark as viewed" };
            let mark = item(label, move |this, _, cx| this.set_viewed(&to, !viewed, cx));
            items.push(Item { key: key(Command::Viewed), ..mark });
        }
        let name = path.to_string();
        items.push(item("Copy path", move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
        }));
        if !gone {
            let place = project.root.join(path);
            let label = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in file manager" };
            items.push(item(label, move |_, _, cx| cx.reveal_path(&place)));
        }
        items
    }

    /// Options of a project that is not in a group.
    pub fn project_items(&self, root: &Path) -> Vec<Item> {
        let own = self.workspace.slot_of(root);
        let mut items = Vec::new();
        for (slot, it) in self.workspace.slots.iter().enumerate() {
            let Slot::Group { name, projects, .. } = it else { continue };
            if Some(slot) != own {
                let (root, target) = (root.to_path_buf(), projects[0].clone());
                items.push(item(format!("Move to group: {name}"), move |this, window, cx| {
                    this.join(&root, &target, window, cx);
                }));
            }
        }
        let key = self.key_here(root, Command::CloseProject);
        let root = root.to_path_buf();
        let close = item("Close project", move |this, window, cx| this.close_project(&root, window, cx));
        items.push(Item { key, ..close });
        items
    }

    /// Options of a project in a group.
    pub fn member_items(&self, root: &Path) -> Vec<Item> {
        let own = root.to_path_buf();
        let out = item("Move out of group", move |this, _, cx| this.move_out(&own, cx));
        let mut items = vec![Item { key: self.key_here(root, Command::MoveOut), ..out }];
        items.extend(self.project_items(root));
        items
    }

    pub fn group_items(&self, slot: usize) -> Vec<Item> {
        let key = |command: Command| {
            let open = self.workspace.open.as_ref().filter(|it| self.workspace.slot_of(it) == Some(slot));
            open.map(|root| self.key_here(root, command)).unwrap_or_default()
        };
        let rename = item("Rename group", move |this, window, cx| this.start_rename(slot, window, cx));
        let ungroup = item("Ungroup, keep projects open", move |this, _, cx| this.ungroup(slot, cx));
        vec![Item { key: key(Command::Rename), ..rename }, Item { key: key(Command::Ungroup), ..ungroup }]
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup::Menu(menu)) = &self.popup else { return };
        let act = menu.items[index].act.clone();
        self.close_popup(window, cx);
        act(self, window, cx);
    }

    fn menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup::Menu(menu)) = &mut self.popup else { return };
        let count = menu.items.len();
        match event.keystroke.key.as_str() {
            "down" | "tab" => menu.index = (menu.index + 1) % count,
            "up" => menu.index = (menu.index + count - 1) % count,
            "enter" | "space" => {
                let index = menu.index;
                self.choose(index, window, cx);
            }
            _ => return,
        }
        if let Some(Popup::Menu(menu)) = &self.popup {
            menu.scroll.scroll_to_item(menu.index);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub fn menu_view(&self, menu: &Menu, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let list = menu.items.iter().any(|item| item.on);
        let rows = menu.items.iter().enumerate().map(|(index, item)| {
            div()
                .id(index)
                .role(Role::MenuItem)
                .aria_label(item.label.clone())
                .flex()
                .items_center()
                .justify_between()
                .flex_none()
                .gap(px(8.))
                .h(px(34.))
                .px(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(index == menu.index, |it| it.bg(t.sel))
                .hover(|style| style.bg(t.sel))
                .on_click(cx.listener(move |this, _, window, cx| this.choose(index, window, cx)))
                .child(line(item.label.clone()))
                .when(!item.key.is_empty(), |it| {
                    let key = div().flex_none().text_size(px(11.5)).text_color(t.muted);
                    it.child(key.child(item.key.clone()))
                })
                .when(list && item.on, |it| it.child(icon(Icon::Check).text_color(t.accent)))
        });
        let menu_box = div()
            .id("menu")
            .role(Role::Menu)
            .track_focus(&menu.focus)
            .on_key_down(cx.listener(Self::menu_key))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.close_popup(window, cx);
                cx.stop_propagation();
            }))
            .occlude()
            .flex()
            .flex_col()
            // A repository can have more branches than the window has room for.
            .max_h(px(420.))
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .min_w(px(232.))
            .max_w(px(440.))
            .p(px(6.))
            .border_1()
            .border_color(t.border)
            .rounded(px(10.))
            .bg(t.raised)
            .shadow(shadow(12., 32., 0.35))
            .children(rows);
        anchored().position(menu.at).snap_to_window_with_margin(px(8.)).child(menu_box)
    }
}
