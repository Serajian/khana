//! The language server of the open project. The other projects do not run one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::accesskit::Role;
use gpui::{Context, IntoElement, Task, Window, div, prelude::*, px};

use super::code::Want;
use super::kit::{button, dot, primary, theme, tip};
use super::palette::Mode;
use super::{Command, Khana};
use crate::core::buffer::Buffer;
use crate::core::git::Status;
use crate::core::lsp::{Client, Event, Place, Problem, Server, place, utf16};

/// Someone who only passes through a project does not need its server.
const PAUSE: Duration = Duration::from_millis(400);
/// shortcut: only so many changed files are checked at once, so a huge branch does not fill the
/// memory of the server. Send the ones on screen first when someone misses problems.
const CHECKED: usize = 100;
/// Longer files are left out.
const LONGEST: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Missing,
    Installing,
    Starting,
    Running,
    Stopped,
}

pub struct Helper {
    pub root: PathBuf,
    pub server: &'static Server,
    pub state: State,
    pub client: Option<Client>,
    /// The problems of each file that has any.
    pub problems: BTreeMap<String, Vec<Problem>>,
    _work: Option<Task<()>>,
    _feed: Option<Task<()>>,
    _question: Option<Task<()>>,
}

impl Khana {
    /// Starts the server that the open project needs and ends the one of the last project.
    pub fn choose_server(&mut self, cx: &mut Context<Self>) {
        let project = self.current().filter(|project| project.ready);
        let needed = project.and_then(|it| Some((it.root.clone(), Server::of(&it.listing.scan.files)?)));
        let Some((root, server)) = needed else { return self.helper = None };
        // One file more in another language is no reason to change the server.
        if self.helper.as_ref().is_none_or(|helper| helper.root != root) {
            self.start_server(root, server, cx);
        }
    }

    fn start_server(&mut self, root: PathBuf, server: &'static Server, cx: &mut Context<Self>) {
        let (sender, events) = async_channel::unbounded();
        let (tools, folder) = (self.tools(), root.clone());
        let work = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let start = cx.background_spawn(async move {
                let Some(program) = server.find(&tools) else { return Ok(None) };
                Client::start(server, &program, &folder, sender).map(Some)
            });
            let started = start.await;
            let state = this.update(cx, |this, cx| {
                cx.notify();
                let helper = this.helper.as_mut()?;
                match started {
                    Ok(Some(client)) => helper.client = Some(client),
                    Ok(None) => helper.state = State::Missing,
                    Err(error) => {
                        helper.state = State::Stopped;
                        this.fail(format!("{error:#}"), cx);
                    }
                }
                Some(())
            });
            if state.is_err() {
                return;
            }
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.server_said(event, cx)).is_err() {
                    break;
                }
            }
        });
        self.helper = Some(Helper {
            root,
            server,
            state: State::Starting,
            client: None,
            problems: BTreeMap::new(),
            _work: Some(work),
            _feed: None,
            _question: None,
        });
        self.show_problems(cx);
    }

    /// Starts the server again after it was stopped.
    pub fn restart_server(&mut self, cx: &mut Context<Self>) {
        if let Some(helper) = self.helper.take() {
            self.start_server(helper.root, helper.server, cx);
        }
    }

    pub fn stop_server(&mut self, cx: &mut Context<Self>) {
        let Some(helper) = &mut self.helper else { return };
        helper.state = State::Stopped;
        helper.client = None;
        helper.problems.clear();
        helper._work = None;
        self.show_problems(cx);
    }

    pub fn install_server(&mut self, cx: &mut Context<Self>) {
        let tools = self.tools();
        let Some(helper) = self.helper.as_mut().filter(|helper| helper.state == State::Missing) else {
            return self.fail("No language server is missing here.", cx);
        };
        helper.state = State::Installing;
        let (root, server) = (helper.root.clone(), helper.server);
        let work = cx.background_spawn(async move { server.install(&tools) });
        helper._work = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => this.start_server(root, server, cx),
                Err(error) => {
                    if let Some(helper) = &mut this.helper {
                        helper.state = State::Missing;
                    }
                    this.fail(format!("{error:#}"), cx);
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Where Khana keeps the servers it installs.
    pub fn tools(&self) -> PathBuf {
        self.data.join("servers")
    }

    fn server_said(&mut self, event: Event, cx: &mut Context<Self>) {
        let Some(helper) = &mut self.helper else { return };
        match event {
            Event::Ready => {
                helper.state = State::Running;
                self.feed_server(cx);
            }
            Event::Problems(path, problems) if problems.is_empty() => {
                helper.problems.remove(&path);
            }
            Event::Problems(path, problems) => {
                helper.problems.insert(path, problems);
            }
            Event::Stopped(words) => {
                let name = helper.server.name;
                self.stop_server(cx);
                self.fail(format!("{name} has stopped. {words}"), cx);
            }
        }
        self.show_problems(cx);
    }

    /// Marks the problems in the file in front.
    pub fn show_problems(&mut self, cx: &mut Context<Self>) {
        let front = self.current().filter(|project| project.pull.is_none());
        let file = front.and_then(|project| project.shown.file.as_ref());
        let of = |file| self.helper.as_ref()?.problems.get(file);
        let problems = file.and_then(of).cloned().unwrap_or_default();
        self.code.update(cx, |code, cx| code.set_problems(problems, cx));
        cx.notify();
    }

    /// Gives the server the changed files and the one in front, as they are on disk now.
    pub fn feed_server(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.workspace.open.as_ref().and_then(|root| self.projects.get(root)) else {
            return;
        };
        let Some(helper) = &mut self.helper else { return };
        let Some(client) = &mut helper.client else { return };
        if helper.state != State::Running || helper.root != project.root {
            return;
        }
        let changes = project.listing.scan.changes.iter();
        let changed = changes.filter(|change| change.status != Status::Deleted).map(|change| &change.path);
        let front = project.shown.file.iter();
        let mut wanted: Vec<String> = front.chain(changed).cloned().collect();
        wanted.retain(|path| helper.server.language_of(path).is_some());
        wanted.truncate(CHECKED);
        client.keep(&wanted);
        let root = helper.root.clone();
        let read = cx.background_spawn(async move {
            let text = |path: String| {
                let file = root.join(&path);
                let meta = std::fs::symlink_metadata(&file).ok()?;
                let fits = meta.is_file() && meta.len() <= LONGEST;
                Some((path, std::fs::read_to_string(file).ok().filter(|_| fits)?))
            };
            wanted.into_iter().filter_map(text).collect::<Vec<_>>()
        });
        helper._feed = Some(cx.spawn(async move |this, cx| {
            let texts = read.await;
            this.update(cx, |this, _| {
                let client = this.helper.as_mut().and_then(|helper| helper.client.as_mut());
                if let Some(client) = client {
                    texts.iter().for_each(|(path, text)| client.show(path, text));
                }
            })
            .ok();
        }));
    }

    /// Goes to what is defined under a place of the file in front. Line and byte count from zero.
    pub fn define(&mut self, line: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.current() else { return };
        let on_disk = project.pull.is_none();
        let Some(document) = project.front_document().cloned() else { return };
        let text = match self.editing_here() {
            Some(editing) => editing.editor.read(cx).text_of(line).to_string(),
            None => document.new.line(line).to_string(),
        };
        let word = text[Buffer::new(&text).word_at(column)].trim().to_string();
        let running = self.helper.as_mut().filter(|helper| helper.state == State::Running);
        if let Some(helper) = running
            && on_disk
            && helper.server.language_of(&document.path).is_some()
            && let Some(client) = &mut helper.client
        {
            let answer = client.definition(&document.path, line, utf16(&text, column));
            helper._question = Some(cx.spawn(async move |this, cx| {
                let found = answer.recv().await.ok().and_then(|answer| place(&answer));
                this.update(cx, |this, cx| match found {
                    Some(place) => this.go_place(&place, cx),
                    None => this.fail(format!("No definition of “{word}” was found."), cx),
                })
                .ok();
            }));
            return;
        }
        // Without a server the names in the project have to do.
        if word.is_empty() {
            return;
        }
        self.open_palette(Mode::Symbols, window, cx);
        self.palette_ask(&word, cx);
    }

    fn go_place(&mut self, place: &Place, cx: &mut Context<Self>) {
        let Some(root) = &self.workspace.open else { return };
        match place.path.strip_prefix(root).ok().and_then(|path| path.to_str()) {
            Some(path) => self.pick(path, Some(Want::Line(place.line)), cx),
            None => {
                let (path, line) = (place.path.display(), place.line + 1);
                self.fail(format!("This is defined outside of the project, in {path}, line {line}."), cx);
            }
        }
    }

    /// The bar that offers to install a missing server.
    pub fn server_offer(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let helper = self.helper.as_ref().filter(|helper| helper.state == State::Missing)?;
        let Server { language, name, .. } = helper.server;
        if self.dismissed.contains(*name) {
            return None;
        }
        let text = format!(
            "The {language} language server ({name}) is not installed. Install it for go to definition and error marks."
        );
        let dismiss = |this: &mut Self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            this.dismissed.insert(name.to_string());
            this.remember(cx);
            cx.notify();
        };
        Some(
            div()
                .id("offer")
                .role(Role::Status)
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .py(px(10.))
                .pl(px(16.))
                .pr(px(12.))
                .bg(t.panel)
                .border_t_1()
                .border_color(t.border)
                .child(div().flex_1().min_w(px(320.)).line_height(px(19.)).child(text))
                .child(
                    button("offer-later", "Not now", t)
                        .tooltip(tip("Do not offer it again"))
                        .on_click(cx.listener(dismiss)),
                )
                .child(
                    primary("offer-install", "Install", t)
                        .tooltip(tip(self.hint("Install it for this project", Command::Server)))
                        .on_click(cx.listener(|this, _, _, cx| this.install_server(cx))),
                ),
        )
    }

    /// What the status bar says about the server.
    pub fn server_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let ready = self.current()?.ready;
        let (color, text) = match &self.helper {
            None if ready => (t.faint, "No language server needed".to_string()),
            None => return None,
            Some(helper) => {
                let Server { language, name, .. } = helper.server;
                match helper.state {
                    State::Running => (t.added, format!("{language}: {name} running")),
                    State::Starting => (t.modified, format!("{language}: starting {name}…")),
                    State::Installing => (t.modified, format!("Installing {name}…")),
                    State::Stopped => (t.faint, format!("{language}: {name} stopped")),
                    State::Missing => (t.faint, format!("{language}: no language server")),
                }
            }
        };
        let about = "Only the open project runs its language server. The others are stopped.";
        Some(
            div()
                .id("server")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .tooltip(tip(about))
                .child(dot(7., color))
                .child(text),
        )
    }
}
