//! The top row: project tabs, their groups and the main buttons.

use std::path::{Path, PathBuf};

use gpui::accesskit::Toggled;
use gpui::{
    Bounds, ClickEvent, Context, CursorStyle, Decorations, Entity, Focusable, HitboxBehavior, IntoElement,
    MouseButton, Pixels, Point, Render, ResizeEdge, SharedString, Size, Window, canvas, div, point,
    prelude::*, px,
};

use super::editor::{Editor, EditorEvent};
use super::kit::{dot, icon, line, tap, theme, tip};
use super::{Command, Khana, Rename, counted};
use crate::core::workspace::Slot;
use crate::icons::Icon;

/// With more tabs than this they get smaller.
const ROOMY: usize = 7;
/// How close to the edge of the window the mouse has to be to resize it.
const EDGE: f32 = 5.;

/// A project tab of the top row that is being dragged.
struct TopDrag(PathBuf);
/// A project of a group that is being dragged.
struct SubDrag(PathBuf);

struct DragLabel(SharedString);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .px(px(12.))
            .py(px(7.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.accent)
            .bg(t.raised)
            .text_color(t.strong)
            .text_size(px(13.))
            .font_family(super::kit::UI_FONT)
            .child(self.0.clone())
    }
}

impl Khana {
    /// What a button does, with the keys that do the same.
    pub fn hint(&self, text: &str, command: Command) -> String {
        with_key(text, self.settings.keys.text(command))
    }

    pub fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let mac = cfg!(target_os = "macos");
        let keys = &self.settings.keys;
        let search = if keys.jetbrains() { "Search everywhere" } else { "Command palette" };
        let square = |id: &'static str, label: &'static str| {
            tap(id, label, t)
                .relative()
                .size(px(40.))
                .flex_none()
                .justify_center()
                .rounded(px(10.))
                .border_1()
                .border_color(t.border)
                .bg(t.panel)
                .text_color(t.text)
        };
        let count = self.notes.len();
        let badge = (count > 0).then(|| {
            div()
                .absolute()
                .top(px(-6.))
                .right(px(-6.))
                .min_w(px(17.))
                .h(px(17.))
                .px(px(4.))
                .rounded(px(9.))
                .bg(t.accent)
                .text_color(t.on_accent)
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(count.to_string())
        });
        div()
            .id("header")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(60.))
            .px(px(12.))
            // The three buttons of a Mac window are here, but not in full screen.
            .when(mac && !window.is_fullscreen(), |it| it.pl(px(78.)))
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 1 {
                    window.start_window_move();
                }
            })
            .on_click(|event, window, _| {
                if event.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
            .child(self.project_tabs(cx))
            .child(
                square("add-project", "Add project")
                    .border_dashed()
                    .bg(t.chrome)
                    .hover(|style| style.bg(t.sel))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .tooltip(tip(self.hint("Open a project folder", Command::Open)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_folder(window, cx)))
                    .child(icon(Icon::Add).text_color(t.muted)),
            )
            .child(div().w(px(1.)).h(px(28.)).mx(px(2.)).flex_none().bg(t.border))
            .child(
                square("search", search)
                    .w_auto()
                    .px(px(10.))
                    .gap(px(8.))
                    .hover(|style| style.bg(t.sel))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .tooltip(tip(self.hint(search, Command::Palette)))
                    .on_click(cx.listener(|this, _, window, cx| this.run(Command::Palette, window, cx)))
                    .child(icon(Icon::Search).text_color(t.text))
                    .child(div().text_color(t.muted).whitespace_nowrap().child(keys.text(Command::Palette))),
            )
            .child(
                square("follow", "Follow")
                    .w_auto()
                    .px(px(12.))
                    .gap(px(8.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .aria_toggled(if self.follow { Toggled::True } else { Toggled::False })
                    .hover(|style| if self.follow { style.opacity(0.9) } else { style.bg(t.sel) })
                    .when(self.follow, |it| it.bg(t.accent).border_color(t.accent).text_color(t.on_accent))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .tooltip(tip(with_key(
                        "Open each file as the agent edits it",
                        keys.text(Command::Follow),
                    )))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_follow(cx)))
                    .child(icon(Icon::Follow).text_color(if self.follow { t.on_accent } else { t.text }))
                    .child("Follow"),
            )
            .child(
                // A border is drawn over what is inside it, so the badge sits next to the button.
                div()
                    .relative()
                    .flex_none()
                    .child(
                        square("bell", "Notifications")
                            .aria_label(format!("Notifications, {count} new"))
                            .hover(|style| style.bg(t.sel))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .tooltip(tip(self.hint("Notifications", Command::Notifications)))
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.run(Command::Notifications, window, cx)
                                }),
                            )
                            .child(icon(Icon::Bell).text_color(t.text)),
                    )
                    .children(badge),
            )
            .child(
                square("settings", "Settings")
                    .aria_toggled(if self.settings_open { Toggled::True } else { Toggled::False })
                    .when(self.settings_open, |it| it.bg(t.sel))
                    .hover(|style| style.bg(t.sel))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .tooltip(tip(with_key("Settings", keys.text(Command::Settings))))
                    .on_click(cx.listener(|this, _, window, cx| this.run(Command::Settings, window, cx)))
                    .child(icon(Icon::Settings).text_color(t.text)),
            )
            .children(self.window_buttons(window, cx))
    }

    /// Linux windows that draw their own frame need their own buttons.
    fn window_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        if cfg!(target_os = "macos") || !matches!(window.window_decorations(), Decorations::Client { .. }) {
            return None;
        }
        let round = |id: &'static str, label: &'static str, shape: Icon| {
            tap(id, label, t)
                .size(px(24.))
                .flex_none()
                .justify_center()
                .rounded(px(12.))
                .bg(t.sel)
                .hover(|style| style.bg(t.border))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(shape).text_color(t.text))
        };
        Some(
            div()
                .flex()
                .flex_none()
                .gap(px(6.))
                .pl(px(6.))
                .child(
                    round("minimize", "Minimize", Icon::Minimize)
                        .on_click(|_, window, _| window.minimize_window()),
                )
                .child(
                    round("maximize", "Maximize", Icon::Maximize)
                        .on_click(|_, window, _| window.zoom_window()),
                )
                .child(round("close", "Close window", Icon::CloseWindow).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.ask_first(&this.roots(), window, cx, |_, window, _| window.remove_window());
                    },
                ))),
        )
    }

    fn project_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let slots = &self.workspace.slots;
        let tabs =
            (0..slots.len()).map(|slot| self.project_tab(slot, cx).into_any_element()).collect::<Vec<_>>();
        div()
            .id("projects")
            .role(gpui::accesskit::Role::TabList)
            .aria_label("Projects")
            .flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .py(px(6.))
            .rounded(px(10.))
            .items_center()
            .overflow_x_scroll()
            .track_scroll(&self.projects_scroll)
            .drag_over::<SubDrag>(|style, _, _, _| style.bg(t.sel))
            .on_drop(cx.listener(|this, drag: &SubDrag, _, cx| this.move_out(&drag.0, cx)))
            .children(tabs)
    }

    /// Name and state of a project, for its tab.
    fn state_of(&self, root: &Path) -> (String, bool, usize) {
        let note = self.notes.iter().find(|note| note.root == root);
        let Some(project) = self.projects.get(root) else { return (String::new(), false, 0) };
        let count = project.listing.scan.changes.len();
        let text = match (project.working, project.agent, note) {
            _ if project.error.is_some() => "Cannot be read".into(),
            _ if !project.ready => "Reading…".into(),
            (true, Some(agent), _) => format!("{agent} working"),
            (true, None, _) => "Files are changing".into(),
            (_, _, Some(note)) => {
                note.agent.map_or("Agent finished".into(), |agent| format!("{agent} finished"))
            }
            _ if !project.has_git() => "No Git".into(),
            _ if count > 0 => format!("{count} changed"),
            _ => "No changes".into(),
        };
        (text, note.is_some(), count)
    }

    fn project_tab(&self, slot: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let roomy = self.workspace.slots.len() <= ROOMY;
        let (name, meta, group) = match &self.workspace.slots[slot] {
            Slot::Project(root) => (self.workspace.label(root), self.state_of(root).0, false),
            Slot::Group { name, projects, .. } => {
                (name.clone(), counted(projects.len(), "project", "projects"), true)
            }
        };
        let projects = self.workspace.slots[slot].projects();
        let states: Vec<_> = projects.iter().map(|root| self.state_of(root)).collect();
        let mark = match () {
            _ if states.iter().any(|state| state.1) => Some(t.accent),
            _ if states.iter().any(|state| state.2 > 0) => Some(t.modified),
            _ => None,
        };
        let on = self.workspace.open.as_ref().is_some_and(|open| projects.contains(open));
        let first = projects[0].clone();
        let target = first.clone();
        let help = match group {
            true => format!("{name}. Drop a project here to add it. Right-click for options."),
            false => format!(
                "{}. Drag onto another project to group them. Right-click for options.",
                first.display()
            ),
        };
        let help = format!("{help}\n{}", self.hint("Next project", Command::NextProject));
        let close = (on && !group).then(|| {
            let root = first.clone();
            super::kit::icon_button(
                ("close-project", slot),
                Icon::Close,
                24.,
                self.hint(&format!("Close {name}"), Command::CloseProject),
                t,
            )
            .mr(px(-6.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_project(&root, window, cx);
            }))
        });
        tap(("project", slot), format!("{name}, {meta}"), t)
            .role(gpui::accesskit::Role::Tab)
            .aria_selected(on)
            .relative()
            .flex_1()
            .min_w(px(if roomy { 120. } else { 92. }))
            .h(px(46.))
            .px(px(if roomy { 12. } else { 10. }))
            .gap(px(9.))
            .rounded(px(10.))
            .border_1()
            .border_color(if on { t.border } else { gpui::Rgba::default() })
            .when(on, |it| it.bg(t.tab))
            .when(!on, |it| it.hover(|style| style.bg(t.panel)))
            .text_color(if on { t.strong } else { t.muted })
            .drag_over::<TopDrag>({
                let target = target.clone();
                move |style, drag, _, _| {
                    if drag.0 == target {
                        style
                    } else {
                        style.bg(t.sel).border_color(t.accent).border_dashed()
                    }
                }
            })
            .on_drop(
                cx.listener(move |this, drag: &TopDrag, window, cx| this.join(&drag.0, &target, window, cx)),
            )
            .when(!group, |it| {
                let label: SharedString = name.clone().into();
                it.on_drag(TopDrag(first.clone()), move |_, _, _, cx| cx.new(|_| DragLabel(label.clone())))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let root = first.clone();
                    move |this, event: &gpui::MouseDownEvent, window, cx| {
                        let items = if group { this.group_items(slot) } else { this.project_items(&root) };
                        this.open_menu(event.position, items, window, cx);
                    }
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let Some(slot) = this.workspace.slots.get(slot) else { return };
                let root = match slot {
                    Slot::Project(root) => root.clone(),
                    Slot::Group { projects, last, .. } => projects[*last].clone(),
                };
                this.go_project(&root, cx);
            }))
            .tooltip(tip(help))
            .when(group, |it| it.child(icon(Icon::Group).text_color(if on { t.strong } else { t.muted })))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        line(name)
                            .text_size(px(if roomy { 14. } else { 13. }))
                            .line_height(px(18.))
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .when(roomy, |it| {
                        it.child(line(meta).text_size(px(11.)).line_height(px(14.)).text_color(t.muted))
                    }),
            )
            .children(mark.map(|color| match roomy {
                true => dot(8., color),
                false => dot(7., color).absolute().top(px(5.)).right(px(5.)),
            }))
            .children(close)
    }

    /// The projects of the open group.
    pub fn group_row(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let slot = self.workspace.slot_of(self.workspace.open.as_ref()?)?;
        let Slot::Group { name, projects, .. } = &self.workspace.slots[slot] else { return None };
        let title = match self.rename.as_ref().filter(|rename| rename.slot == slot) {
            Some(rename) => div()
                .flex()
                .items_center()
                .w(px(140.))
                .h(px(32.))
                .px(px(10.))
                .border_1()
                .border_color(t.accent)
                .rounded(px(6.))
                .bg(t.bg)
                .child(rename.editor.clone())
                .into_any_element(),
            None => tap("group-name", format!("Rename group {name}"), t)
                .h(px(32.))
                .px(px(10.))
                .flex_none()
                .rounded(px(6.))
                .hover(|style| style.bg(t.sel))
                .text_color(t.strong)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .tooltip(tip(self.hint("Rename group", Command::Rename)))
                .on_click(cx.listener(move |this, _, window, cx| this.start_rename(slot, window, cx)))
                .child(name.clone())
                .into_any_element(),
        };
        let tabs: Vec<_> = projects
            .iter()
            .enumerate()
            .map(|(at, root)| {
                let on = self.is_open(root);
                let (state, fresh, count) = self.state_of(root);
                let label = self.workspace.label(root);
                let mark = if fresh { Some(t.accent) } else { (count > 0).then_some(t.modified) };
                let (pick, menu, drag) = (root.clone(), root.clone(), SharedString::from(label.clone()));
                let close = root.clone();
                tap(("sub", at), format!("{label}, {state}"), t)
                    .role(gpui::accesskit::Role::Tab)
                    .aria_selected(on)
                    .h(px(34.))
                    .min_w(px(132.))
                    .px(px(12.))
                    .gap(px(10.))
                    .flex_none()
                    .justify_between()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if on { t.accent } else { t.border })
                    .when(on, |it| it.bg(t.tab))
                    .when(!on, |it| it.hover(|style| style.bg(t.sel)))
                    .text_color(if on { t.strong } else { t.muted })
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .tooltip(tip(format!(
                        "{state}. Drag to the top row to take it out of the group.\n{}",
                        self.hint("Next project", Command::NextProject)
                    )))
                    .on_drag(SubDrag(root.clone()), move |_, _, _, cx| cx.new(|_| DragLabel(drag.clone())))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                            let items = this.member_items(&menu);
                            this.open_menu(event.position, items, window, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.go_project(&pick, cx)))
                    .child(label.clone())
                    .children(mark.map(|color| dot(7., color)))
                    .when(on, |it| {
                        let about = self.hint(&format!("Close {label}"), Command::CloseProject);
                        it.child(
                            super::kit::icon_button(("close-sub", at), Icon::Close, 22., about, t)
                                .mr(px(-6.))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_project(&close, window, cx);
                                })),
                        )
                    })
            })
            .collect();
        Some(
            div()
                .id("group")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(48.))
                .px(px(12.))
                .bg(t.panel)
                .border_b_1()
                .border_color(t.border)
                .overflow_x_scroll()
                .child(title)
                .child(
                    super::kit::icon_button("group-menu", Icon::More, 32., "Group options", t)
                        .mr(px(8.))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            let items = this.group_items(slot);
                            this.open_menu(event.position(), items, window, cx);
                        })),
                )
                .children(tabs),
        )
    }

    pub fn join(&mut self, project: &Path, target: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(cx);
        let made = self.workspace.join(project, target);
        self.arrive(cx);
        if let Some(slot) = made {
            self.start_rename(slot, window, cx);
        }
    }

    pub fn move_out(&mut self, project: &Path, cx: &mut Context<Self>) {
        self.leave(cx);
        self.workspace.move_out(project);
        self.arrive(cx);
    }

    pub fn ungroup(&mut self, slot: usize, cx: &mut Context<Self>) {
        self.workspace.ungroup(slot);
        self.remember(cx);
        cx.notify();
    }

    /// Does something with the group of the open project.
    pub fn run_group(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.workspace.open.clone() else { return };
        let group = |slot: &usize| matches!(self.workspace.slots[*slot], Slot::Group { .. });
        let Some(slot) = self.workspace.slot_of(&open).filter(group) else {
            let text = "This project is not in a group. Drag its tab onto another project to make one.";
            return self.fail(text, cx);
        };
        match command {
            Command::Rename => self.start_rename(slot, window, cx),
            Command::MoveOut => self.move_out(&open, cx),
            _ => self.ungroup(slot, cx),
        }
    }

    pub fn start_rename(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Slot::Group { name, projects, last }) = self.workspace.slots.get(slot) else { return };
        let (name, root) = (name.clone(), projects[*last].clone());
        if !self.workspace.open.as_ref().is_some_and(|open| projects.contains(open)) {
            self.go_project(&root, cx);
        }
        let editor: Entity<Editor> = cx.new(|cx| Editor::field("Group name", window, cx).sized(13., true));
        editor.update(cx, |editor, cx| {
            editor.set(&name, cx);
            editor.select_all(cx);
        });
        let _events = cx.subscribe_in(&editor, window, |this, _, event, window, cx| match event {
            EditorEvent::Escape => {
                this.rename = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            EditorEvent::Enter | EditorEvent::Blur => {
                let Some(rename) = this.rename.take() else { return };
                let name = rename.editor.read(cx).text().to_string();
                this.workspace.rename(rename.slot, &name);
                if matches!(event, EditorEvent::Enter) {
                    window.focus(&this.focus, cx);
                }
                this.remember(cx);
                cx.notify();
            }
            _ => {}
        });
        // After the click or the drop that brought us here has given the focus away.
        let focus = editor.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        self.rename = Some(Rename { slot, editor, _events });
        cx.notify();
    }
}

pub fn with_key(text: &str, key: String) -> String {
    if key.is_empty() { text.into() } else { format!("{text} ({key})") }
}

fn edge_at(at: Point<Pixels>, size: Size<Pixels>) -> Option<ResizeEdge> {
    let near = px(EDGE);
    let (left, right) = (at.x < near, at.x > size.width - near);
    let (top, bottom) = (at.y < near, at.y > size.height - near);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (_, true, true, _) => ResizeEdge::TopRight,
        (true, _, _, true) => ResizeEdge::BottomLeft,
        (_, true, _, true) => ResizeEdge::BottomRight,
        (true, ..) => ResizeEdge::Left,
        (_, true, ..) => ResizeEdge::Right,
        (_, _, true, _) => ResizeEdge::Top,
        (_, _, _, true) => ResizeEdge::Bottom,
        _ => return None,
    })
}

/// Lets the user resize a window that has no frame of the system around it.
pub fn resize_borders() -> impl IntoElement {
    canvas(
        |_, window, _| {
            let all = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
            let long = |vertical: bool| {
                if vertical {
                    gpui::size(px(EDGE), all.size.height)
                } else {
                    gpui::size(all.size.width, px(EDGE))
                }
            };
            [
                Bounds::new(all.origin, long(true)),
                Bounds::new(all.origin, long(false)),
                Bounds::new(point(all.right() - px(EDGE), px(0.)), long(true)),
                Bounds::new(point(px(0.), all.bottom() - px(EDGE)), long(false)),
            ]
            .map(|bounds| window.insert_hitbox(bounds, HitboxBehavior::BlockMouse))
        },
        |_, hitboxes, window, _| {
            if let Some(edge) = edge_at(window.mouse_position(), window.viewport_size()) {
                let style = match edge {
                    ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
                    ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
                    ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
                    ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
                };
                hitboxes.iter().for_each(|hitbox| window.set_cursor_style(style, hitbox));
            }
            window.on_mouse_event(|event: &gpui::MouseDownEvent, phase, window, cx| {
                let edge = edge_at(event.position, window.viewport_size());
                if let Some(edge) = edge.filter(|_| phase.capture() && event.button == MouseButton::Left) {
                    window.start_window_resize(edge);
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .size_full()
}
