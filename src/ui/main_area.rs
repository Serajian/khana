//! The middle of the window: file tabs, the toolbar of the file and the file itself.

use gpui::accesskit::Role;
use gpui::{ClickEvent, Context, Div, Entity, IntoElement, MouseButton, Window, div, prelude::*, px};

use super::code::View;
use super::editor::Editor;
use super::header::with_key;
use super::kit::{button, checkbox, icon_button, line, link, primary, segments, tap, theme, tip, zoom};
use super::side::{file_name, status_color, status_letter};
use super::{Command, Khana, base_name};
use crate::core::document::Body;
use crate::core::git::Status;
use crate::core::review::Viewed;
use crate::icons::Icon;
use crate::theme::Theme;

impl Khana {
    pub fn main_area(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let reading = self.current().is_some_and(|project| project.pull.is_some());
        let file = reading || self.current().is_some_and(|project| project.shown.file.is_some());
        let area = div().id("main").role(Role::Main).flex_1().min_w_0().flex().flex_col().bg(t.bg);
        if self.workspace.open.is_none() {
            return match &self.page {
                Some(page) => area.child(self.page_bar(page, cx)).child(self.writing(&page.editor, cx)),
                None => area.child(self.welcome(cx)),
            };
        }
        area.child(self.file_tabs(cx))
            .children(self.pull_bar(cx))
            .children(if reading { None } else { self.toolbar(window, cx) })
            .child(if file { self.file(cx).into_any_element() } else { self.no_file(cx).into_any_element() })
            .children(self.server_offer(cx))
    }

    fn file_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let tabs = self.current().into_iter().flat_map(|project| {
            project.shown.tabs.iter().enumerate().map(move |(at, tab)| (project, at, tab))
        });
        let tabs: Vec<_> = tabs
            .into_iter()
            .map(|(project, at, tab)| {
                let on = project.pull.is_none() && project.shown.file.as_ref() == Some(&tab.path);
                let status = project.change(&tab.path).map(|change| change.status);
                let name = file_name(&tab.path).to_string();
                let key = self.settings.keys.text(Command::CloseTab);
                let close_text = match on || key.is_empty() {
                    true => with_key(&format!("Close {name}"), key),
                    false => format!("Close {name} ({key} when it is in front)"),
                };
                let menu = tab.path.clone();
                let (pick, close, middle) = (tab.path.clone(), tab.path.clone(), tab.path.clone());
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .relative()
                    .border_r_1()
                    .border_color(t.border)
                    .child(
                        tap(("file", at), name.clone(), t)
                            .role(Role::Tab)
                            .aria_selected(on)
                            .h_full()
                            .pl(px(16.))
                            .pr(px(6.))
                            .gap(px(8.))
                            .text_color(if on { t.strong } else { t.muted })
                            .hover(|style| style.text_color(t.strong))
                            .tooltip(tip(format!(
                                "{}\n{}",
                                tab.path,
                                self.hint("Next file", Command::NextTab)
                            )))
                            .on_click(cx.listener(move |this, _, _, cx| this.pick(&pick, None, cx)))
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _, _, cx| this.close_tab(&middle, cx)),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                                    let items = this.file_items(&menu);
                                    this.open_menu(event.position, items, window, cx);
                                }),
                            )
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .when(status == Some(Status::Deleted), |it| it.line_through())
                                    .child(name.clone()),
                            )
                            .children(status.map(|status| {
                                div()
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(status_color(status, t))
                                    .child(status_letter(status))
                            })),
                    )
                    .child(
                        icon_button(("close", at), Icon::Close, 28., close_text, t)
                            .mr(px(6.))
                            .on_click(cx.listener(move |this, _, _, cx| this.close_tab(&close, cx))),
                    )
                    .when(on, |it| {
                        it.child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(t.accent))
                    })
            })
            .collect();
        let choice = |label: &'static str, about: &str, view: View, command: Command| {
            let press = Self::press(cx, move |this, _, cx| this.set_view(view, cx));
            (label.into(), self.view == view, press, Some(self.hint(about, command)))
        };
        let views = [
            choice("Unified", "Old and new code in one column", View::Unified, Command::Unified),
            choice("Side by side", "Old and new code next to each other", View::Split, Command::Split),
            choice("Code", "The file as it is now", View::Code, Command::Code),
        ];
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .h(px(44.))
            .pr(px(12.))
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .id("file-tabs")
                    .role(Role::TabList)
                    .aria_label("Open files")
                    .flex()
                    .h_full()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(&self.tabs_scroll)
                    .children(tabs),
            )
            .child(segments("view", 30., false, views, t))
    }

    /// The line over a file.
    pub fn bar(&self, t: &Theme) -> Div {
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(px(14.))
            .gap_y(px(6.))
            .min_h(px(44.))
            .pl(px(16.))
            .pr(px(12.))
            .py(px(5.))
            .border_b_1()
            .border_color(t.border)
            .text_size(px(12.))
            .text_color(t.muted)
    }

    fn toolbar(&self, _: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let project = self.current()?;
        let path = project.shown.file.as_ref()?;
        let document = project.open_document();
        let editing = self.editing_here();
        let waits = editing.is_some_and(|editing| editing.waits(cx));
        let editing = editing.is_some();
        let change = project.change(path);
        let keys = &self.settings.keys;
        let crumb = match change.and_then(|change| change.from.as_ref()) {
            Some(from) => format!("{from}  →  {path}"),
            None => path.clone(),
        };
        let story = match change {
            _ if waits => "Editing, not saved yet".to_string(),
            _ if editing => "Editing, saved".into(),
            Some(change) => project.story(change),
            None if !project.ready || document.is_none() => String::new(),
            None if !project.has_git() => "No Git".into(),
            None => "No changes in this file".into(),
        };
        let counts = change.map(|change| {
            div()
                .flex()
                .gap(px(8.))
                .child(div().text_color(t.added).child(format!("+{}", change.added)))
                .child(div().text_color(t.removed).child(format!("−{}", change.removed)))
        });
        let review = change.filter(|_| !editing).map(|_| {
            let viewed = project.viewed(path) == Viewed::Yes;
            let count = document.map_or(0, |document| document.hunks.len());
            let at = self.code.read(cx).hunk;
            let place = if count > 0 { format!("Change {} of {count}", at + 1) } else { "Whole file".into() };
            let flip = |this: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                this.run(Command::Viewed, window, cx);
            };
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(
                    tap("mark-viewed", "Viewed", t)
                        .role(Role::CheckBox)
                        .aria_toggled(if viewed {
                            gpui::accesskit::Toggled::True
                        } else {
                            gpui::accesskit::Toggled::False
                        })
                        .gap(px(7.))
                        .h(px(32.))
                        .px(px(10.))
                        .border_1()
                        .border_color(t.border)
                        .rounded(px(6.))
                        .text_color(t.text)
                        .hover(|style| style.bg(t.sel))
                        .tooltip(tip(with_key("Mark as viewed", keys.text(Command::Viewed))))
                        .on_click(cx.listener(flip))
                        .child(checkbox("viewed-box", "Viewed", viewed, t).tab_stop(false))
                        .child("Viewed"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().px(px(6.)).text_color(t.text).whitespace_nowrap().child(place))
                        .child(
                            icon_button(
                                "previous",
                                Icon::Up,
                                32.,
                                with_key("Previous change", keys.text(Command::Previous)),
                                t,
                            )
                            .border_1()
                            .border_color(t.border)
                            .bg(t.panel)
                            .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                        )
                        .child(
                            icon_button(
                                "next",
                                Icon::Down,
                                32.,
                                with_key("Next change", keys.text(Command::Next)),
                                t,
                            )
                            .border_1()
                            .border_color(t.border)
                            .bg(t.panel)
                            .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(
                            button("reject", "Reject", t)
                                .text_color(t.removed)
                                .tooltip(tip(
                                    self.hint("Put the old code back for this change", Command::Reject)
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.resolve(false, cx))),
                        )
                        .child(
                            button("accept", "Accept", t)
                                .text_color(t.added)
                                .tooltip(tip(
                                    self.hint("Keep this change and take it off the list", Command::Accept)
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.resolve(true, cx))),
                        ),
                )
        });
        let last = project.last.as_ref().filter(|last| last.0 == *path && !editing).map(|(_, accepted)| {
            let text = if *accepted { "Change accepted." } else { "Change rejected." };
            div()
                .id("last")
                .role(Role::Status)
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(t.text)
                .child(text)
                .child(
                    link("restore", "Restore", t)
                        .tooltip(tip(self.hint("Take it back", Command::Restore)))
                        .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
                )
        });
        let edit = document.is_some_and(|document| document.can_edit()) && !editing;
        Some(
            self.bar(t)
                .child(line(crumb).max_w_full())
                .child(div().flex_1())
                .child(
                    div().flex().items_center().gap(px(8.)).whitespace_nowrap().child(story).children(counts),
                )
                .children(review)
                .children(last)
                .when(edit, |it| {
                    let start =
                        |this: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                            this.start_edit(window, cx);
                        };
                    it.child(
                        button("edit", "Edit", t)
                            .text_color(t.text)
                            .tooltip(tip(self.hint("Write in this file", Command::Edit)))
                            .on_click(cx.listener(start)),
                    )
                })
                .when(editing, |it| {
                    it.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                button("edit-cancel", "Cancel", t)
                                    .text_color(t.text)
                                    .tooltip(tip(
                                        self.hint("Put back the text from before this edit", Command::Cancel)
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| this.cancel_edit(cx))),
                            )
                            .child(
                                primary("edit-done", "Done", t)
                                    .tooltip(tip(self.hint("Save and go back to reading", Command::Edit)))
                                    .on_click(cx.listener(|this, _, _, cx| this.finish_edit(cx))),
                            ),
                    )
                }),
        )
    }

    /// The text the user writes in. It begins where the text of the code view does.
    fn writing(&self, editor: &Entity<Editor>, cx: &Context<Self>) -> Div {
        div().flex_1().min_h_0().pt(px(8.)).pl(px(40. + 44. * zoom(cx))).child(editor.clone())
    }

    fn file(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let area = div().flex_1().min_h_0().flex().flex_col();
        if let Some(editing) = self.editing_here() {
            return area.child(self.writing(&editing.editor, cx));
        }
        let Some(project) = self.current() else { return area };
        let Some(document) = project.front_document() else {
            let about =
                project.pull.as_ref().map(|reading| match reading.ready && reading.changes.is_empty() {
                    true => format!("Nothing is different from {}.", reading.into),
                    false => format!("Reading {}…", reading.pull.name()),
                });
            return area.items_center().justify_center().text_color(t.muted).children(about);
        };
        let about = match document.body {
            Body::Text => None,
            Body::Binary => Some("This is not a text file, so there is nothing to show."),
            Body::TooLarge => Some("This file is too large to show."),
            Body::Submodule => {
                Some("This is another repository inside this one. Open it as its own project.")
            }
            Body::Missing => Some("This file is not on disk any more."),
        };
        if let Some(about) = about {
            return area.items_center().justify_center().text_color(t.muted).child(about);
        }
        let heads = (self.view == View::Split).then(|| {
            let (before, after) = match &project.pull {
                Some(reading) => (reading.into.clone(), reading.pull.from.clone()),
                None => (base_name(project.listing.base).to_string(), "files on disk".into()),
            };
            let head = |text: String| div().flex_1().px(px(16.)).py(px(6.)).child(text);
            div()
                .flex()
                .flex_none()
                .text_size(px(12.))
                .text_color(t.muted)
                .bg(t.panel)
                .border_b_1()
                .border_color(t.border)
                .child(head(format!("Before: {before}")).border_r_1().border_color(t.border))
                .child(head(format!("After: {after}")))
        });
        area.children(heads).child(div().flex_1().min_h_0().child(self.code.clone()))
    }

    fn big_buttons(
        &self,
        title: &'static str,
        buttons: Vec<(&'static str, String, super::Act)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = theme(cx);
        let buttons = buttons.into_iter().map(|(label, key, act)| {
            tap(label, label, t)
                .justify_between()
                .h(px(40.))
                .px(px(12.))
                .border_1()
                .border_color(t.border)
                .rounded(px(8.))
                .bg(t.panel)
                .hover(|style| style.bg(t.sel))
                .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
                .child(label)
                .child(div().text_size(px(11.5)).text_color(t.muted).child(key))
        });
        let buttons: Vec<_> = buttons.collect();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(18.))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.strong)
                    .child(title),
            )
            .child(div().flex().flex_col().gap(px(4.)).w(px(320.)).children(buttons))
    }

    fn no_file(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let keys = &self.settings.keys;
        let run = |command: Command| -> super::Act {
            std::rc::Rc::new(move |this, window, cx| this.run(command, window, cx))
        };
        let search = if keys.jetbrains() { "Search everywhere" } else { "Command palette" };
        let show: super::Act = std::rc::Rc::new(|this, window, cx| this.go_changes(window, cx));
        let buttons = vec![
            (search, keys.text(Command::Palette), run(Command::Palette)),
            ("Go to file", keys.text(Command::Files), run(Command::Files)),
            ("Review the first change", keys.text(Command::Next), run(Command::Next)),
            ("Show changed files", keys.text(Command::Changes), show),
        ];
        self.big_buttons("No file open", buttons, cx)
    }

    /// The first thing a new user sees.
    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let open: super::Act = std::rc::Rc::new(|this, window, cx| this.open_folder(window, cx));
        let new: super::Act = std::rc::Rc::new(|this, window, cx| this.new_page(window, cx));
        let keys = &self.settings.keys;
        let buttons = vec![
            ("Open a project folder", keys.text(Command::Open), open),
            ("New file", keys.text(Command::New), new),
        ];
        self.big_buttons("Open a project to start", buttons, cx)
    }
}
