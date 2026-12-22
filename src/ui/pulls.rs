//! The Pulls panel, the way to sign in, and a pull request on screen. It can only be read: the
//! branch and the files of the user stay as they are.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context as _;
use gpui::accesskit::Role;
use gpui::{AnyElement, ClickEvent, ClipboardItem, Context, Div, IntoElement, Task, div, prelude::*, px};

use super::code::Want;
use super::kit::{button, icon_button, line, link, note, select, tap, theme, tip};
use super::menu::{Item, item};
use super::project::Project;
use super::side::{file_name, folder_name, status_color, status_letter};
use super::{Command, Khana, Side, header::with_key};
use crate::core::document::Document;
use crate::core::git::{Change, Status};
use crate::core::pulls::{Account, Login, Pull, SignIn, Step, accounts, token};
use crate::icons::Icon;

/// How many files the panel lists. The keys go through all of them.
const FILES: usize = 300;

/// The open pull requests of a project.
#[derive(Default)]
pub struct Pulls {
    pub ready: bool,
    accounts: Vec<Account>,
    pub list: Vec<Pull>,
    problems: Vec<String>,
    _work: Option<Task<()>>,
}

/// A pull request in front of the user's own files.
pub struct Reading {
    pub pull: Pull,
    /// The branch it is compared with. At first the one it wants to go into.
    pub into: String,
    /// All branches on its server.
    branches: Vec<String>,
    /// Whether the changes are read.
    pub ready: bool,
    pub changes: Vec<Change>,
    /// The change on screen.
    pub at: usize,
    pub document: Option<Arc<Document>>,
    /// Where to go once the file is read.
    want: Want,
    _work: Option<Task<()>>,
}

/// The browser sign-in that waits for the user.
pub struct Signing {
    host: String,
    /// The code to enter, and the page.
    code: Option<(String, String)>,
    _tool: SignIn,
    _work: Task<()>,
}

impl Khana {
    /// Asks the servers again, if the panel is on screen.
    pub fn read_pulls(&mut self, cx: &mut Context<Self>) {
        let shown = self.side == Some(Side::Pulls);
        let tools = vec![self.tools()];
        let Some(project) = self.current_mut().filter(|it| shown && it.has_git()) else { return };
        let Some(engine) = project.engine.clone() else { return };
        let root = project.root.clone();
        project.pulls._work = Some(cx.spawn(async move |this, cx| {
            let find = cx.background_spawn({
                let tools = tools.clone();
                async move {
                    let urls = engine.repo().and_then(|repo| repo.remotes().ok()).unwrap_or_default();
                    accounts(&urls, &tools)
                }
            });
            let mut asked = Vec::new();
            for mut account in find.await {
                let mut token = None;
                if account.login != Login::Tool {
                    let saved = cx.update(|cx| cx.read_credentials(&account.key())).await;
                    token = saved.ok().flatten().and_then(|saved| String::from_utf8(saved.1).ok());
                }
                if token.is_some() {
                    account.login = Login::Token;
                }
                asked.push((account, token));
            }
            let ask = cx.background_spawn(async move {
                let list = |(account, token): (Account, Option<String>)| {
                    let known = matches!(account.login, Login::Tool | Login::Token);
                    let found = if known { account.list(token.as_deref(), &tools) } else { Ok(Vec::new()) };
                    (account, found)
                };
                asked.into_iter().map(list).collect::<Vec<_>>()
            });
            let found = ask.await;
            this.update(cx, |this, cx| {
                let Some(project) = this.projects.get_mut(&root) else { return };
                let mut pulls =
                    Pulls { ready: true, _work: project.pulls._work.take(), ..Default::default() };
                for (account, found) in found {
                    pulls.accounts.push(account);
                    match found {
                        Ok(found) => pulls.list.extend(found),
                        Err(error) => pulls.problems.push(format!("{error:#}")),
                    }
                }
                project.pulls = pulls;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Signs in with the browser, through the tool of the server.
    fn sign_in(&mut self, account: &Account, cx: &mut Context<Self>) {
        let host = account.host.clone();
        let (tool, steps) = match SignIn::start(account.kind, &host, &[self.tools()]) {
            Ok(started) => started,
            Err(error) => return self.fail(format!("{error:#}"), cx),
        };
        let work = cx.spawn(async move |this, cx| {
            while let Ok(step) = steps.recv().await {
                let go_on = this.update(cx, |this, cx| {
                    cx.notify();
                    match (step, &mut this.signing) {
                        (Step::Code { code, url }, Some(signing)) => signing.code = Some((code, url)),
                        (Step::Done(last), Some(signing)) => {
                            // Without a code the tool has not even started to wait.
                            if signing.code.is_none() {
                                this.fail(format!("The sign-in did not start. {last}"), cx);
                            }
                            this.read_pulls(cx);
                            return false;
                        }
                        _ => {}
                    }
                    true
                });
                if !go_on.unwrap_or(false) {
                    break;
                }
            }
            this.update(cx, |this, _| this.signing = None).ok();
        });
        self.asking_token = None;
        self.signing = Some(Signing { host, code: None, _tool: tool, _work: work });
        cx.notify();
    }

    /// Keeps the token from the clipboard in the keychain of the system.
    fn paste_token(&mut self, account: &Account, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        let token = match token(&text) {
            Ok(token) => token,
            Err(error) => return self.fail(format!("{error:#}"), cx),
        };
        let save = cx.write_credentials(&account.key(), "khana", token.as_bytes());
        self.asking_token = None;
        self.after_keychain(save, cx);
    }

    fn forget_token(&mut self, account: &Account, cx: &mut Context<Self>) {
        let forget = cx.delete_credentials(&account.key());
        self.after_keychain(forget, cx);
    }

    fn after_keychain(&mut self, work: Task<anyhow::Result<()>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.fail(format!("The keychain did not take the change: {error:#}"), cx);
                }
                this.read_pulls(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Reads a pull request from its server and shows its first change.
    pub fn open_pull(&mut self, pull: &Pull, cx: &mut Context<Self>) {
        self.finish_edit(cx);
        self.leave(cx);
        self.follow = false;
        self.settings_view_diff();
        self.show_view(cx);
        let Some(project) = self.current_mut() else { return };
        project.pull = Some(Reading {
            pull: pull.clone(),
            into: String::new(),
            branches: Vec::new(),
            ready: false,
            changes: Vec::new(),
            at: 0,
            document: None,
            want: Want::Hunk(0),
            _work: None,
        });
        self.compare_pull(&pull.into, cx);
    }

    /// Reads what the pull request in front changes against a branch of its server.
    pub fn compare_pull(&mut self, into: &str, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        let (Some(engine), Some(reading)) = (project.engine.clone(), &mut project.pull) else { return };
        (reading.into, reading.ready, reading.document) = (into.into(), false, None);
        reading.changes.clear();
        let (root, asked, into) = (project.root.clone(), reading.pull.clone(), into.to_string());
        let read = cx.background_spawn(async move {
            let repo = engine.repo().context("This folder has no Git repository")?;
            repo.incoming(&asked.remote, &asked.head(), &into)
        });
        let work = cx.spawn(async move |this, cx| {
            let changes = read.await;
            this.update(cx, |this, cx| {
                let Some(project) = this.projects.get_mut(&root) else { return };
                match (changes, &mut project.pull) {
                    (Ok((changes, branches)), Some(reading)) => {
                        (reading.changes, reading.branches, reading.ready) = (changes, branches, true);
                        this.read_pull_file(&root, 0, Want::Hunk(0), cx);
                        cx.notify();
                    }
                    (Ok(_), None) => {}
                    (Err(error), _) => {
                        this.close_pull(&root, cx);
                        this.fail(format!("The pull request could not be read. {error:#}"), cx);
                    }
                }
            })
            .ok();
        });
        reading._work = Some(work);
        self.code.update(cx, |code, cx| code.show(None, None, cx));
        self.show_problems(cx);
        cx.notify();
    }

    /// What a pull request can be compared with, its own target first.
    pub fn pull_bases(&self, project: &Project) -> Vec<Item> {
        let Some(reading) = &project.pull else { return Vec::new() };
        let mut names: Vec<&String> = reading.branches.iter().collect();
        names.sort_by_key(|name| **name != reading.pull.into);
        let choice = |name: &String| {
            let into = name.clone();
            Item {
                on: *name == reading.into,
                ..item(name.clone(), move |this, _, cx| this.compare_pull(&into, cx))
            }
        };
        names.into_iter().map(choice).collect()
    }

    /// Goes back to the user's own files.
    pub fn close_pull(&mut self, root: &std::path::Path, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get_mut(root) else { return };
        if project.pull.take().is_some() && self.is_open(root) {
            self.code.update(cx, |code, cx| code.show(None, None, cx));
            self.show_file(None, cx);
            self.show_problems(cx);
        }
        cx.notify();
    }

    fn read_pull_file(&mut self, root: &PathBuf, at: usize, want: Want, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get_mut(root) else { return };
        let (Some(engine), Some(reading)) = (project.engine.clone(), &mut project.pull) else { return };
        let Some(change) = reading.changes.get(at).cloned() else { return };
        (reading.at, reading.want) = (at, want);
        let read = cx.background_spawn(async move { engine.past(&change) });
        let root = root.clone();
        reading._work = Some(cx.spawn(async move |this, cx| {
            let document = read.await;
            this.update(cx, |this, cx| {
                let front = this.is_open(&root);
                let Some(project) = this.projects.get_mut(&root) else { return };
                let Some(reading) = &mut project.pull else { return };
                match document {
                    Ok(document) => {
                        let document = Arc::new(document);
                        reading.document = Some(document.clone());
                        let want = reading.want;
                        if front {
                            this.code.update(cx, |code, cx| {
                                code.marks = Vec::new();
                                code.show(Some(document), Some(want), cx);
                            });
                        }
                    }
                    Err(error) => this.fail(format!("{error:#}"), cx),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Goes to the next or the previous change of the pull request in front, through its files.
    pub fn step_pull(&mut self, forward: bool, cx: &mut Context<Self>) {
        let hunk = self.code.read(cx).hunk;
        let Some(project) = self.current() else { return };
        let Some(reading) = &project.pull else { return };
        let (root, at, count) = (project.root.clone(), reading.at, reading.changes.len());
        let hunks = reading.document.as_ref().map_or(0, |it| it.hunks.len());
        let next = if forward { hunk + 1 } else { hunk.wrapping_sub(1) };
        if next < hunks {
            return self.code.update(cx, |code, cx| code.go(Want::Hunk(next), cx));
        }
        if count > 0 {
            let to = if forward { at + 1 } else { at + count - 1 } % count;
            self.read_pull_file(&root, to, Want::Hunk(if forward { 0 } else { usize::MAX }), cx);
        }
    }

    pub fn pulls_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let project = self.current()?;
        let area = div().id("pulls").flex_1().min_h_0().overflow_y_scroll().px(px(8.)).pb(px(12.));
        if project.ready && !project.has_git() {
            return Some(area.child(note("This folder has no Git repository.", t)).into_any_element());
        }
        let pulls = &project.pulls;
        if !pulls.ready {
            return Some(area.child(note("Asking GitHub and GitLab…", t)).into_any_element());
        }
        let accounts = pulls.accounts.iter().enumerate().map(|(at, account)| self.account(at, account, cx));
        let accounts: Vec<_> = accounts.collect();
        let rows = pulls.list.iter().enumerate().map(|(at, pull)| {
            let reading = project.pull.as_ref().filter(|reading| reading.pull == *pull);
            let (open, root, pick) = (reading.is_some(), project.root.clone(), pull.clone());
            div()
                .flex()
                .flex_col()
                .child(
                    tap(("pull", at), pull.title.clone(), t)
                        .aria_expanded(open)
                        .flex_col()
                        .items_start()
                        .gap(px(3.))
                        .p(px(8.))
                        .rounded(px(6.))
                        .map(|it| if open { it.bg(t.sel) } else { it.hover(|style| style.bg(t.sel)) })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if open { this.close_pull(&root, cx) } else { this.open_pull(&pick, cx) }
                        }))
                        .child(div().w_full().line_height(px(17.5)).child(pull.title.clone()))
                        .child(line(pull.about()).max_w_full().text_size(px(11.)).text_color(t.muted)),
                )
                .children(reading.map(|reading| self.pull_files(reading, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let known = pulls.accounts.iter().any(|it| matches!(it.login, Login::Tool | Login::Token));
        let empty = match (known, rows.is_empty() && pulls.problems.is_empty()) {
            (_, false) => None,
            (true, true) => Some("No open pull requests in this project."),
            (false, true) => Some("Sign in to see the open pull requests of this project."),
        };
        Some(
            area.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .mx(px(8.))
                    .mb(px(10.))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.))
                    .children(accounts),
            )
            .children(pulls.problems.iter().map(|problem| note(problem.clone(), t).text_color(t.removed)))
            .children(rows)
            .children(empty.map(|text| note(text, t)))
            .into_any_element(),
        )
    }

    fn account(&self, at: usize, account: &Account, cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let tool = account.kind.tool();
        let signing = self.signing.as_ref().filter(|signing| signing.host == account.host);
        let asking = self.asking_token.as_ref() == Some(&account.host);
        let small = |id: &'static str, label: &'static str| button((id, at), label, t).h(px(28.)).px(px(10.));
        let quiet = |text: String| div().text_color(t.muted).child(text);
        let state = div().flex().items_center().gap(px(6.));
        let (to_sign, to_forget, to_paste) = (account.clone(), account.clone(), account.clone());
        let state = match account.login {
            Login::Tool => state.child(quiet(format!("Signed in with {tool}"))),
            Login::Token => state.child(quiet("Signed in with a token".into())).child(
                link(("forget", at), "Remove", t)
                    .on_click(cx.listener(move |this, _, _, cx| this.forget_token(&to_forget, cx))),
            ),
            Login::Browser | Login::Nobody => {
                let host = account.host.clone();
                let browser = account.login == Login::Browser && signing.is_none();
                let why = format!("Install {tool} to sign in with the browser instead");
                state
                    .when(browser, |it| {
                        it.child(
                            small("sign-in", "Sign in")
                                .on_click(cx.listener(move |this, _, _, cx| this.sign_in(&to_sign, cx))),
                        )
                    })
                    .child(
                        link(("token", at), "Use a token", t)
                            .text_color(t.muted)
                            .when(account.login == Login::Nobody, |it| it.tooltip(tip(why)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.asking_token = this.asking_token.take().xor(Some(host.clone()));
                                this.signing = None;
                                cx.notify();
                            })),
                    )
            }
        };
        let more = |text: String, buttons: Div| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .py(px(6.))
                .line_height(px(18.))
                .text_color(t.muted)
                .child(text)
                .child(buttons.flex().flex_wrap().gap(px(6.)))
        };
        let waiting = signing.map(|signing| {
            let give_up = small("give-up", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                this.signing = None;
                cx.notify();
            }));
            let Some((code, url)) = signing.code.clone() else {
                return more("Starting the sign-in…".into(), div().child(give_up));
            };
            let text = format!("Enter {code} on the page that opens. Khana waits here until you are done.");
            let open = small("open-page", "Copy code and open").text_color(t.text).on_click(cx.listener(
                move |_, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                    cx.open_url(&url);
                },
            ));
            more(text, div().child(open).child(give_up))
        });
        let page = account.token_page();
        let paste = asking.then(|| {
            let text = "Make a token that can read this repository and copy it. Khana keeps it in the keychain of this computer.";
            let make = small("make-token", "Make a token")
                .text_color(t.text)
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&page)));
            let paste = small("paste-token", "Paste token")
                .text_color(t.text)
                .on_click(cx.listener(move |this, _, _, cx| this.paste_token(&to_paste, cx)));
            more(text.into(), div().child(make).child(paste))
        });
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .min_h(px(32.))
                    .child(line(account.label()))
                    .child(state.flex_none()),
            )
            .children(waiting)
            .children(paste)
    }

    fn pull_files(&self, reading: &Reading, cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let rest = reading.changes.len().saturating_sub(FILES);
        let rows = reading.changes.iter().take(FILES).enumerate().map(|(at, change)| {
            let name = file_name(&change.path).to_string();
            tap(("pull-file", at), name.clone(), t)
                .gap(px(8.))
                .h(px(28.))
                .pl(px(18.))
                .pr(px(8.))
                .rounded(px(6.))
                .text_color(if at == reading.at { t.strong } else { t.text })
                .map(|it| if at == reading.at { it.bg(t.sel) } else { it.hover(|style| style.bg(t.sel)) })
                .tooltip(tip(change.path.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(root) = this.workspace.open.clone() {
                        this.read_pull_file(&root, at, Want::Hunk(0), cx);
                    }
                }))
                .child(line(name).when(change.status == Status::Deleted, |it| it.line_through()))
                .child(
                    line(folder_name(&change.path).to_string())
                        .flex_1()
                        .text_size(px(11.))
                        .text_color(t.muted),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(status_color(change.status, t))
                        .child(status_letter(change.status)),
                )
        });
        div()
            .flex()
            .flex_col()
            .pt(px(2.))
            .pb(px(6.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(div().text_size(px(12.)).text_color(t.muted).child("Compare with"))
                    .child(
                        select("pull-base", "Compare with", reading.into.clone(), t)
                            .tooltip(tip(self.hint("Compare with another branch", Command::Compare)))
                            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                let items = this.current().map(|it| this.pull_bases(it)).unwrap_or_default();
                                this.open_menu(event.position(), items, window, cx);
                            })),
                    ),
            )
            .when(!reading.ready, |it| it.child(note("Reading its changes…", t)))
            .when(reading.ready && reading.changes.is_empty(), |it| {
                it.child(note(format!("Nothing is different from {}.", reading.into), t))
            })
            .children(rows.collect::<Vec<_>>())
            .when(rest > 0, |it| it.child(note(format!("and {rest} more"), t)))
    }

    /// What stands above a file of a pull request instead of the review buttons.
    pub fn pull_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = theme(cx);
        let project = self.current()?;
        let reading = project.pull.as_ref()?;
        let keys = &self.settings.keys;
        let change = reading.changes.get(reading.at);
        let hunks = reading.document.as_ref().map_or(0, |document| document.hunks.len());
        let place = match hunks {
            0 => "Whole file".to_string(),
            _ => format!("Change {} of {hunks}", self.code.read(cx).hunk + 1),
        };
        let step = |id: &'static str, shape: Icon, label: &str, command: Command, forward: bool| {
            icon_button(id, shape, 32., with_key(label, keys.text(command)), t)
                .border_1()
                .border_color(t.border)
                .bg(t.panel)
                .on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx)))
        };
        let steps = change.filter(|_| reading.document.is_some()).map(|change| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().text_color(t.added).child(format!("+{}", change.added)))
                .child(div().ml(px(4.)).text_color(t.removed).child(format!("−{}", change.removed)))
                .child(div().ml(px(10.)).px(px(6.)).text_color(t.text).whitespace_nowrap().child(place))
                .child(step("previous", Icon::Up, "Previous change", Command::Previous, false))
                .child(step("next", Icon::Down, "Next change", Command::Next, true))
        });
        let (url, root) = (reading.pull.url.clone(), project.root.clone());
        Some(
            div()
                .id("pull-bar")
                .role(Role::Status)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(14.))
                .min_h(px(44.))
                .pl(px(16.))
                .pr(px(12.))
                .py(px(5.))
                .border_b_1()
                .border_color(t.border)
                .text_size(px(12.))
                .text_color(t.muted)
                .child(line(change.map_or(String::new(), |change| change.path.clone())).flex_1())
                .child(div().flex_none().child(format!("{}, read only", reading.pull.name())))
                .children(steps)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(4.))
                        .child(
                            button("pull-browser", "Open in browser", t)
                                .tooltip(tip(
                                    self.hint("Open this pull request in the browser", Command::Browser)
                                ))
                                .text_color(t.text)
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                        )
                        .child(
                            button("pull-close", "Close", t)
                                .text_color(t.text)
                                .tooltip(tip(self.hint("Back to your own files", Command::CloseTab)))
                                .on_click(cx.listener(move |this, _, _, cx| this.close_pull(&root, cx))),
                        ),
                ),
        )
    }
}
