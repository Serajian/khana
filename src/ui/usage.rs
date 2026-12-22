//! What Khana and the programs it has started use, and the way to stop them.

use std::path::PathBuf;

use gpui::accesskit::Role;
use gpui::{App, Context, IntoElement, Rgba, div, prelude::*, px, relative};

use super::kit::{button, line, segments, shadow, tap, theme, tip};
use super::servers::State;
use super::{Act, Command, Khana, Popup};
use crate::core::processes::Load;
use crate::icons::Icon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Memory,
    Cpu,
}

/// A program of a project.
pub struct Part {
    /// `Terminal` or `Language server`.
    kind: &'static str,
    name: String,
    load: Load,
    stopped: bool,
    act: Option<(&'static str, Act)>,
}

/// Khana itself, or a project with its programs.
pub struct Owner {
    pub root: Option<PathBuf>,
    name: String,
    load: Load,
    pub parts: Vec<Part>,
}

fn sum(loads: impl Iterator<Item = Load>) -> Load {
    loads.fold(Load::default(), |all, it| Load { memory: all.memory + it.memory, cpu: all.cpu + it.cpu })
}

fn megabytes(bytes: u64) -> String {
    match bytes >> 20 {
        megabytes @ 0..1000 => format!("{megabytes} MB"),
        megabytes => format!("{:.1} GB", megabytes as f32 / 1024.),
    }
}

fn percent(cpu: f32) -> String {
    if cpu < 10. { format!("{cpu:.1}%") } else { format!("{cpu:.0}%") }
}

fn size(load: Load, by: By) -> f32 {
    if by == By::Memory { load.memory as f32 } else { load.cpu }
}

/// One sentence about who needs the most.
pub fn story(owners: &[Owner], by: By) -> String {
    let show = |load: Load| if by == By::Memory { megabytes(load.memory) } else { percent(load.cpu) };
    let Some(first) = owners.first() else { return String::new() };
    let what = if by == By::Memory { "memory" } else { "CPU" };
    let start = format!("{} uses the most {what}, {}", first.name, show(first.load));
    match &first.parts[..] {
        [] => start + ".",
        [only] => format!("{start}, for {}.", only.name),
        [most, ..] => format!("{start}. Most of it is {}, {}.", most.name, show(most.load)),
    }
}

impl Khana {
    /// The programs whose use is measured.
    pub fn started(&self, cx: &App) -> Vec<u32> {
        let server = self.helper.as_ref().and_then(|helper| helper.client.as_ref()).map(|it| it.pid());
        let terminals = self.projects.values().filter_map(|project| project.terminal.as_ref());
        server.into_iter().chain(terminals.map(|it| it.read(cx).session.pid)).collect()
    }

    /// Everyone who uses something, the biggest first.
    pub fn owners(&self, by: By, cx: &App) -> Vec<Owner> {
        let group = |pid: u32| self.sample.groups.get(&pid);
        let load = |pid: u32| group(pid).map(|group| group.load).unwrap_or_default();
        let project = |root: &PathBuf| {
            let mut parts = Vec::new();
            if let Some(helper) = self.helper.as_ref().filter(|helper| helper.root == *root) {
                let stopped = helper.state == State::Stopped;
                let stop: Act = std::rc::Rc::new(|this, _, cx| this.stop_server(cx));
                let start: Act = std::rc::Rc::new(|this, _, cx| this.restart_server(cx));
                if stopped || helper.client.is_some() {
                    parts.push(Part {
                        kind: "Language server",
                        name: helper.server.name.into(),
                        load: helper.client.as_ref().map(|client| load(client.pid())).unwrap_or_default(),
                        stopped,
                        act: Some(if stopped { ("Start", start) } else { ("Stop", stop) }),
                    });
                }
            }
            if let Some(terminal) = self.projects.get(root).and_then(|project| project.terminal.as_ref()) {
                let pid = terminal.read(cx).session.pid;
                let shell = std::path::Path::new(&self.shell).file_name().unwrap_or_default();
                let runs = group(pid).and_then(|group| group.runs.clone());
                let root = root.clone();
                parts.push(Part {
                    kind: "Terminal",
                    name: runs.unwrap_or_else(|| shell.to_string_lossy().into_owned()),
                    load: load(pid),
                    stopped: false,
                    act: Some(("Stop", std::rc::Rc::new(move |this, _, cx| this.end_terminal(&root, cx)))),
                });
            }
            parts.sort_by(|a, b| size(b.load, by).total_cmp(&size(a.load, by)));
            Owner {
                root: Some(root.clone()),
                name: self.workspace.label(root),
                load: sum(parts.iter().map(|part| part.load)),
                parts,
            }
        };
        let app = Owner { root: None, name: "Khana".into(), load: self.sample.app, parts: Vec::new() };
        let mut owners: Vec<Owner> =
            std::iter::once(app).chain(self.workspace.projects().map(project)).collect();
        owners.sort_by(|a, b| size(b.load, by).total_cmp(&size(a.load, by)));
        owners
    }

    fn all(&self, cx: &App) -> Load {
        let started = self.started(cx).into_iter();
        let groups = started.filter_map(|pid| self.sample.groups.get(&pid)).map(|group| group.load);
        sum(std::iter::once(self.sample.app).chain(groups))
    }

    pub fn show_usage(&mut self, cx: &mut Context<Self>) {
        self.popup = if matches!(self.popup, Some(Popup::Usage)) { None } else { Some(Popup::Usage) };
        cx.notify();
    }

    /// The button in the status bar.
    pub fn usage_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let all = self.all(cx);
        let on = matches!(self.popup, Some(Popup::Usage));
        tap("usage", "Resource usage", t)
            .aria_expanded(on)
            .flex_none()
            .gap(px(8.))
            .h(px(24.))
            .px(px(9.))
            .rounded(px(6.))
            .map(|it| if on { it.bg(t.sel) } else { it.hover(|style| style.bg(t.sel)) })
            .tooltip(tip(self.hint("See what uses memory and CPU", Command::Usage)))
            .on_click(cx.listener(|this, _, _, cx| this.show_usage(cx)))
            .child(super::kit::icon(Icon::Usage).text_color(t.text))
            .child(div().text_color(t.text).child(format!("RAM {}", megabytes(all.memory))))
            .child(format!("CPU {}", percent(all.cpu)))
    }

    pub fn usage_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let by = self.usage_by;
        let owners = self.owners(by, cx);
        let all = self.all(cx);
        let total = size(all, by).max(f32::MIN_POSITIVE);
        let hues = [t.function, t.kind, t.keyword, t.string, t.modified];
        let mut hues = hues.into_iter().cycle();
        let colors: Vec<Rgba> = owners
            .iter()
            .map(|owner| match owner.root {
                None => t.muted,
                Some(_) if size(owner.load, by) / total > 0.05 => hues.next().unwrap_or(t.muted),
                Some(_) => t.border,
            })
            .collect();
        let tab = |label: String, it: By| {
            let press = Self::press(cx, move |this, _, cx| {
                this.usage_by = it;
                cx.notify();
            });
            (label.into(), by == it, press, None)
        };
        let tabs = [
            tab(format!("RAM {}", megabytes(all.memory)), By::Memory),
            tab(format!("CPU {}", percent(all.cpu)), By::Cpu),
        ];
        let bar = owners.iter().zip(&colors).filter(|(owner, _)| size(owner.load, by) > 0.);
        let bar = bar.map(|(owner, color)| {
            div().h_full().w(relative(size(owner.load, by) / total)).min_w(px(1.)).bg(*color)
        });
        let many = self.projects.len() > 1;
        let columns = |load: Load, strong: bool| {
            let color = |it: By| if strong && by == it { t.strong } else { t.muted };
            let cell = |width: f32| div().flex_none().w(px(width)).text_right().text_size(px(12.));
            [
                cell(62.).text_color(color(By::Memory)).child(megabytes(load.memory)),
                cell(46.).text_color(color(By::Cpu)).child(percent(load.cpu)),
            ]
        };
        let act = |id: String, label: &'static str, act: Act| {
            button(gpui::SharedString::from(id), label, t)
                .h(px(26.))
                .px(px(10.))
                .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
        };
        let row = |height: f32, color: Rgba| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .min_h(px(height))
                .px(px(8.))
                .child(div().flex_none().size(px(9.)).rounded(px(3.)).bg(color))
        };
        let tag = |text: &'static str| {
            div()
                .flex_none()
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::NORMAL)
                .text_color(t.muted)
                .child(text)
        };
        let end = || div().flex().flex_none().justify_end().w(px(104.));
        let mut rows = Vec::new();
        for (owner, color) in owners.iter().zip(&colors) {
            let close = owner.root.clone().filter(|_| many).map(|root| {
                let id = format!("close {}", root.display());
                act(
                    id,
                    "Close project",
                    std::rc::Rc::new(move |this, window, cx| this.close_project(&root, window, cx)),
                )
            });
            let about = match &owner.root {
                Some(root) if self.is_open(root) => Some("open now"),
                Some(_) if owner.parts.is_empty() => Some("runs no programs"),
                _ => None,
            };
            rows.push(
                row(36., *color)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.strong)
                    .child(line(owner.name.clone()))
                    .children(about.map(tag))
                    .child(div().flex_1())
                    .children(columns(owner.load, true))
                    .child(end().children(close)),
            );
            for (at, part) in owner.parts.iter().enumerate() {
                let press = part
                    .act
                    .clone()
                    .map(|(label, run)| act(format!("{label} {at} {}", owner.name), label, run));
                rows.push(
                    row(32., Rgba::default())
                        .text_size(px(12.5))
                        .child(line(format!("{}: {}", part.kind, part.name)))
                        .when(part.stopped, |it| it.child(tag("stopped")))
                        .child(div().flex_1())
                        .children(columns(part.load, false))
                        .child(end().children(press)),
                );
            }
        }
        div()
            .id("usage-view")
            .role(Role::Dialog)
            .aria_label("Resource usage")
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.close_popup(window, cx);
                cx.stop_propagation();
            }))
            .absolute()
            .right(px(12.))
            .bottom(px(36.))
            .w(px(520.))
            .max_h(relative(0.85))
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(t.border)
            .rounded(px(12.))
            .bg(t.raised)
            .shadow(shadow(16., 44., 0.4))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(12.))
                    .pt(px(16.))
                    .px(px(18.))
                    .pb(px(14.))
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.strong)
                                    .child("Resource usage"),
                            )
                            .child(segments("usage-by", 30., false, tabs, t)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(2.))
                            .h(px(10.))
                            .rounded(px(5.))
                            .overflow_hidden()
                            .bg(t.sel)
                            .children(bar),
                    )
                    .child(div().line_height(px(19.)).child(story(&owners, by))),
            )
            .child(
                div()
                    .id("usage-rows")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(10.))
                    .children(rows),
            )
    }
}
