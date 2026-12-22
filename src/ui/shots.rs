//! Pictures of the window for the documentation:
//!
//! ```sh
//! KHANA_SHOTS=docs/images cargo test shots -- --ignored
//! ```

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui::{Context, HeadlessAppContext, Window, WindowHandle, px, size};
use tempfile::TempDir;

use super::bottom::Bottom;
use super::code::{View, Want};
use super::palette::Mode;
use super::servers::State;
use super::{Khana, Note, Popup, Side, prepare};
use crate::core::pty::tests::screen;
use crate::icons::Assets;
use crate::keymap::Keymap;
use crate::theme::ThemeId;

/// Projects as one text: ` ` is a line of both versions, `-` of the old and `+` of the new one.
const DEMO: &str = include_str!("demo.txt");

fn git(folder: &Path, args: &[&str]) {
    let output = Program::new("git").current_dir(folder).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Makes the projects of the demo, with the work of an agent on top of the last commit.
fn projects(folder: &Path) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    let demo = format!("\n{DEMO}");
    let files: Vec<_> = demo.split("\n== ").skip(1).map(|part| part.split_once('\n').unwrap()).collect();
    for new in [false, true] {
        for (head, body) in &files {
            let (path, from) = head.split_once(" < ").map_or((*head, None), |it| (it.0, Some(it.1)));
            let (project, path) = path.split_once('/').unwrap();
            let root = folder.join(project);
            let sign = if new { '-' } else { '+' };
            let lines =
                body.lines().filter(|line| !line.starts_with(sign)).map(|line| line.get(1..).unwrap_or(""));
            let text = lines.map(|line| format!("{line}\n")).collect::<String>();
            let place = root.join(if new { path } else { from.unwrap_or(path) });
            if new && let Some(from) = from {
                fs::remove_file(root.join(from)).unwrap();
            }
            match text.is_empty() {
                true if new => fs::remove_file(place).unwrap(),
                true => {}
                false => write(&place, &text),
            }
            found.insert(project.to_string(), root);
        }
        if !new {
            for root in found.values() {
                git(root, &["init", "-q", "-b", "idle-sessions"]);
                git(root, &["add", "-A"]);
                let who = [
                    "-c",
                    "user.name=Sara",
                    "-c",
                    "user.email=sara@example.com",
                    "-c",
                    "commit.gpgsign=false",
                ];
                git(
                    root,
                    &[&who[..], &["commit", "-q", "-m", "Load settings from the environment"]].concat(),
                );
            }
        }
    }
    found
}

struct Studio {
    cx: HeadlessAppContext,
    window: WindowHandle<Khana>,
    folder: PathBuf,
}

impl Studio {
    fn act(&mut self, act: impl FnOnce(&mut Khana, &mut Window, &mut Context<Khana>)) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.root::<Khana>().flatten().unwrap().update(cx, |khana, cx| act(khana, window, cx));
            })
            .unwrap();
        self.cx.run_until_parked();
        self.cx.advance_clock(Duration::from_secs(5));
        self.cx.run_until_parked();
    }

    /// Waits for a program outside of the window.
    fn wait(&mut self, what: &str, done: impl Fn(&Khana, &gpui::App) -> bool) {
        let start = Instant::now();
        loop {
            let seen = Rc::new(Cell::new(false));
            let (tell, done) = (seen.clone(), &done);
            self.act(|khana, _, cx| tell.set(done(khana, cx)));
            if seen.get() {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn shot(&mut self, name: &str) {
        self.act(|_, window, _| window.refresh());
        let image = self.cx.capture_screenshot(self.window.into()).unwrap();
        image.save(self.folder.join(format!("{name}.png"))).unwrap();
    }
}

#[test]
#[ignore = "makes pictures, only when they are needed"]
fn shots() {
    let folder =
        PathBuf::from(std::env::var("KHANA_SHOTS").expect("KHANA_SHOTS is the folder for the pictures"));
    fs::create_dir_all(&folder).unwrap();
    let (work, data) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let projects = projects(&work.path().canonicalize().unwrap());
    let text = Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(Assets), || {
        gpui_platform::current_headless_renderer()
    });
    cx.allow_parking();
    cx.update(prepare);
    let path = data.path().to_path_buf();
    let window = cx
        .open_window(size(px(1440.), px(900.)), |window, cx| {
            gpui::AppContext::new(cx, |cx| {
                let mut khana = Khana::new(path, false, window, cx);
                khana.shell = "/bin/sh".into();
                khana
            })
        })
        .unwrap();
    let mut studio = Studio { cx, window, folder };
    let root = |name: &str| projects[name].clone();

    for name in
        ["shop-web", "shop-api", "shop-admin", "web-app", "cli-tool", "infra", "docs-site", "api-server"]
    {
        let root = root(name);
        studio.act(move |khana, window, cx| khana.add_project(&root, window, cx));
    }
    let (web, api, admin) = (root("shop-web"), root("shop-api"), root("shop-admin"));
    studio.act(move |khana, window, cx| khana.join(&api, &web, window, cx));
    let web = root("shop-web");
    studio.act(move |khana, window, cx| khana.join(&admin, &web, window, cx));
    let (server, app, shop) = (root("api-server"), root("web-app"), root("shop-web"));
    studio.act(move |khana, _, cx| {
        khana.rename = None;
        khana.workspace.rename(0, "Shop");
        let last = khana.workspace.slots.pop().unwrap();
        khana.workspace.slots.insert(0, last);
        khana.go_project(&server, cx);
        let ages =
            [("internal/auth/session.go", 2), ("internal/auth/limits.go", 5), ("internal/db/store.go", 9)];
        let project = khana.projects.get_mut(&server).unwrap();
        for (path, minutes) in ages {
            let time = SystemTime::now() - Duration::from_secs(minutes * 60 + 5);
            project.listing.times.insert(path.into(), time);
        }
        let paths: Vec<_> = project.listing.scan.changes.iter().map(|change| change.path.clone()).collect();
        project.authors.extend(paths.into_iter().map(|path| (path, "Claude Code")));
        (project.agent, project.working) = (Some("Claude Code"), true);
        let ago = |minutes: u64| SystemTime::now() - Duration::from_secs(minutes * 60 + 5);
        khana.notes = vec![
            Note { root: app.clone(), agent: Some("Codex"), time: ago(1) },
            Note { root: shop, agent: Some("Claude Code"), time: ago(12) },
        ];
        khana.toast = Some(app);
        khana.pick("internal/auth/limits.go", None, cx);
        khana.pick("internal/auth/session.go", Some(Want::Hunk(0)), cx);
    });
    studio.shot("main");

    studio.act(|khana, _, cx| {
        khana.toast = None;
        khana.set_view(View::Split, cx);
        khana.code.update(cx, |code, cx| code.go(Want::Hunk(2), cx));
    });
    studio.shot("side-by-side");
    studio.act(|khana, _, cx| {
        khana.set_view(View::Unified, cx);
        khana.set_viewed("internal/auth/limits.go", true, cx);
        khana.show_side(Some(Side::Changes), cx);
    });
    studio.shot("changes");
    studio.act(|khana, window, cx| khana.open_palette(Mode::All, window, cx));
    studio.shot("search");
    studio.act(|khana, window, cx| {
        khana.change_settings(cx, |settings| settings.keys.keymap = Keymap::VsCode);
        khana.open_palette(Mode::Actions, window, cx);
    });
    studio.shot("palette");
    studio.act(|khana, window, cx| {
        khana.change_settings(cx, |settings| settings.keys.keymap = Keymap::JetBrains);
        khana.close_popup(window, cx);
        khana.show_side(Some(Side::Project), cx);
        khana.settings_open = true;
        cx.notify();
    });
    studio.shot("settings");
    studio.act(|khana, _, cx| {
        khana.settings_open = false;
        khana.popup = Some(Popup::Bell);
        cx.notify();
    });
    studio.shot("notifications");
    studio.act(|khana, window, cx| {
        khana.close_popup(window, cx);
        khana.show_bottom(Some(Bottom::Terminal), window, cx);
    });
    let typed = |khana: &Khana, text: &str| {
        let terminal = khana.current().unwrap().terminal.as_ref().unwrap().clone();
        (terminal, text.to_string())
    };
    for (command, answer) in [
        ("PS1='$ '; clear\r", "$"),
        ("git status --short\r", "?? internal/auth/limits.go"),
        ("git --no-pager log --format='%h %an: %s'\r", "Sara:"),
    ] {
        studio.act(|khana, _, cx| typed(khana, "").0.read(cx).session.send(command.as_bytes()));
        studio.wait(answer, |khana, cx| {
            let (terminal, answer) = typed(khana, answer);
            let text = screen(&terminal.read(cx).session.term.lock());
            text.contains(&answer) && text.ends_with('$')
        });
    }
    studio.shot("terminal");
    studio.act(|khana, window, cx| {
        khana.show_side(Some(Side::Structure), cx);
        khana.show_bottom(Some(Bottom::Problems), window, cx);
        khana.choose_server(cx);
        khana.code.update(cx, |code, cx| code.go(Want::Hunk(4), cx));
    });
    studio.wait("gopls", |khana, _| khana.helper.as_ref().is_some_and(|it| !it.problems.is_empty()));
    studio.shot("problems");
    let infra = root("infra");
    studio.act(move |khana, window, cx| {
        khana.show_side(Some(Side::Project), cx);
        khana.show_bottom(None, window, cx);
        khana.go_project(&infra, cx);
        khana.pick("main.tf", None, cx);
        khana.choose_server(cx);
    });
    studio
        .wait("terraform-ls", |khana, _| khana.helper.as_ref().is_some_and(|it| it.state == State::Missing));
    studio.shot("server-offer");
    let web = root("shop-web");
    studio.act(move |khana, window, cx| {
        khana.helper = None;
        khana.go_project(&web, cx);
        let items = khana.member_items(&web);
        khana.open_menu(gpui::point(px(420.), px(90.)), items, window, cx);
    });
    studio.shot("group");
    let server = root("api-server");
    studio.act(move |khana, window, cx| {
        khana.close_popup(window, cx);
        khana.go_project(&server, cx);
    });
    for id in ThemeId::ALL {
        studio.act(move |khana, _, cx| khana.change_settings(cx, |settings| settings.theme = id));
        studio.shot(&format!("theme-{}", id.theme().name.to_lowercase()));
    }
}
