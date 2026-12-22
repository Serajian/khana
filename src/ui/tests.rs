//! The whole window, with real repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use tempfile::TempDir;

use super::bottom::Bottom;
use super::code::{View, Want};
use super::servers::State;
use super::{Khana, Popup, Side, prepare};
use crate::core::git::tests::Fixture;
use crate::core::git::{Base, Status};
use crate::core::pty::tests::screen as screen_text;
use crate::core::review::Viewed;
use crate::core::watch::Event;
use crate::core::workspace::Slot;
use crate::keymap::{Command, Keymap};

struct Screen {
    khana: Entity<Khana>,
    cx: VisualTestContext,
}

/// Lines `0..count`, with `edits` written differently.
fn text(count: usize, edits: &[usize]) -> String {
    let line = |at| if edits.contains(&at) { format!("line {at} is new\n") } else { format!("line {at}\n") };
    (0..count).map(line).collect()
}

impl Screen {
    fn open(data: &TempDir, cx: &mut TestAppContext) -> Screen {
        cx.update(prepare);
        let data = data.path().to_path_buf();
        cx.executor().allow_parking();
        let window = cx.add_window(|window, cx| {
            let mut khana = Khana::new(data, false, window, cx);
            khana.shell = "/bin/sh".into();
            khana
        });
        let khana = window.root(cx).unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.run_until_parked();
        Screen { khana, cx }
    }

    /// Opens the window with projects in it.
    fn with(projects: &[&Fixture], data: &TempDir, cx: &mut TestAppContext) -> Screen {
        let mut screen = Self::open(data, cx);
        for project in projects {
            screen.add(project);
        }
        screen
    }

    /// Lets everything that waits a moment happen.
    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.executor().advance_clock(Duration::from_secs(5));
        self.cx.run_until_parked();
    }

    fn add(&mut self, project: &Fixture) {
        let path = project.dir.path().to_path_buf();
        let khana = self.khana.clone();
        self.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.add_project(&path, window, cx)));
        self.settle();
    }

    fn act(&mut self, act: impl FnOnce(&mut Khana, &mut gpui::Context<Khana>)) {
        self.khana.clone().update(&mut self.cx, act);
        self.settle();
    }

    fn run(&mut self, command: Command) {
        let khana = self.khana.clone();
        self.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.run(command, window, cx)));
        self.settle();
    }

    /// Waits for a program outside of the window.
    fn wait(&mut self, what: &str, done: impl Fn(&Khana, &gpui::App) -> bool) {
        let start = Instant::now();
        while !self.khana.read_with(&self.cx, &done) {
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(10));
            self.settle();
        }
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.settle();
    }

    /// Says that an agent has written a file.
    fn edit(&mut self, project: &Fixture, path: &str, text: &str) {
        project.write(path, text);
        let root = root(project);
        self.act(|khana, cx| khana.saw(&root, vec![Event::File(path.into())], cx));
    }

    fn get<T>(&self, get: impl FnOnce(&Khana) -> T) -> T {
        self.khana.read_with(&self.cx, |khana, _| get(khana))
    }

    fn file(&self) -> Option<String> {
        self.get(|khana| khana.current()?.shown.file.clone())
    }

    fn hunk(&self) -> usize {
        self.khana.read_with(&self.cx, |khana, cx| khana.code.read(cx).hunk)
    }

    fn hunks(&self) -> usize {
        self.get(|khana| khana.current().unwrap().open_document().map_or(0, |it| it.hunks.len()))
    }

    fn changed(&self) -> Vec<String> {
        self.get(|khana| {
            let changes = &khana.current().unwrap().listing.scan.changes;
            changes.iter().map(|change| change.path.clone()).collect()
        })
    }

    fn results(&self) -> Vec<String> {
        self.get(|khana| match &khana.popup {
            Some(Popup::Palette(palette)) => palette.entries.iter().map(|it| it.label.to_string()).collect(),
            _ => panic!("the palette is closed"),
        })
    }
}

fn root(project: &Fixture) -> PathBuf {
    project.dir.path().canonicalize().unwrap()
}

fn disk(project: &Fixture, path: &str) -> String {
    fs::read_to_string(project.dir.path().join(path)).unwrap()
}

fn two_changes() -> Fixture {
    let project = Fixture::with(&[("a.go", &text(60, &[])), ("b.go", &text(60, &[])), ("same.go", "same\n")]);
    project.write("a.go", text(60, &[5, 40]));
    project.write("b.go", text(60, &[20]));
    project
}

#[gpui::test]
fn a_new_project_shows_its_first_change(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let screen = Screen::with(&[&project], &data, cx);
    assert_eq!(screen.file().as_deref(), Some("a.go"));
    assert_eq!((screen.hunks(), screen.changed()), (2, vec!["a.go".to_string(), "b.go".to_string()]));
}

#[gpui::test]
fn steps_go_through_all_changes_and_start_again(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push((screen.file().unwrap(), screen.hunk()));
        screen.keys("f7");
    }
    let place = |file: &str, hunk| (file.to_string(), hunk);
    assert_eq!(seen, [place("a.go", 0), place("a.go", 1), place("b.go", 0), place("a.go", 0)]);
    screen.keys("shift-f7 shift-f7 shift-f7");
    assert_eq!((screen.file().unwrap(), screen.hunk()), place("a.go", 1));
}

#[gpui::test]
fn accept_takes_a_change_off_the_list_and_restore_brings_it_back(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.resolve(true, cx));
    assert_eq!((screen.hunks(), screen.hunk()), (1, 0));
    assert_eq!(disk(&project, "a.go"), text(60, &[5, 40]));
    screen.act(|khana, cx| khana.resolve(true, cx));
    assert_eq!(screen.changed(), ["b.go"]);
    assert_eq!(screen.file().as_deref(), Some("a.go"), "the file stays open, so Restore is in reach");
    screen.act(|khana, cx| khana.restore(cx));
    assert_eq!((screen.changed().len(), screen.hunks()), (2, 1));
}

#[gpui::test]
fn reject_puts_the_old_code_back_on_disk(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.code.update(cx, |code, cx| code.go(Want::Hunk(1), cx)));
    screen.act(|khana, cx| khana.resolve(false, cx));
    assert_eq!(disk(&project, "a.go"), text(60, &[5]));
    assert_eq!((screen.hunks(), screen.hunk()), (1, 0));
    screen.act(|khana, cx| khana.restore(cx));
    assert_eq!(disk(&project, "a.go"), text(60, &[5, 40]));
}

#[gpui::test]
fn reject_refuses_a_file_that_changed_in_the_meantime(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    project.write("a.go", "all new\n");
    screen.act(|khana, cx| khana.resolve(false, cx));
    assert_eq!(disk(&project, "a.go"), "all new\n");
    assert!(screen.get(|khana| khana.notice.clone()).unwrap().contains("changed in the meantime"));
}

#[gpui::test]
fn a_commit_empties_the_list(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.commit(cx));
    assert_eq!(screen.changed().len(), 2, "a commit needs a message");
    let message = screen.get(|khana| khana.current().unwrap().message.clone());
    message.update(&mut screen.cx, |message, cx| message.set("Second", cx));
    screen.act(|khana, cx| khana.commit(cx));
    assert_eq!(screen.changed(), Vec::<String>::new());
    assert_eq!(project.git(&["log", "-1", "--format=%s"]), "Second");
    assert_eq!(message.read_with(&screen.cx, |message, _| message.text().to_string()), "");
}

#[gpui::test]
fn follow_goes_where_the_agent_writes(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.edit(&project, "same.go", "other\n");
    assert_eq!(screen.file().as_deref(), Some("a.go"), "nobody asked to follow");
    screen.keys("alt-f");
    screen.edit(&project, "b.go", &text(60, &[20, 50]));
    assert_eq!((screen.file().as_deref(), screen.hunk()), (Some("b.go"), 1));
    screen.edit(&project, "b.go", &text(60, &[3, 20, 50]));
    assert_eq!(screen.hunk(), 0, "the newest change is the first one now");
    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    assert!(!screen.get(|khana| khana.follow));
}

#[gpui::test]
fn a_viewed_file_that_changes_again_says_so(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.keys("alt-v");
    assert_eq!(screen.get(|khana| khana.current().unwrap().viewed("a.go")), Viewed::Yes);
    screen.edit(&project, "a.go", &text(60, &[5, 41]));
    assert_eq!(screen.get(|khana| khana.current().unwrap().viewed("a.go")), Viewed::Again);
}

#[gpui::test]
fn an_agent_that_stops_in_another_project_leaves_a_note(cx: &mut TestAppContext) {
    let (one, two, data) = (two_changes(), two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&one, &two], &data, cx);
    screen.act(|khana, _| khana.settings.done_after = 0);
    screen.edit(&two, "a.go", "x\n");
    screen.act(|khana, cx| khana.look_at_agents(cx));
    assert_eq!(screen.get(|khana| khana.notes.len()), 0, "that project is in front");
    let first = root(&one);
    screen.act(|khana, _| khana.sample.agents = vec![(first.clone(), "Codex")]);
    screen.act(|khana, cx| khana.look_at_agents(cx));
    screen.edit(&one, "a.go", "x\n");
    screen.act(|khana, _| khana.sample.agents.clear());
    screen.act(|khana, cx| khana.look_at_agents(cx));
    let note = screen.get(|khana| khana.notes.first().map(|note| (note.root.clone(), note.agent)));
    assert_eq!(note, Some((first.clone(), Some("Codex"))));
    screen.act(|khana, cx| khana.go_project(&first, cx));
    assert_eq!(screen.get(|khana| (khana.notes.len(), khana.toast.clone())), (0, None));
}

#[gpui::test]
fn dropping_a_project_on_another_makes_a_group_to_name(cx: &mut TestAppContext) {
    let (one, two, data) = (two_changes(), two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&one, &two], &data, cx);
    let (first, second) = (root(&one), root(&two));
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.join(&second, &first, window, cx)));
    screen.settle();
    screen.cx.simulate_input("Shop");
    screen.keys("enter");
    let name = screen.get(|khana| match &khana.workspace.slots[..] {
        [Slot::Group { name, projects, .. }] => Some((name.clone(), projects.len())),
        _ => None,
    });
    assert_eq!(name, Some(("Shop".into(), 2)));
    assert!(screen.get(|khana| khana.rename.is_none()));
}

#[gpui::test]
fn everything_is_back_after_a_restart(cx: &mut TestAppContext) {
    let (one, two, data) = (two_changes(), two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&one, &two], &data, cx);
    screen.act(|khana, cx| khana.pick("b.go", None, cx));
    screen.act(|khana, cx| khana.pick("same.go", None, cx));
    screen.act(|khana, cx| khana.set_view(View::Split, cx));
    screen.act(|khana, cx| khana.show_side(Some(Side::Changes), cx));
    screen.act(|khana, cx| khana.change_settings(cx, |settings| settings.wrap = true));
    screen.act(|khana, cx| khana.save_session(cx));
    let screen = Screen::open(&data, cx);
    assert_eq!(screen.file().as_deref(), Some("same.go"));
    let (tabs, projects, view, side, wrap) = screen.get(|khana| {
        let tabs = khana.current().unwrap().shown.tabs.iter().map(|tab| tab.path.clone()).collect::<Vec<_>>();
        (tabs, khana.projects.len(), khana.view, khana.side, khana.settings.wrap)
    });
    assert_eq!(tabs, ["a.go", "b.go", "same.go"]);
    assert_eq!((projects, view, side, wrap), (2, View::Split, Some(Side::Changes), true));
}

#[gpui::test]
fn shift_twice_searches_everything(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    project.write("session.go", "package a\n\nfunc Validate() {}\n");
    let mut screen = Screen::with(&[&project], &data, cx);
    for _ in 0..2 {
        screen.cx.simulate_modifiers_change(Modifiers::shift());
        screen.cx.simulate_modifiers_change(Modifiers::none());
    }
    screen.cx.simulate_input("valid");
    screen.settle();
    assert_eq!(screen.results(), ["Validate"]);
    screen.keys("enter");
    assert_eq!(screen.file().as_deref(), Some("session.go"));
    assert!(screen.get(|khana| khana.popup.is_none()));
}

#[gpui::test]
fn a_capital_letter_does_not_open_the_search(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.cx.simulate_modifiers_change(Modifiers::shift());
    screen.keys("shift-a");
    screen.cx.simulate_modifiers_change(Modifiers::none());
    screen.cx.simulate_modifiers_change(Modifiers::shift());
    assert!(screen.get(|khana| khana.popup.is_none()));
}

#[gpui::test]
fn the_vs_code_palette_listens_to_signs(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.change_settings(cx, |settings| settings.keys.keymap = Keymap::VsCode));
    screen.run(Command::Files);
    screen.cx.simulate_input(":31");
    assert_eq!(screen.results(), ["Go to line 31"]);
    screen.keys("enter");
    assert_eq!(screen.khana.read_with(&screen.cx, |khana, cx| khana.code.read(cx).line), Some(30));
    screen.run(Command::Files);
    screen.cx.simulate_input(">theme nord");
    assert_eq!(screen.results(), ["Theme: Nord"]);
    screen.run(Command::Text);
    screen.cx.simulate_input("LINE 20 is");
    screen.settle();
    assert_eq!(screen.results(), ["line 20 is new"]);
}

#[gpui::test]
fn a_custom_key_works_and_leaves_its_old_command(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.change_settings(cx, |settings| settings.keys.keymap = Keymap::Custom));
    screen.act(|khana, _| khana.recording = Some(Command::Wrap));
    screen.keys("f7");
    assert_eq!(screen.get(|khana| khana.recording), None);
    screen.keys("f7");
    assert_eq!((screen.hunk(), screen.get(|khana| khana.settings.wrap)), (0, true));
}

#[gpui::test]
fn an_edit_is_saved_and_keeps_windows_line_ends(cx: &mut TestAppContext) {
    let data = TempDir::new().unwrap();
    let project = Fixture::with(&[("a.txt", "one\r\ntwo\r\n")]);
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("a.txt", None, cx));
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.start_edit(window, cx)));
    screen.cx.simulate_input("x\n");
    screen.keys(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" });
    assert_eq!(disk(&project, "a.txt"), "x\r\none\r\ntwo\r\n");
    assert!(screen.get(|khana| khana.editing.is_none()));
    assert_eq!(screen.changed(), ["a.txt"]);
}

#[gpui::test]
fn a_bookmark_follows_its_line(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.run(Command::Bookmark);
    let mark = |screen: &Screen| screen.get(|khana| khana.current().unwrap().shown.marks[0].line);
    assert_eq!(mark(&screen), 5);
    screen.edit(&project, "a.go", &format!("first\nsecond\n{}", text(60, &[5, 40])));
    assert_eq!(mark(&screen), 7);
    screen.run(Command::Bookmark);
    screen.act(|khana, cx| khana.pick("a.go", Some(Want::Hunk(1)), cx));
    screen.run(Command::Bookmark);
    assert_eq!(screen.get(|khana| khana.current().unwrap().shown.marks.len()), 1);
}

#[gpui::test]
fn the_tree_opens_folders_with_the_arrow_keys(cx: &mut TestAppContext) {
    let data = TempDir::new().unwrap();
    let project = Fixture::with(&[("src/deep/a.go", "a\n"), ("src/b.go", "b\n"), ("z.go", "z\n")]);
    let mut screen = Screen::with(&[&project], &data, cx);
    let rows = |screen: &Screen| {
        screen
            .get(|khana| khana.current().unwrap().nodes.iter().map(|it| it.path.clone()).collect::<Vec<_>>())
    };
    assert_eq!(rows(&screen), ["src", "z.go"]);
    screen.run(Command::Project);
    screen.keys("right down right");
    assert_eq!(rows(&screen), ["src", "src/deep", "src/deep/a.go", "src/b.go", "z.go"]);
    screen.keys("left up left down enter");
    assert_eq!(rows(&screen), ["src", "z.go"]);
    assert_eq!(screen.file().as_deref(), Some("z.go"));
}

#[gpui::test]
fn count_from_now_hides_what_was_there(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.count_from_now(cx));
    assert_eq!(screen.changed(), Vec::<String>::new());
    screen.edit(&project, "new.go", "new\n");
    assert_eq!(screen.changed(), ["new.go"]);
    assert_eq!(screen.get(|khana| khana.current().unwrap().listing.base), Base::Agent);
    assert_eq!(screen.get(|khana| khana.current().unwrap().change("new.go").unwrap().status), Status::Added);
}

#[gpui::test]
fn a_folder_that_is_gone_says_so_and_can_be_closed(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.save_session(cx));
    let gone = root(&project);
    drop(project);
    let mut screen = Screen::open(&data, cx);
    assert!(screen.get(|khana| khana.current().unwrap().error.is_some()));
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.close_project(&gone, window, cx)));
    assert!(screen.get(|khana| khana.current().is_none()));
}

#[gpui::test]
fn a_folder_without_git_can_be_read(cx: &mut TestAppContext) {
    let (folder, data) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    fs::write(folder.path().join("a.go"), "package a\n").unwrap();
    let mut screen = Screen::open(&data, cx);
    let khana = screen.khana.clone();
    let path: &Path = folder.path();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.add_project(path, window, cx)));
    screen.settle();
    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    screen.run(Command::Changes);
    screen.run(Command::Next);
    assert_eq!(screen.file().as_deref(), Some("a.go"));
    assert!(screen.get(|khana| khana.notice.is_none()));
}

#[gpui::test]
fn the_outline_follows_the_file_in_front(cx: &mut TestAppContext) {
    let project = Fixture::with(&[("a.go", "package a\n\ntype One struct{}\n\nfunc Two() {}\n")]);
    let data = TempDir::new().unwrap();
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.run(Command::Structure);
    assert_eq!(screen.get(|khana| khana.side), Some(Side::Structure));
    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    let outline = screen.get(|khana| {
        let document = khana.current().unwrap().open_document().unwrap().clone();
        document.outline.iter().map(|it| (it.name.clone(), it.line)).collect::<Vec<_>>()
    });
    assert_eq!(outline, [("One".to_string(), 2), ("Two".to_string(), 4)]);
    screen.run(Command::Structure);
    assert_eq!(screen.get(|khana| khana.side), None);
}

/// Answers like a language server, as little as possible: line 6 has a problem and everything is
/// defined in line 41.
const FAKE_SERVER: &str = r#"#!/bin/sh
say() { printf 'Content-Length: %s\r\n\r\n%s' "${#1}" "$1"; }
while read -r _ length; do
  length=$(printf %s "$length" | tr -d '\r')
  read -r _
  body=$(dd bs=1 count="$length" 2>/dev/null)
  uri=$(printf %s "$body" | sed 's/.*"uri":"\([^"]*\)".*/\1/')
  case "$body" in
    *'"initialize"'*) say '{"jsonrpc":"2.0","id":0,"result":{}}' ;;
    *didOpen*) say '{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"'"$uri"'","diagnostics":[{"range":{"start":{"line":5,"character":0},"end":{"line":5,"character":4}},"severity":2,"message":"odd line"}]}}' ;;
    *textDocument/definition*) say '{"jsonrpc":"2.0","id":1,"result":[{"uri":"'"$uri"'","range":{"start":{"line":40,"character":0},"end":{"line":40,"character":4}}}]}' ;;
    *'"exit"'*) exit ;;
  esac
done
"#;

#[gpui::test]
fn the_language_server_reports_problems_and_finds_definitions(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let project = two_changes();
    let data = TempDir::new().unwrap();
    let program = data.path().join("servers/bin/gopls");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(&program, FAKE_SERVER).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.choose_server(cx));
    // Both changed files are checked, not only the one in front.
    screen.wait("problems", |khana, _| khana.helper.as_ref().is_some_and(|it| it.problems.len() == 2));
    assert_eq!(screen.get(|khana| khana.helper.as_ref().unwrap().state), State::Running);
    let shown = screen.khana.read_with(&screen.cx, |khana, cx| khana.code.read(cx).problems().len());
    assert_eq!(shown, 1);
    screen.run(Command::Problems);
    assert_eq!(screen.get(|khana| khana.bottom), Some(Bottom::Problems));

    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.define(5, 2, window, cx)));
    screen.wait("the definition", |khana, cx| khana.code.read(cx).line == Some(40));

    screen.act(|khana, cx| khana.stop_server(cx));
    assert_eq!(screen.get(|khana| khana.helper.as_ref().unwrap().state), State::Stopped);
    let other = Fixture::with(&[("notes.txt", "nothing to check\n")]);
    screen.add(&other);
    screen.act(|khana, cx| khana.choose_server(cx));
    assert!(screen.get(|khana| khana.helper.is_none()));
}

#[gpui::test]
fn without_a_server_a_definition_is_searched_by_its_name(cx: &mut TestAppContext) {
    let project = Fixture::with(&[("a.py", "def load():\n    pass\n\nload()\n")]);
    let data = TempDir::new().unwrap();
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("a.py", None, cx));
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.define(3, 1, window, cx)));
    screen.settle();
    assert_eq!(screen.results(), ["load"]);
}

fn terminal_shows(khana: &Khana, root: &Path, text: &str, cx: &gpui::App) -> bool {
    let terminal = khana.projects[root].terminal.as_ref();
    terminal.is_some_and(|it| screen_text(&it.read(cx).session.term.lock()).contains(text))
}

#[gpui::test]
fn every_project_has_its_own_terminal(cx: &mut TestAppContext) {
    let (one, two) = (two_changes(), two_changes());
    let data = TempDir::new().unwrap();
    let mut screen = Screen::with(&[&one, &two], &data, cx);
    let (first, second) = (root(&one), root(&two));
    screen.act(|khana, cx| khana.go_project(&first, cx));
    screen.run(Command::Terminal);
    screen.cx.simulate_input("echo sum=$((40+2)); pwd");
    screen.keys("enter");
    screen.wait("the answer", |khana, cx| terminal_shows(khana, &first, "sum=42", cx));
    assert_eq!(screen.file().as_deref(), Some("a.go"), "keys go to the shell only");

    // The other project gets a new one, and this one goes on.
    screen.act(|khana, cx| khana.go_project(&second, cx));
    assert!(screen.get(|khana| khana.projects[&second].terminal.is_some()));
    assert!(!screen.khana.read_with(&screen.cx, |khana, cx| terminal_shows(khana, &second, "sum=42", cx)));
    screen.act(|khana, cx| khana.go_project(&first, cx));
    assert!(screen.khana.read_with(&screen.cx, |khana, cx| terminal_shows(khana, &first, "sum=42", cx)));

    screen.run(Command::Terminal);
    screen.cx.simulate_input("exit");
    screen.keys("enter");
    screen.wait("the end", |khana, _| khana.projects[&first].terminal.is_none());
    assert_eq!(screen.get(|khana| khana.bottom), None);
}

#[gpui::test]
fn a_running_program_is_not_ended_without_a_question(cx: &mut TestAppContext) {
    let project = two_changes();
    let data = TempDir::new().unwrap();
    let mut screen = Screen::with(&[&project], &data, cx);
    let root = root(&project);
    screen.run(Command::Terminal);
    screen.cx.simulate_input("sleep 30");
    screen.keys("enter");
    screen.wait("sleep", |khana, cx| {
        khana.projects[&root].terminal.as_ref().is_some_and(|it| it.read(cx).session.busy())
    });
    let khana = screen.khana.clone();
    let close = |window: &mut gpui::Window, cx: &mut gpui::App| {
        khana.update(cx, |khana, cx| khana.close_project(&root, window, cx));
    };
    screen.cx.update(close);
    assert!(screen.cx.has_pending_prompt());
    screen.cx.simulate_prompt_answer("Cancel");
    screen.settle();
    assert!(screen.get(|khana| khana.projects.contains_key(&root)));
    screen.cx.update(close);
    screen.cx.simulate_prompt_answer("Stop it");
    screen.settle();
    assert!(screen.get(|khana| khana.projects.is_empty()));
}
