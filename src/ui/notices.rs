//! What appears over the window: news, problems and the popup that is open.

use gpui::accesskit::Role;
use gpui::{AnyElement, Context, Div, IntoElement, Stateful, Window, div, prelude::*, px};

use super::bottom::TALL;
use super::kit::{button, note, primary, shadow, tap, theme, tip};
use super::{Command, Khana, Popup, ago, counted};
use crate::theme::Theme;

/// A message that lies over the window until somebody answers it.
pub fn card(id: &'static str, t: &'static Theme) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Status)
        .occlude()
        .w(px(320.))
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .border_1()
        .border_color(t.border)
        .rounded(px(12.))
        .bg(t.raised)
        .shadow(shadow(12., 32., 0.35))
}

impl Khana {
    /// The messages in the lower corner.
    pub fn notices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let buttons = || div().flex().gap(px(8.)).justify_end();
        let problem = self.notice.clone().map(|text| {
            card("problem", t).child(div().line_height(px(19.)).child(text)).child(
                buttons().child(
                    button("problem-close", "Close", t)
                        .tooltip(tip(self.hint("Close this message", Command::Dismiss)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        })),
                ),
            )
        });
        let news = self.toast.as_ref().filter(|_| !matches!(self.popup, Some(Popup::Palette(_))));
        let news = news.and_then(|root| self.notes.iter().find(|note| note.root == *root)).map(|note| {
            let root = note.root.clone();
            let text = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.strong).child(self.news(note)),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(format!("{} to review", self.changed_files(&note.root))),
                );
            card("news", t).child(text).child(
                buttons()
                    .child(
                        button("news-later", "Later", t)
                            .tooltip(tip(self.hint("Close this message", Command::Dismiss)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toast = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        primary("news-open", "Review changes", t)
                            .tooltip(tip(self.hint("Go to this project", Command::News)))
                            .on_click(cx.listener(move |this, _, window, cx| this.review(&root, window, cx))),
                    ),
            )
        });
        div()
            .absolute()
            .right(px(16.))
            .bottom(px(if self.bottom.is_some() { TALL + 44. } else { 44. }))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(problem)
            .children(self.update_card(cx))
            .children(news)
    }

    fn news(&self, note: &super::Note) -> String {
        let project = self.workspace.label(&note.root);
        format!("{} finished in {project}", note.agent.unwrap_or("Agent"))
    }

    fn changed_files(&self, root: &std::path::Path) -> String {
        let count = self.projects.get(root).map_or(0, |project| project.listing.scan.changes.len());
        counted(count, "changed file", "changed files")
    }

    /// Goes to a project to look at what its agent did.
    pub fn review(&mut self, root: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        self.go_project(root, cx);
        self.go_changes(window, cx);
    }

    pub fn popup_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Taken out for a moment, so the views can read the rest of the window.
        let popup = self.popup.take()?;
        let view = match &popup {
            Popup::Menu(menu) => self.menu_view(menu, cx).into_any_element(),
            Popup::Palette(palette) => self.palette_view(palette, window, cx).into_any_element(),
            Popup::Bell => self.bell_view(cx).into_any_element(),
            Popup::Usage => self.usage_view(cx).into_any_element(),
        };
        self.popup = Some(popup);
        Some(view)
    }

    fn bell_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let notes: Vec<_> = self
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| {
                let root = note.root.clone();
                tap(("note", index), self.news(note), t)
                    .flex_col()
                    .items_start()
                    .gap(px(3.))
                    .p(px(10.))
                    .rounded(px(8.))
                    .hover(|style| style.bg(t.sel))
                    .on_click(cx.listener(move |this, _, window, cx| this.review(&root, window, cx)))
                    .child(div().font_weight(gpui::FontWeight::MEDIUM).child(self.news(note)))
                    .child(div().text_size(px(12.)).text_color(t.muted).child(format!(
                        "{}, {}",
                        self.changed_files(&note.root),
                        ago(note.time)
                    )))
            })
            .collect();
        let empty = "Nothing new. You will see it here when an agent finishes in another project.";
        div()
            .id("notes")
            .role(Role::Dialog)
            .aria_label("Notifications")
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.close_popup(window, cx);
                cx.stop_propagation();
            }))
            .absolute()
            .right(px(16.))
            .top(px(64.))
            .w(px(320.))
            .p(px(8.))
            .border_1()
            .border_color(t.border)
            .rounded(px(12.))
            .bg(t.raised)
            .shadow(shadow(12., 32., 0.35))
            .when(notes.is_empty(), |it| it.child(note(empty, t)))
            .children(notes)
    }
}
