//! The Git panel: the branches and the last commits.

use std::time::{Duration, UNIX_EPOCH};

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::kit::{CODE_FONT, heading, line, note, tap, theme, tip};
use super::{Command, Khana, Side, ago, counted};
use crate::core::git::{Branch, Commit};

/// How many commits the panel shows.
const COMMITS: usize = 100;
/// How many files of a commit it names.
const FILES: usize = 50;

pub struct History {
    pub branches: Vec<Branch>,
    pub commits: Vec<Commit>,
    /// The commit that is open, and its files.
    pub open: Option<(String, Vec<String>)>,
}

impl Khana {
    /// Reads branches and commits in the background, if the panel is on screen.
    pub fn read_history(&mut self, cx: &mut Context<Self>) {
        let shown = self.side == Some(Side::Git);
        let Some(project) = self.current_mut().filter(|it| shown && it.has_git()) else { return };
        let Some(engine) = project.engine.clone() else { return };
        let root = project.root.clone();
        let read = cx.background_spawn(async move {
            let Some(repo) = engine.repo() else { return Ok(Default::default()) };
            anyhow::Ok((repo.branches()?, repo.log(COMMITS)?))
        });
        project.reading_history = Some(cx.spawn(async move |this, cx| {
            let found = read.await;
            this.update(cx, |this, cx| {
                let Some(project) = this.projects.get_mut(&root) else { return };
                match found {
                    Ok((branches, commits)) => {
                        let open = project.history.take().and_then(|history| history.open);
                        project.history = Some(History { branches, commits, open });
                    }
                    Err(error) => this.fail(format!("{error:#}"), cx),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Shows the files of a commit, or hides them again.
    pub fn open_commit(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.current_mut() else { return };
        let (Some(engine), Some(history)) = (project.engine.clone(), &mut project.history) else { return };
        cx.notify();
        if history.open.take().is_some_and(|open| open.0 == id) {
            return;
        }
        let (root, id) = (project.root.clone(), id.to_string());
        let read = cx.background_spawn(async move {
            let Some(repo) = engine.repo() else { return Ok((id, Vec::new())) };
            let changes = repo.between(None, &id)?;
            anyhow::Ok((id, changes.into_iter().map(|change| change.path).collect()))
        });
        cx.spawn(async move |this, cx| {
            let found = read.await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(open) => {
                        let project = this.projects.get_mut(&root);
                        if let Some(history) = project.and_then(|project| project.history.as_mut()) {
                            history.open = Some(open);
                        }
                    }
                    Err(error) => this.fail(format!("{error:#}"), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn history_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme(cx);
        let project = self.current()?;
        let area = div().id("history").flex_1().min_h_0().overflow_y_scroll().px(px(8.)).pb(px(12.));
        if project.ready && !project.has_git() {
            return Some(area.child(note("This folder has no Git repository.", t)).into_any_element());
        }
        let Some(history) = &project.history else { return Some(area.into_any_element()) };
        let branches = history.branches.iter().enumerate().map(|(at, branch)| {
            div()
                .id(("branch", at))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .px(px(8.))
                .rounded(px(6.))
                .text_color(if branch.current { t.strong } else { t.text })
                .when(branch.current, |it| it.bg(t.sel))
                .child(line(branch.name.clone()).flex_1())
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(px(11.))
                        .text_color(t.muted)
                        .child(state(branch)),
                )
        });
        let commits = history.commits.iter().map(|commit| {
            let files = history.open.as_ref().filter(|open| open.0 == commit.id).map(|open| &open.1);
            let when = ago(UNIX_EPOCH + Duration::from_secs(commit.time.max(0) as u64));
            let id = commit.id.clone();
            let rest = files.map_or(0, |files| files.len().saturating_sub(FILES));
            tap(gpui::ElementId::Name(commit.id.clone().into()), commit.subject.clone(), t)
                .aria_expanded(files.is_some())
                .flex_col()
                .items_start()
                .gap(px(3.))
                .p(px(8.))
                .rounded(px(6.))
                .map(|it| if files.is_some() { it.bg(t.sel) } else { it.hover(|style| style.bg(t.sel)) })
                .on_click(cx.listener(move |this, _, _, cx| this.open_commit(&id, cx)))
                .child(div().w_full().line_height(px(17.5)).child(commit.subject.clone()))
                .child(
                    line(format!("{}, {when}", commit.author))
                        .max_w_full()
                        .text_size(px(11.))
                        .text_color(t.muted),
                )
                .children(files.map(|files| {
                    div()
                        .w_full()
                        .pt(px(4.))
                        .font_family(CODE_FONT)
                        .text_size(px(11.5))
                        .line_height(px(18.4))
                        .children(files.iter().take(FILES).map(|path| line(path.clone())))
                        .when(files.is_empty(), |it| it.child("No files"))
                        .when(rest > 0, |it| it.child(format!("and {rest} more")))
                }))
        });
        let pending = project.listing.scan.pending;
        let open = (pending > 0).then(|| {
            tap("not-committed", "Not committed yet", t)
                .justify_between()
                .gap(px(8.))
                .h(px(34.))
                .px(px(8.))
                .rounded(px(6.))
                .hover(|style| style.bg(t.sel))
                .tooltip(tip(self.hint("Show the changes", Command::Changes)))
                .on_click(cx.listener(|this, _, _, cx| this.show_side(Some(Side::Changes), cx)))
                .child(div().text_color(t.strong).child("Not committed yet"))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(t.modified)
                        .child(counted(pending, "file", "files")),
                )
        });
        Some(
            area.children(open)
                .child(heading("Branches", t).mt(px(4.)).mx(px(8.)).mb(px(6.)))
                .children(branches)
                .child(heading("Commits", t).mt(px(16.)).mx(px(8.)).mb(px(6.)))
                .children(commits)
                .when(history.commits.is_empty(), |it| it.child(note("No commits yet.", t)))
                .into_any_element(),
        )
    }
}

/// What to know about a branch: how far it is from the main branch, or how old it is.
fn state(branch: &Branch) -> String {
    match branch.ahead_behind {
        Some((0, 0)) => "up to date".into(),
        Some((0, behind)) => format!("{behind} behind main"),
        Some((ahead, 0)) if branch.current => format!("{ahead} ahead of main"),
        Some((ahead, behind)) if branch.current => format!("{ahead} ahead, {behind} behind main"),
        _ => {
            let age = ago(UNIX_EPOCH + Duration::from_secs(branch.time.max(0) as u64));
            age.strip_suffix(" ago").map(|age| format!("{age} old")).unwrap_or(age)
        }
    }
}
