//! The panel under the code: the terminal of a project and the problems in it.

use std::path::{Path, PathBuf};

use gpui::accesskit::Role;
use gpui::{AnyElement, Context, Focusable, IntoElement, PromptLevel, Window, div, prelude::*, px};
use serde::{Deserialize, Serialize};

use super::code::Want;
use super::kit::{icon_button, line, note, tap, theme};
use super::servers::State;
use super::side::file_name;
use super::terminal::{Terminal, TerminalEvent};
use super::{Command, Khana};
use crate::core::lsp::Severity;
use crate::icons::Icon;

/// Height of the panel.
pub const TALL: f32 = 232.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bottom {
    Problems,
    Terminal,
}

impl Khana {
    pub fn show_bottom(&mut self, bottom: Option<Bottom>, window: &mut Window, cx: &mut Context<Self>) {
        self.last_bottom = self.bottom.unwrap_or(self.last_bottom);
        self.bottom = bottom;
        self.wake_terminal(cx);
        let terminal = self.front_terminal().map(|terminal| terminal.focus_handle(cx));
        window.focus(terminal.as_ref().unwrap_or(&self.focus), cx);
        self.remember(cx);
        cx.notify();
    }

    /// The terminal on screen.
    fn front_terminal(&self) -> Option<&gpui::Entity<Terminal>> {
        self.current()?.terminal.as_ref().filter(|_| self.bottom == Some(Bottom::Terminal))
    }

    /// The key of the terminal opens it, goes to it, and closes it from inside.
    pub fn flip_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.front_terminal().is_some_and(|it| it.focus_handle(cx).is_focused(window));
        self.show_bottom(if inside { None } else { Some(Bottom::Terminal) }, window, cx);
    }

    /// Starts the terminal of the open project if it is on screen and does not run yet.
    pub fn wake_terminal(&mut self, cx: &mut Context<Self>) {
        let shell = self.shell.clone();
        let wanted = self.bottom == Some(Bottom::Terminal);
        let Some(project) = self.current_mut().filter(|it| wanted && it.terminal.is_none()) else { return };
        let root = project.root.clone();
        match Terminal::start(&root, &shell, cx) {
            Ok(terminal) => {
                cx.subscribe(&terminal, move |this, ended, _: &TerminalEvent, cx| {
                    let Some(project) = this.projects.get_mut(&root) else { return };
                    if project.terminal.as_ref() == Some(&ended) {
                        this.end_terminal(&root, cx);
                    }
                })
                .detach();
                project.terminal = Some(terminal);
            }
            Err(error) => {
                self.bottom = None;
                self.fail(format!("The terminal did not open: {error:#}"), cx);
            }
        }
    }

    /// Ends the shell of a project, with everything that runs in it.
    pub fn end_terminal(&mut self, root: &Path, cx: &mut Context<Self>) {
        if let Some(project) = self.projects.get_mut(root) {
            project.terminal = None;
        }
        if self.is_open(root) && self.bottom == Some(Bottom::Terminal) {
            self.bottom = None;
        }
        cx.notify();
    }

    /// Does something that ends the terminals of some projects. When a program still runs in one of
    /// them, the user has to agree first.
    pub fn ask_first(
        &mut self,
        roots: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.editing.as_ref().is_some_and(|it| roots.contains(&it.root)) && !self.save_edit(cx) {
            return;
        }
        let busy = roots.iter().filter(|root| {
            let terminal = self.projects.get(*root).and_then(|project| project.terminal.as_ref());
            terminal.is_some_and(|terminal| terminal.read(cx).session.busy())
        });
        let busy: Vec<String> = busy.map(|root| self.workspace.label(root)).collect();
        if busy.is_empty() {
            return act(self, window, cx);
        }
        let title = format!("A program is still running in the terminal of {}.", busy.join(", "));
        let answers = ["Stop it", "Cancel"];
        let answer = window.prompt(PromptLevel::Warning, &title, None, &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                this.update_in(cx, act).ok();
            }
        })
        .detach();
    }

    /// Asks the same before all of Khana ends. A new file has to be there again the next time.
    pub fn ask_to_end(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.page.as_ref().is_some_and(|page| page.waits(cx))
            && let Err(error) = self.write_session(cx)
        {
            return self
                .fail(format!("Khana cannot keep your new file ({error:#}). Save or close it first."), cx);
        }
        self.ask_first(&self.roots(), window, cx, act);
    }

    pub fn bottom_panel(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let bottom = self.bottom?;
        let project = self.current()?;
        let (title, sub, body) = match bottom {
            Bottom::Terminal => {
                let terminal = div().flex_1().min_h_0().children(project.terminal.clone());
                ("Terminal", self.workspace.label(&project.root), terminal.into_any_element())
            }
            Bottom::Problems => {
                let found = self.helper.as_ref().filter(|helper| helper.state == State::Running);
                let count = |helper: &super::servers::Helper| {
                    let count: usize = helper.problems.values().map(Vec::len).sum();
                    format!("{count} found by {}", helper.server.name)
                };
                ("Problems", found.map(count).unwrap_or_default(), self.problems(cx))
            }
        };
        Some(
            div()
                .id("bottom")
                .role(Role::Region)
                .aria_label(title)
                .flex()
                .flex_none()
                .flex_col()
                .h(px(TALL))
                .bg(t.panel)
                .border_t_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(12.))
                        .h(px(38.))
                        .pl(px(16.))
                        .pr(px(8.))
                        .child(
                            div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.strong).child(title),
                        )
                        .child(line(sub).flex_1().text_size(px(12.)).text_color(t.muted))
                        .child(
                            icon_button(
                                "hide-bottom",
                                Icon::Hide,
                                28.,
                                self.hint("Hide panel", Command::BottomPanel),
                                t,
                            )
                            .on_click(cx.listener(|this, _, window, cx| this.show_bottom(None, window, cx))),
                        ),
                )
                .child(body),
        )
    }

    fn problems(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let area = div().id("problems").flex_1().min_h_0().overflow_y_scroll().px(px(8.)).pb(px(8.));
        let Some(helper) = &self.helper else {
            return area.child(note("Nothing to check in this project.", t)).into_any_element();
        };
        let about = match helper.state {
            State::Running if helper.problems.is_empty() => "No problems found.".to_string(),
            State::Running => String::new(),
            State::Missing => {
                format!("Install the {} language server to see problems here.", helper.server.language)
            }
            State::Stopped => "The language server is stopped. Start it from resource usage.".into(),
            State::Starting | State::Installing => "Waiting for the language server…".into(),
        };
        if !about.is_empty() {
            return area.child(note(about, t)).into_any_element();
        }
        let problems = helper.problems.iter().flat_map(|(path, all)| all.iter().map(move |it| (path, it)));
        // Errors first, and the files in order.
        let mut problems: Vec<_> = problems.collect();
        problems.sort_by_key(|(_, problem)| problem.severity);
        // shortcut: only so many rows are drawn. Use a uniform list when someone scrolls that far.
        let rows = problems.into_iter().take(500).enumerate().map(|(at, (path, problem))| {
            let (label, color) = match problem.severity {
                Severity::Error => ("Error", t.removed),
                Severity::Warning => ("Warning", t.modified),
                Severity::Info => ("Note", t.muted),
            };
            let text = problem.message.lines().next().unwrap_or_default().to_string();
            let place = format!("{}:{}", file_name(path), problem.line + 1);
            let (path, row) = (path.clone(), problem.line);
            tap(("problem", at), format!("{label}: {text}, {place}"), t)
                .gap(px(12.))
                .min_h(px(34.))
                .px(px(8.))
                .rounded(px(6.))
                .hover(|style| style.bg(t.sel))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(&path, Some(Want::Line(row)), cx)))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(label),
                )
                .child(line(text).flex_1())
                .child(div().flex_none().text_size(px(12.)).text_color(t.muted).child(place))
        });
        area.children(rows.collect::<Vec<_>>()).into_any_element()
    }
}
