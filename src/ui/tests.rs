//! The whole window, with real repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use alacritty_terminal::grid::Dimensions;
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

    /// Starts an edit of the file in front.
    fn write(&mut self) {
        let khana = self.khana.clone();
        self.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.start_edit(window, cx)));
        self.settle();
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
fn shift_with_another_key_does_not_open_the_search(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    for keys in ["shift-f7", "shift-down"] {
        if keys == "shift-down" {
            screen.write();
        }
        for _ in 0..2 {
            screen.cx.simulate_modifiers_change(Modifiers::shift());
            screen.cx.simulate_keystrokes(keys);
            screen.cx.simulate_modifiers_change(Modifiers::none());
        }
        assert!(screen.get(|khana| khana.popup.is_none()), "{keys} twice");
    }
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
fn the_size_of_text_changes_by_key_and_is_remembered(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    let main = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    let size = |screen: &Screen| screen.get(|khana| khana.settings.text_size);
    let mut seen = vec![size(&screen)];
    // On many keyboards the plus is a key of its own, on others it needs Shift.
    for key in ["=", "+", "-", "-", "-"] {
        screen.keys(&format!("{main}-{key}"));
        seen.push(size(&screen));
    }
    assert_eq!(seen, [13.5, 15., 17., 15., 13.5, 12.]);
    let mut ends = Vec::new();
    for command in [Command::Larger, Command::Smaller] {
        (0..12).for_each(|_| screen.run(command));
        ends.push(size(&screen));
    }
    assert_eq!(ends, [28., 11.]);
    assert_eq!(size(&Screen::open(&data, cx)), 11.);
}

#[gpui::test]
fn the_plus_stays_with_the_command_the_user_gave_it_to(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    let plus = if cfg!(target_os = "macos") { "cmd-+" } else { "ctrl-+" };
    screen.act(|khana, cx| {
        khana.change_settings(cx, |settings| {
            settings.keys.keymap = Keymap::Custom;
            settings.keys.set(Command::Wrap, plus);
        });
    });
    screen.keys(plus);
    assert_eq!(screen.get(|khana| (khana.settings.wrap, khana.settings.text_size)), (true, 13.5));
}

#[gpui::test]
fn a_size_nobody_can_read_is_not_used(cx: &mut TestAppContext) {
    let data = TempDir::new().unwrap();
    for (written, used) in [("0", 11.), ("900", 28.), ("16", 16.)] {
        fs::write(data.path().join("settings.json"), format!("{{\"text_size\":{written}}}")).unwrap();
        assert_eq!(Screen::open(&data, cx).get(|khana| khana.settings.text_size), used);
    }
}

#[gpui::test]
fn larger_text_reaches_the_terminal(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.run(Command::Terminal);
    let root = root(&project);
    let columns = |screen: &Screen| {
        screen.khana.read_with(&screen.cx, |khana, cx| {
            let terminal = khana.projects[&root].terminal.as_ref().unwrap();
            terminal.read(cx).session.term.lock().columns()
        })
    };
    let before = columns(&screen);
    let key = screen.get(|khana| khana.settings.keys.key(Command::Larger).to_string());
    (0..3).for_each(|_| screen.keys(&key));
    let after = columns(&screen);
    // From 13.5 to 19 pixels.
    let expected = before as f32 * 13.5 / 19.;
    assert!((after as f32 - expected).abs() < 2., "{before} columns became {after}");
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
    screen.write();
    screen.cx.simulate_input("x\n");
    screen.cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" });
    assert_eq!(disk(&project, "a.txt"), "x\r\none\r\ntwo\r\n");
    screen.settle();
    assert_eq!(screen.changed(), ["a.txt"]);
    assert!(screen.get(|khana| khana.editing_here().is_some()), "saving does not end the edit");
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

pub fn program(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[gpui::test]
fn the_language_server_reports_problems_and_finds_definitions(cx: &mut TestAppContext) {
    let project = two_changes();
    let data = TempDir::new().unwrap();
    program(&data.path().join("servers/bin/gopls"), FAKE_SERVER);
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
fn an_old_place_does_not_stand_for_the_whole_file(cx: &mut TestAppContext) {
    for accept in [false, true] {
        let (project, data) = (two_changes(), TempDir::new().unwrap());
        project.write("a.go", text(60, &[5, 20, 40, 55]));
        let mut screen = Screen::with(&[&project], &data, cx);
        screen.keys("f7 f7 f7");
        assert_eq!((screen.file().as_deref(), screen.hunk()), (Some("a.go"), 3));
        screen.act(|khana, cx| khana.pick("b.go", None, cx));
        // The agent takes two of its four changes back while another file is in front.
        screen.edit(&project, "a.go", &text(60, &[5, 20]));
        screen.act(|khana, cx| khana.pick("a.go", None, cx));
        assert_eq!((screen.hunk(), screen.hunks()), (1, 2));
        screen.act(|khana, cx| khana.resolve(accept, cx));
        assert_eq!(screen.hunks(), 1, "one change of two is left");
        assert!(screen.changed().contains(&"a.go".to_string()));
    }
}

#[gpui::test]
fn escape_does_not_drop_an_edit(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.write();
    screen.cx.simulate_input("mine");
    screen.cx.simulate_keystrokes("escape");
    assert!(screen.get(|khana| khana.editing.is_none()));
    assert!(disk(&project, "a.go").contains("mine"));
}

#[gpui::test]
fn an_edit_is_in_the_changes_while_the_user_writes(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("same.go", None, cx));
    screen.write();
    screen.cx.simulate_input("mine\n");
    assert_eq!(disk(&project, "same.go"), "same\n", "not with each letter");
    screen.settle();
    assert_eq!(disk(&project, "same.go"), "mine\nsame\n");
    assert_eq!(screen.changed(), ["a.go", "b.go", "same.go"]);
    screen.act(|khana, cx| khana.remember(cx));
    assert!(screen.get(|khana| khana.editing_here().is_some()), "the user goes on writing");
    screen.cx.simulate_input("more\n");
    screen.settle();
    assert_eq!(disk(&project, "same.go"), "mine\nmore\nsame\n");
    assert!(screen.get(|khana| khana.current().unwrap().authors.is_empty()), "this was not an agent");
}

#[gpui::test]
fn looking_at_a_change_ends_the_edit(cx: &mut TestAppContext) {
    let looks: [fn(&mut Khana, &mut gpui::Context<Khana>); 4] = [
        |khana, cx| khana.pick("a.go", Some(Want::Hunk(0)), cx),
        |khana, cx| khana.step(true, cx),
        |khana, cx| khana.set_view(View::Split, cx),
        |khana, cx| khana.pick("b.go", None, cx),
    ];
    for look in looks {
        let (project, data) = (two_changes(), TempDir::new().unwrap());
        let mut screen = Screen::with(&[&project], &data, cx);
        screen.write();
        screen.cx.simulate_input("mine\n");
        screen.act(look);
        assert!(screen.get(|khana| khana.editing.is_none()));
        assert!(disk(&project, "a.go").contains("mine\n"));
        screen.act(|khana, cx| khana.pick("a.go", None, cx));
        let text = |khana: &Khana| khana.current()?.open_document().map(|it| it.new.text.to_string());
        assert!(screen.get(text).unwrap().contains("mine\n"));
    }
}

#[gpui::test]
fn cancel_puts_back_what_was_there_before_the_edit(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    let before = disk(&project, "a.go");
    screen.write();
    screen.cx.simulate_input("mine");
    screen.settle();
    assert_ne!(disk(&project, "a.go"), before);
    screen.act(|khana, cx| khana.cancel_edit(cx));
    assert_eq!(disk(&project, "a.go"), before);
    assert!(screen.get(|khana| khana.editing.is_none()));
}

#[gpui::test]
fn an_edit_and_an_agent_do_not_overwrite_each_other(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.write();
    screen.cx.simulate_input("mine\n");
    screen.settle();
    // Everything is saved, so the editor takes what the agent has written.
    let agent = format!("agent\n{}", disk(&project, "a.go"));
    screen.edit(&project, "a.go", &agent);
    screen.cx.simulate_input("more\n");
    screen.settle();
    let both = disk(&project, "a.go");
    assert!(both.starts_with("agent\n") && both.contains("mine\n") && both.contains("more\n"), "{both}");
    assert!(screen.get(|khana| khana.notice.is_none()));

    // Now there is something that is not saved yet.
    screen.cx.simulate_input("lost?");
    project.write("a.go", "agent again\n");
    screen.settle();
    assert_eq!(disk(&project, "a.go"), "agent again\n");
    assert!(screen.get(|khana| khana.editing_here().is_some() && khana.notice.is_some()));
    screen.act(|khana, cx| khana.cancel_edit(cx));
    assert_eq!(disk(&project, "a.go"), "agent again\n");
    assert!(screen.get(|khana| khana.editing.is_none()));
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
fn every_panel_opens_from_the_terminal(cx: &mut TestAppContext) {
    let project = two_changes();
    let data = TempDir::new().unwrap();
    let mut screen = Screen::with(&[&project], &data, cx);
    let keys = screen.get(|khana| khana.settings.keys.clone());
    for (command, side) in [
        (Command::Git, Side::Git),
        (Command::Structure, Side::Structure),
        (Command::Bookmarks, Side::Bookmarks),
        (Command::Changes, Side::Changes),
        (Command::Project, Side::Project),
    ] {
        screen.act(|khana, _| khana.bottom = None);
        screen.run(Command::Terminal);
        screen.keys(keys.key(command));
        assert_eq!(screen.get(|khana| khana.side), Some(side));
    }
    screen.act(|khana, _| khana.bottom = None);
    screen.run(Command::Terminal);
    screen.keys(keys.key(Command::Problems));
    assert_eq!(screen.get(|khana| khana.bottom), Some(Bottom::Problems));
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

#[gpui::test]
fn the_git_panel_knows_the_branches_and_what_a_commit_changed(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    project.git(&["branch", "old"]);
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.run(Command::Git);
    let history = |screen: &Screen| {
        screen.get(|khana| {
            let history = khana.current().unwrap().history.as_ref().unwrap();
            let names: Vec<_> = history.branches.iter().map(|it| it.name.clone()).collect();
            let commits: Vec<_> = history.commits.iter().map(|it| it.subject.clone()).collect();
            (names.join(" "), commits.join(" "), history.open.clone().map(|it| it.1.join(" ")))
        })
    };
    assert_eq!(history(&screen), ("main old".into(), "First".into(), None));
    let id = project.git(&["rev-parse", "HEAD"]);
    screen.act(|khana, cx| khana.open_commit(&id, cx));
    assert_eq!(history(&screen).2.as_deref(), Some("a.go b.go same.go"));
    screen.act(|khana, cx| khana.open_commit(&id, cx));
    assert_eq!(history(&screen).2, None);
    // A commit from the outside shows up, too.
    project.commit("Second");
    let root = root(&project);
    screen.act(|khana, cx| khana.saw(&root, vec![Event::Git], cx));
    assert_eq!(history(&screen).1, "Second First");
}

/// A project whose pull request 7 changes `a.go` twice and `new.go`. Its server is another folder.
fn with_pull_request(data: &TempDir) -> (Fixture, Fixture) {
    let server = Fixture::with(&[("a.go", &text(60, &[]))]);
    let project = Fixture::empty();
    project.git(&["pull", "-q", server.dir.path().to_str().unwrap(), "main"]);
    server.git(&["checkout", "-q", "-b", "work"]);
    server.write("a.go", text(60, &[5, 40]));
    server.write("new.go", "new\n");
    server.commit("Work");
    server.git(&["update-ref", "refs/pull/7/head", "HEAD"]);
    let ssh = data.path().join("ssh");
    program(&ssh, &format!("#!/bin/sh\nexec git upload-pack '{}'\n", server.dir.path().display()));
    project.git(&["config", "core.sshCommand", ssh.to_str().unwrap()]);
    project.git(&["config", "ssh.variant", "ssh"]);
    project.git(&["remote", "add", "origin", "git@github.com:o/r.git"]);
    let answer = r#"[{"number":7,"title":"Work","html_url":"https://github.com/o/r/pull/7","head":{"ref":"work"},"base":{"ref":"main"}}]"#;
    let tools = data.path().join("servers");
    program(&tools.join("gh"), &format!("#!/bin/sh\n[ \"$1\" = auth ] || echo '{answer}'\n"));
    program(&tools.join("glab"), "#!/bin/sh\nexit 1\n");
    (project, server)
}

#[gpui::test]
fn a_pull_request_can_be_read_but_not_changed(cx: &mut TestAppContext) {
    let data = TempDir::new().unwrap();
    let (project, _server) = with_pull_request(&data);
    project.write("a.go", text(60, &[1, 2, 3]));
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.show_side(Some(Side::Pulls), cx));
    screen.wait("the list", |khana, _| khana.current().unwrap().pulls.ready);
    let pull = screen.get(|khana| khana.current().unwrap().pulls.list[0].clone());
    assert_eq!(pull.about(), "GitHub #7, work into main");

    screen.act(|khana, cx| khana.open_pull(&pull, cx));
    let front = |khana: &Khana| {
        let document = khana.current().unwrap().front_document()?;
        Some((document.path.clone(), document.hunks.len()))
    };
    screen.wait("the pull request", |khana, _| front(khana).is_some());
    assert_eq!(screen.get(front), Some(("a.go".into(), 2)));
    screen.act(|khana, cx| khana.resolve(false, cx));
    screen.run(Command::Viewed);
    screen.run(Command::Bookmark);
    assert_eq!(disk(&project, "a.go"), text(60, &[1, 2, 3]));
    assert_eq!(screen.get(|khana| khana.current().unwrap().viewed("a.go")), Viewed::No);
    assert!(screen.get(|khana| khana.current().unwrap().shown.marks.is_empty()));

    // The steps stay inside of it, and an edit of the same file does not push it away.
    screen.keys("f7");
    assert_eq!((screen.get(front).unwrap().0, screen.hunk()), ("a.go".into(), 1));
    screen.edit(&project, "a.go", &text(60, &[1]));
    assert_eq!(screen.get(front), Some(("a.go".into(), 2)));
    screen.keys("f7");
    screen.wait("the next file", |khana, _| front(khana).is_some_and(|it| it.0 == "new.go"));
    screen.keys("shift-f7");
    screen.wait("the file before", |khana, _| front(khana).is_some_and(|it| it.0 == "a.go"));
    assert_eq!(screen.hunk(), 1);

    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    assert!(screen.get(|khana| khana.current().unwrap().pull.is_none()));
    assert_eq!(screen.hunks(), 1, "this is the file on disk again");
}

#[gpui::test]
fn a_pull_request_is_compared_with_the_branch_the_user_picks(cx: &mut TestAppContext) {
    let data = TempDir::new().unwrap();
    let (project, server) = with_pull_request(&data);
    server.git(&["branch", "halfway", "work"]);
    server.write("last.go", "last\n");
    server.commit("More work");
    server.git(&["update-ref", "refs/pull/7/head", "HEAD"]);
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.show_side(Some(Side::Pulls), cx));
    screen.wait("the list", |khana, _| khana.current().unwrap().pulls.ready);
    let pull = screen.get(|khana| khana.current().unwrap().pulls.list[0].clone());
    screen.act(|khana, cx| khana.open_pull(&pull, cx));
    let ready = |khana: &Khana, _: &gpui::App| khana.current().unwrap().pull.as_ref().unwrap().ready;
    let state = |khana: &Khana| {
        let reading = khana.current().unwrap().pull.as_ref().unwrap();
        let paths: Vec<_> = reading.changes.iter().map(|it| it.path.clone()).collect();
        (reading.into.clone(), paths.join(" "))
    };
    screen.wait("the pull request", ready);
    assert_eq!(screen.get(state), ("main".into(), "a.go last.go new.go".into()), "first with its own target");
    let offered: Vec<_> = screen.get(|khana| {
        khana.pull_bases(khana.current().unwrap()).iter().map(|it| (it.label.to_string(), it.on)).collect()
    });
    let offer = |label: &str, on| (label.to_string(), on);
    assert_eq!(offered, [offer("main", true), offer("halfway", false), offer("work", false)]);

    screen.act(|khana, cx| khana.compare_pull("halfway", cx));
    screen.wait("the other branch", ready);
    assert_eq!(screen.get(state), ("halfway".into(), "last.go".into()));
    // Nothing is different, but the pull request stays open to pick again.
    screen.act(|khana, cx| khana.compare_pull("work", cx));
    screen.wait("the third branch", ready);
    assert_eq!(screen.get(state), ("work".into(), "".into()));
    assert!(screen.get(|khana| khana.notice.is_none()));
}

#[gpui::test]
fn the_menu_looks_for_a_new_version_and_installs_nothing(cx: &mut TestAppContext) {
    let action = super::menus()[0].items.iter().find_map(|item| match item {
        gpui::MenuItem::Action { name, action, .. } if name == "Check for Updates…" => {
            Some(action.boxed_clone())
        }
        _ => None,
    });
    // The command for updates would install one that has been found.
    assert!(action.unwrap().partial_eq(&super::LookForUpdate));
    let data = TempDir::new().unwrap();
    let mut screen = Screen::open(&data, cx);
    screen.cx.dispatch_action(super::LookForUpdate);
    assert!(screen.get(|khana| khana.notice.as_ref().unwrap().contains("built this Khana yourself")));
}

#[gpui::test]
fn a_new_version_is_offered_and_never_forced(cx: &mut TestAppContext) {
    use super::updates::Step;
    use crate::core::update::{Place, tests::release};
    let data = TempDir::new().unwrap();
    let image = data.path().join("Khana.AppImage");
    fs::write(&image, "old").unwrap();
    let mut screen = Screen::open(&data, cx);
    assert!(!screen.get(|khana| khana.update_is_due()), "nobody has installed this one");
    let place = Place::Image(image.clone());
    screen.act(|khana, _| khana.place = Some(place));
    assert!(screen.get(|khana| khana.update_is_due()));

    // Without an answer it asks again later and says nothing.
    screen.act(|khana, cx| khana.found_update(Err(anyhow::anyhow!("no network")), false, cx));
    assert!(screen.get(|khana| khana.update_is_due() && khana.notice.is_none()));
    screen.act(|khana, cx| khana.found_update(Err(anyhow::anyhow!("no network")), true, cx));
    assert!(screen.get(|khana| khana.notice.as_ref().unwrap().contains("no network")));

    screen.act(|khana, cx| khana.found_update(Ok(Some(release(b"new"))), false, cx));
    let step = |khana: &Khana| khana.update.as_ref().map(|it| it.step);
    assert_eq!(screen.get(step), Some(Step::Offered));
    assert!(!screen.get(|khana| khana.update_is_due()));
    screen.act(|khana, cx| khana.start_update(cx));
    screen.wait("the end of the download", |khana, _| step(khana) == Some(Step::Offered));
    assert!(screen.get(|khana| khana.notice.as_ref().unwrap().contains("still the old one")));
    assert_eq!(fs::read_to_string(&image).unwrap(), "old");

    // `Later` is kept for a day, also when Khana starts again.
    let open = |khana: &Khana| khana.update.as_ref().map(|it| !it.later);
    assert_eq!(screen.get(open), Some(true));
    screen.act(|khana, _| khana.notice = None);
    screen.run(Command::Dismiss);
    assert_eq!(screen.get(open), Some(false), "the message is closed and the status bar still tells");
    drop(screen);
    let mut screen = Screen::open(&data, cx);
    let place = Place::Image(image);
    screen.act(|khana, _| khana.place = Some(place));
    assert_eq!(screen.get(open), Some(false));
    assert!(!screen.get(|khana| khana.update_is_due()));
    // Who asks gets the message again, and so does everybody a day later.
    for asked in [true, false] {
        screen.act(|khana, cx| khana.found_update(Ok(Some(release(b"new"))), asked, cx));
        assert_eq!(screen.get(open), Some(true));
        screen.run(Command::Dismiss);
    }
    // The status bar starts what it says.
    screen.run(Command::Update);
    screen.wait("the end of the download", |khana, _| khana.notice.is_some());
    assert_eq!(screen.get(open), Some(true));
    screen.act(|khana, _| khana.notice = None);
    screen.run(Command::Dismiss);
    screen.act(|khana, _| khana.looked = Some(std::time::SystemTime::now() - Duration::from_secs(25 * 3600)));
    assert!(screen.get(|khana| khana.update_is_due()));
    // The clock was wrong when it asked last.
    screen.act(|khana, _| khana.looked = Some(std::time::SystemTime::now() + Duration::from_secs(3600)));
    assert!(screen.get(|khana| khana.update_is_due()));
    screen.act(|khana, cx| khana.change_settings(cx, |settings| settings.updates = false));
    assert!(!screen.get(|khana| khana.update_is_due()));
}

#[gpui::test]
fn the_usage_names_what_needs_the_most(cx: &mut TestAppContext) {
    use super::usage::By;
    use crate::core::processes::{Group, Load};
    let (one, two, data) = (two_changes(), two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&one, &two], &data, cx);
    let (first, second) = (root(&one), root(&two));
    screen.run(Command::Terminal);
    let about = |screen: &Screen, by: By| {
        screen.khana.read_with(&screen.cx, |khana, cx| {
            let owners = khana.owners(by, cx);
            let rows: Vec<_> = owners.iter().map(|it| (it.root.clone(), it.parts.len())).collect();
            (rows, super::usage::story(&owners, by))
        })
    };
    let load = |megabytes: u64, cpu: f32| Load { memory: megabytes << 20, cpu };
    screen.act(|khana, cx| {
        let pid = khana.projects[&second].terminal.as_ref().unwrap().read(cx).session.pid;
        khana.sample.app = load(96, 5.);
        khana.sample.groups.insert(pid, Group { load: load(412, 3.6), runs: Some("npm run dev".into()) });
    });
    let name = second.file_name().unwrap().to_str().unwrap();
    let rows = vec![(Some(second.clone()), 1), (None, 0), (Some(first.clone()), 0)];
    let story = format!("{name} uses the most memory, 412 MB, for npm run dev.");
    assert_eq!(about(&screen, By::Memory), (rows, story));
    let (rows, story) = about(&screen, By::Cpu);
    assert_eq!((rows[0].0.clone(), story), (None, "Khana uses the most CPU, 5.0%.".to_string()));

    screen.act(|khana, cx| khana.end_terminal(&second, cx));
    assert_eq!(about(&screen, By::Memory).1, "Khana uses the most memory, 96 MB.");
}

#[gpui::test]
fn an_edit_that_cannot_be_saved_is_kept(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.write();
    screen.cx.simulate_input("mine");
    project.write("a.go", "agent\n");
    let here = |screen: &Screen| screen.get(|khana| khana.editing_here().is_some());
    screen.act(|khana, cx| khana.pick("b.go", None, cx));
    assert!(!here(&screen));
    // Neither another edit nor closing may throw it away.
    screen.write();
    assert!(!here(&screen));
    assert!(screen.get(|khana| khana.notice.as_ref().is_some_and(|it| it.contains("a.go"))));
    screen.act(|khana, cx| khana.close_tab("a.go", cx));
    let root = root(&project);
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.close_project(&root, window, cx)));
    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    assert!(here(&screen));
    assert_eq!(disk(&project, "a.go"), "agent\n");
}

fn focused(screen: &mut Screen, get: impl Fn(&Khana, &gpui::App) -> gpui::FocusHandle) -> bool {
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| get(khana.read(cx), cx).is_focused(window))
}

/// The window with both key sets, one after the other, and a way to press the keys of a command.
fn with_both_sets(cx: &mut TestAppContext, test: impl Fn(&Fixture, &mut Screen, &dyn Fn(Command) -> String)) {
    for keymap in [Keymap::JetBrains, Keymap::VsCode] {
        let (project, data) = (two_changes(), TempDir::new().unwrap());
        let mut screen = Screen::with(&[&project], &data, cx);
        screen.act(|khana, cx| khana.change_settings(cx, |settings| settings.keys.keymap = keymap));
        let keys = screen.get(|khana| khana.settings.keys.clone());
        test(&project, &mut screen, &|command| keys.key(command).to_string());
    }
}

#[gpui::test]
fn the_view_changes_by_key(cx: &mut TestAppContext) {
    with_both_sets(cx, |_, screen, key| {
        for (command, view) in
            [(Command::Split, View::Split), (Command::Code, View::Code), (Command::Unified, View::Unified)]
        {
            screen.keys(&key(command));
            assert_eq!(screen.get(|khana| khana.view), view);
        }
        let look = |screen: &Screen| screen.get(|khana| (khana.settings.fold, khana.settings.wrap));
        let (fold, wrap) = look(screen);
        screen.keys(&key(Command::Fold));
        screen.keys(&key(Command::Wrap));
        assert_eq!(look(screen), (!fold, !wrap));
        let theme = screen.get(|khana| khana.settings.theme);
        screen.keys(&key(Command::Theme));
        assert_ne!(screen.get(|khana| khana.settings.theme), theme);
    });
}

#[gpui::test]
fn a_review_needs_no_mouse(cx: &mut TestAppContext) {
    with_both_sets(cx, |project, screen, key| {
        let before = disk(project, "a.go");
        screen.keys(&key(Command::Accept));
        assert_eq!(screen.hunks(), 1);
        screen.keys(&key(Command::Restore));
        assert_eq!(screen.hunks(), 2);
        screen.keys(&key(Command::Reject));
        assert_ne!(disk(project, "a.go"), before);
        screen.keys(&key(Command::Restore));
        assert_eq!(disk(project, "a.go"), before);

        let sort = screen.get(|khana| khana.settings.sort);
        screen.keys(&key(Command::Sort));
        assert!(screen.get(|khana| khana.settings.sort != sort));
        screen.keys(&key(Command::Compare));
        assert!(screen.get(|khana| matches!(khana.popup, Some(Popup::Menu(_)))));
        screen.keys(&key(Command::Dismiss));
        assert!(screen.get(|khana| khana.popup.is_none()));

        // The first press asks for a message, the second one commits.
        screen.keys(&key(Command::Commit));
        assert_eq!(screen.get(|khana| khana.side), Some(Side::Changes));
        assert_eq!(screen.changed().len(), 2);
        screen.cx.simulate_input("By key");
        screen.keys(&key(Command::Commit));
        assert_eq!(screen.changed(), Vec::<String>::new());
        project.write("a.go", "new\n");
        screen.keys(&key(Command::FromNow));
        assert_eq!(screen.get(|khana| khana.current().unwrap().listing.base), Base::Agent);
    });
}

#[gpui::test]
fn an_edit_starts_and_ends_by_key(cx: &mut TestAppContext) {
    with_both_sets(cx, |project, screen, key| {
        let before = disk(project, "a.go");
        screen.keys(&key(Command::Edit));
        screen.cx.simulate_input("mine\n");
        assert_eq!(disk(project, "a.go"), before);
        screen.cx.simulate_keystrokes(&key(Command::Save));
        assert!(disk(project, "a.go").contains("mine\n"));
        assert!(screen.get(|khana| khana.editing_here().is_some()));
        screen.keys(&key(Command::Cancel));
        assert_eq!((disk(project, "a.go"), screen.get(|khana| khana.editing.is_none())), (before, true));
        screen.keys(&key(Command::Edit));
        screen.cx.simulate_input("again\n");
        screen.keys(&key(Command::Edit));
        assert!(screen.get(|khana| khana.editing.is_none()));
        assert!(disk(project, "a.go").contains("again\n"));
    });
}

#[gpui::test]
fn a_file_that_cannot_be_edited_says_so(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    fs::write(project.dir.path().join("logo.bin"), [0, 159, 146, 150, 0]).unwrap();
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("logo.bin", None, cx));
    screen.run(Command::Edit);
    assert!(screen.get(|khana| khana.editing.is_none() && khana.notice.is_some()));
}

#[gpui::test]
fn an_edit_does_not_start_behind_the_search(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.run(Command::Files);
    let key = screen.get(|khana| khana.settings.keys.key(Command::Edit).to_string());
    screen.keys(&key);
    assert!(screen.get(|khana| khana.editing.is_none() != khana.popup.is_none()));
}

#[gpui::test]
fn panels_and_lists_open_by_key(cx: &mut TestAppContext) {
    with_both_sets(cx, |_, screen, key| {
        screen.keys(&key(Command::Pulls));
        assert_eq!(screen.get(|khana| khana.side), Some(Side::Pulls));
        for side in [None, Some(Side::Pulls)] {
            screen.keys(&key(Command::SidePanel));
            assert_eq!(screen.get(|khana| khana.side), side);
        }
        screen.run(Command::Problems);
        for bottom in [None, Some(Bottom::Problems)] {
            screen.keys(&key(Command::BottomPanel));
            assert_eq!(screen.get(|khana| khana.bottom), bottom);
        }
        screen.keys(&key(Command::Notifications));
        assert!(screen.get(|khana| matches!(khana.popup, Some(Popup::Bell))));
        screen.keys(&key(Command::Notifications));
        assert!(screen.get(|khana| khana.popup.is_none()));
        screen.keys(&key(Command::Usage));
        assert!(screen.get(|khana| matches!(khana.popup, Some(Popup::Usage))));
        screen.keys(&key(Command::Dismiss));
        assert!(screen.get(|khana| khana.popup.is_none()));

        let notify = screen.get(|khana| khana.settings.notify);
        screen.keys(&key(Command::Notify));
        assert_eq!(screen.get(|khana| khana.settings.notify), !notify);
        for command in [Command::Server, Command::Update, Command::Rename, Command::MoveOut, Command::Ungroup]
        {
            screen.keys(&key(Command::Dismiss));
            assert!(screen.get(|khana| khana.notice.is_none()));
            screen.keys(&key(command));
            assert!(screen.get(|khana| khana.notice.is_some()), "{command:?} has nothing to do and says so");
        }
    });
}

#[gpui::test]
fn files_and_projects_change_by_key(cx: &mut TestAppContext) {
    with_both_sets(cx, |project, screen, key| {
        for path in ["a.go", "b.go", "same.go"] {
            screen.act(|khana, cx| khana.pick(path, None, cx));
        }
        for (command, file) in [
            (Command::NextTab, "a.go"),
            (Command::PreviousTab, "same.go"),
            (Command::PreviousTab, "b.go"),
            (Command::CloseTab, "same.go"),
        ] {
            screen.keys(&key(command));
            assert_eq!(screen.file().as_deref(), Some(file), "{command:?}");
        }
        let other = two_changes();
        screen.add(&other);
        let open = |screen: &Screen| screen.get(|khana| khana.workspace.open.clone());
        for (command, now) in [
            (Command::NextProject, project),
            (Command::NextProject, &other),
            (Command::PreviousProject, project),
        ] {
            screen.keys(&key(command));
            assert_eq!(open(screen), Some(root(now)), "{command:?}");
        }

        let khana = screen.khana.clone();
        let (from, to) = (root(&other), root(project));
        screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.join(&from, &to, window, cx)));
        screen.settle();
        screen.keys("escape");
        screen.keys(&key(Command::Rename));
        assert!(screen.get(|khana| khana.rename.is_some()));
        screen.keys("escape");
        screen.keys(&key(Command::MoveOut));
        assert_eq!(screen.get(|khana| khana.workspace.slots.len()), 2);
        screen.keys(&key(Command::CloseProject));
        assert_eq!(screen.get(|khana| khana.workspace.projects().count()), 1);
        screen.keys(&key(Command::Open));
        screen.cx.simulate_path_prompt_response(|_| None);
    });
}

#[gpui::test]
fn the_list_of_changes_works_with_the_arrow_keys(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, _| khana.side = None);
    screen.run(Command::Changes);
    for (key, file) in [("down", "b.go"), ("down", "b.go"), ("up", "a.go"), ("end", "b.go"), ("home", "a.go")]
    {
        screen.keys(key);
        assert_eq!(screen.file().as_deref(), Some(file), "{key}");
    }
    screen.keys("space");
    assert_eq!(screen.get(|khana| khana.current().unwrap().viewed("a.go")), Viewed::Yes);
    assert!(focused(&mut screen, |khana, _| khana.changes_focus.clone()));
    screen.keys("enter");
    assert!(screen.get(|khana| khana.editing_here().is_some()));
}

/// The rows of the list of changes, with `>` for a closed folder and `v` for an open one.
fn rows(screen: &Screen) -> Vec<String> {
    screen.get(|khana| {
        let rows = khana.current().unwrap().rows(khana.settings.sort);
        let mark = |open| match open {
            Some(true) => "v ",
            Some(false) => "> ",
            None => "",
        };
        rows.iter().map(|row| format!("{}{}", mark(row.open), row.name())).collect()
    })
}

fn changes_in_folders() -> Fixture {
    let paths = ["core/db/pg/store.go", "core/user/name.go", "core/user/age.go", "docs/use.md", "a.go"];
    let project = Fixture::with(&paths.map(|path| (path, "one\n")));
    paths.iter().for_each(|path| project.write(path, "two\n"));
    project
}

#[gpui::test]
fn the_changes_are_a_tree_of_folders(cx: &mut TestAppContext) {
    let (project, data) = (changes_in_folders(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    let all = ["v core", "v db/pg", "store.go", "v user", "age.go", "name.go", "v docs", "use.md", "a.go"];
    assert_eq!(rows(&screen), all);
    let files = ["core/db/pg/store.go", "core/user/age.go", "core/user/name.go", "docs/use.md", "a.go"];
    // The first file in front, the arrow keys and the next change have the order of the tree.
    assert_eq!(screen.file().as_deref(), Some(files[0]));
    screen.run(Command::Changes);
    for key in ["down", "f7"] {
        screen.keys("home");
        for (at, file) in files.iter().enumerate() {
            assert_eq!(screen.file().as_deref(), Some(*file), "{key} {at}");
            screen.keys(key);
        }
    }
    let sum = |screen: &Screen, folder: &str| screen.get(|khana| khana.current().unwrap().seen_in(folder));
    assert_eq!((sum(&screen, "core"), sum(&screen, "core/user")), ((0, 3), (0, 2)));
    screen.act(|khana, cx| khana.set_viewed("core/user/age.go", true, cx));
    assert_eq!(
        (sum(&screen, "core"), sum(&screen, "core/user"), sum(&screen, "docs")),
        ((1, 3), (1, 2), (0, 1))
    );
    // By time there are only files.
    screen.run(Command::Sort);
    assert!(screen.get(|khana| khana.current().unwrap().rows(khana.settings.sort).len()) == files.len());
}

#[gpui::test]
fn the_folders_of_the_changes_open_and_close_with_the_keys(cx: &mut TestAppContext) {
    let (project, data) = (changes_in_folders(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, _| khana.side = None);
    screen.run(Command::Changes);
    screen.keys("down down");
    let shows = |screen: &Screen, file: &str| assert_eq!(screen.file().as_deref(), Some(file));
    shows(&screen, "core/user/name.go");
    // The first press goes to the folder, the second one closes it.
    screen.keys("left");
    assert_eq!(rows(&screen).len(), 9);
    screen.keys("left");
    assert_eq!(rows(&screen), ["v core", "v db/pg", "store.go", "> user", "v docs", "use.md", "a.go"]);
    shows(&screen, "core/user/name.go");
    // The arrows stop at a closed folder, because it hides changes, and pass an open one.
    screen.keys("up");
    shows(&screen, "core/db/pg/store.go");
    screen.keys("down down");
    shows(&screen, "docs/use.md");
    screen.keys("up right");
    assert_eq!(rows(&screen).len(), 9);
    screen.keys("right");
    shows(&screen, "core/user/age.go");
    // A space on a folder closes it and ticks nothing.
    screen.keys("left space");
    assert_eq!(rows(&screen).len(), 7);
    assert_eq!(screen.get(|khana| khana.current().unwrap().seen_in("core")), (0, 3));
    // The next change is never one that nobody sees.
    screen.keys("up f7");
    shows(&screen, "core/user/age.go");
    assert_eq!(rows(&screen).len(), 9);
    // Back at the list, the keys start at the file in front.
    screen.keys("left");
    screen.act(|khana, _| khana.side = None);
    screen.run(Command::Changes);
    screen.keys("down");
    shows(&screen, "core/user/name.go");
}

#[gpui::test]
fn a_closed_folder_is_open_when_new_changes_come(cx: &mut TestAppContext) {
    let (project, data) = (changes_in_folders(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    screen.act(|khana, cx| khana.turn_folder("docs", cx));
    assert!(rows(&screen).contains(&"> docs".to_string()));
    screen.edit(&project, "docs/more.md", "new\n");
    assert!(rows(&screen).contains(&"> docs".to_string()), "it stays closed while it has changes");
    project.remove("docs/more.md");
    screen.edit(&project, "docs/use.md", "one\n");
    assert!(!rows(&screen).iter().any(|row| row.contains("docs")));
    screen.edit(&project, "docs/use.md", "three\n");
    assert!(rows(&screen).contains(&"v docs".to_string()));
}

#[gpui::test]
fn the_menu_of_a_change_offers_only_what_works(cx: &mut TestAppContext) {
    let (project, data) = (changes_in_folders(), TempDir::new().unwrap());
    std::fs::remove_dir_all(root(&project).join("docs")).unwrap();
    project.write("ui/kit/box.go", "new\n");
    project.write("ui/side.go", "new\n");
    let screen = Screen::with(&[&project], &data, cx);
    let show = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in file manager" };
    let offers = |path: &str, labels: &[&str]| {
        let items = screen.get(|khana| khana.file_items(path));
        let items: Vec<_> = items.iter().map(|item| item.label.to_string()).collect();
        assert_eq!(items, labels, "{path}");
    };
    offers("core/user/age.go", &["Edit", "Mark as viewed", "Copy path", show]);
    // The Project panel does not show this folder yet.
    offers("ui/kit", &["Copy path", show]);
    // An agent deleted this folder with its file.
    offers("docs", &["Copy path"]);
    offers("docs/use.md", &["Mark as viewed", "Copy path"]);
}

#[gpui::test]
fn both_trees_scroll_to_the_file_in_front(cx: &mut TestAppContext) {
    let (project, data) = (Fixture::with(&[("a.go", "a\n")]), TempDir::new().unwrap());
    (10..90).for_each(|at| project.write(&format!("many/{at}.go"), "new\n"));
    let mut screen = Screen::with(&[&project], &data, cx);
    let above = |screen: &Screen, changes: bool| {
        screen.get(|khana| {
            let list = if changes { &khana.changes_scroll } else { &khana.tree_scroll };
            f32::from(-list.0.borrow().base_handle.offset().y)
        })
    };
    screen.run(Command::Changes);
    assert_eq!(above(&screen, true), 0.);
    // The change before the first one is the last one.
    screen.keys("shift-f7");
    assert_eq!(screen.file().as_deref(), Some("many/89.go"));
    assert!(above(&screen, true) > 1000., "{}", above(&screen, true));
    screen.run(Command::Project);
    assert!(above(&screen, false) > 1000., "{}", above(&screen, false));
}

#[gpui::test]
fn the_changes_get_the_focus_first_and_close_after_that(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, _| khana.side = Some(Side::Changes));
    screen.run(Command::Changes);
    assert_eq!(screen.get(|khana| khana.side), Some(Side::Changes));
    screen.run(Command::Changes);
    assert_eq!(screen.get(|khana| khana.side), None);
}

#[gpui::test]
fn the_changes_key_brings_a_change_in_front(cx: &mut TestAppContext) {
    with_both_sets(cx, |_, screen, key| {
        // From a file without changes, with the panel closed and then open.
        for side in [None, Some(Side::Changes), Some(Side::Git)] {
            screen.act(|khana, cx| {
                khana.side = side;
                khana.pick("same.go", None, cx);
                khana.set_view(View::Code, cx);
            });
            screen.keys(&key(Command::Changes));
            assert_eq!(screen.file().as_deref(), Some("a.go"), "{side:?}");
            assert_eq!(screen.get(|khana| khana.side), Some(Side::Changes));
            assert_ne!(screen.get(|khana| khana.view), View::Code);
            screen.keys("down");
            assert_eq!(screen.file().as_deref(), Some("b.go"));
        }
        // The place in a review that has started stays.
        screen.act(|khana, _| khana.side = None);
        screen.keys(&key(Command::Changes));
        assert_eq!(screen.file().as_deref(), Some("b.go"));
        screen.keys("up");
        assert_eq!(screen.file().as_deref(), Some("a.go"));
        // Also out of the terminal and out of an edit.
        screen.run(Command::Terminal);
        assert!(screen.get(|khana| khana.bottom == Some(Bottom::Terminal)));
        screen.keys(&key(Command::Changes));
        screen.keys("down");
        assert_eq!(screen.file().as_deref(), Some("b.go"));
        screen.write();
        screen.keys(&key(Command::Changes));
        screen.keys("up");
        assert_eq!(screen.file().as_deref(), Some("a.go"));
        assert!(screen.get(|khana| khana.editing_here().is_none()));
        // It does not close the list as long as something else is in front.
        screen.act(|khana, cx| khana.pick("same.go", None, cx));
        screen.keys(&key(Command::Changes));
        assert_eq!(screen.file().as_deref(), Some("a.go"));
        screen.keys(&key(Command::Changes));
        assert_eq!(screen.get(|khana| khana.side), None);
    });
}

#[gpui::test]
fn the_arrow_keys_find_the_open_list(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, _| khana.side = Some(Side::Changes));
    let shows = |screen: &Screen, file: &str| assert_eq!(screen.file().as_deref(), Some(file));
    screen.keys("down");
    shows(&screen, "b.go");
    // After an edit and after the search.
    screen.write();
    screen.keys("escape");
    screen.keys("up");
    shows(&screen, "a.go");
    screen.run(Command::Files);
    screen.keys("down");
    shows(&screen, "a.go");
    screen.keys("escape");
    screen.keys("down");
    shows(&screen, "b.go");
    // After a click on the button of the panel.
    let button = gpui::point(px(35.), px(145.));
    screen.cx.simulate_click(button, Modifiers::none());
    assert_eq!(screen.get(|khana| khana.side), None);
    screen.act(|khana, cx| khana.pick("same.go", None, cx));
    screen.cx.simulate_click(button, Modifiers::none());
    screen.settle();
    assert_eq!(screen.get(|khana| khana.side), Some(Side::Changes));
    shows(&screen, "a.go");
    screen.keys("down");
    shows(&screen, "b.go");
    // Somebody who writes a message or reads the code keeps the keys.
    screen.run(Command::Commit);
    screen.keys("up");
    shows(&screen, "b.go");
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| {
        let code = khana.read(cx).code.clone();
        window.focus(&gpui::Focusable::focus_handle(code.read(cx), cx), cx);
    });
    screen.keys("up");
    shows(&screen, "b.go");
    // The file tree has the keys after its shortcut and after a click on its button.
    screen.run(Command::Project);
    screen.keys("home");
    let at = |screen: &Screen| screen.get(|khana| khana.current().unwrap().focus.clone());
    assert_eq!(at(&screen), "a.go");
    screen.run(Command::Git);
    screen.cx.simulate_click(gpui::point(px(35.), px(101.)), Modifiers::none());
    assert_eq!(screen.get(|khana| khana.side), Some(Side::Project));
    screen.keys("down");
    assert_eq!(at(&screen), "b.go");
}

#[gpui::test]
fn the_message_of_an_agent_leads_to_its_changes(cx: &mut TestAppContext) {
    let (first, second, data) = (two_changes(), two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&first, &second], &data, cx);
    screen.act(|khana, cx| khana.pick("same.go", None, cx));
    let (first, second) = (root(&first), root(&second));
    screen.act(|khana, cx| {
        khana.go_project(&first, cx);
        khana.side = None;
        khana.toast = Some(second.clone());
    });
    screen.run(Command::News);
    assert!(screen.get(|khana| khana.is_open(&second)));
    assert_eq!(screen.file().as_deref(), Some("a.go"));
    screen.keys("down");
    assert_eq!(screen.file().as_deref(), Some("b.go"));
}

fn edit_file(screen: &mut Screen, path: &str) {
    let khana = screen.khana.clone();
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.edit_file(path, window, cx)));
}

#[gpui::test]
fn a_file_of_a_panel_opens_for_writing(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    for path in ["same.go", "a.go", "same.go"] {
        edit_file(&mut screen, path);
        screen.settle();
        assert!(screen.get(|khana| khana.editing_here().is_some_and(|it| it.path == path)));
    }
    // A file the user has left in the meantime does not come back.
    screen.act(|khana, cx| khana.close_tab("a.go", cx));
    edit_file(&mut screen, "a.go");
    screen.act(|khana, cx| khana.pick("b.go", None, cx));
    screen.settle();
    let shown = |khana: &Khana| khana.current().unwrap().open_document().map(|it| it.path.clone());
    assert_eq!(screen.get(shown).as_deref(), Some("b.go"));
    assert!(screen.get(|khana| khana.editing.is_none()));
}

#[gpui::test]
fn the_cursor_of_an_edit_is_where_the_user_looks(cx: &mut TestAppContext) {
    let (project, data) = (Fixture::with(&[("long.txt", &text(400, &[]))]), TempDir::new().unwrap());
    project.write("long.txt", text(400, &[300]));
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.write();
    let line = screen
        .khana
        .read_with(&screen.cx, |khana, cx| khana.editing.as_ref().unwrap().editor.read(cx).line());
    assert!((280..=300).contains(&line), "{line}");
}

/// The text in the open edit, and the line of its cursor.
fn edited(screen: &Screen) -> (String, usize) {
    screen.khana.read_with(&screen.cx, |khana, cx| {
        let editor = khana.editing_here().expect("the edit goes on").editor.read(cx);
        (editor.text().to_string(), editor.line())
    })
}

#[gpui::test]
fn an_edit_keeps_the_keys(cx: &mut TestAppContext) {
    type Leave = fn(&mut Screen, &dyn Fn(Command) -> String);
    let ways: &[(&str, Leave)] = &[
        ("a search that is closed", |screen, _| {
            screen.run(Command::Palette);
            screen.keys("escape");
        }),
        ("an action", |screen, key| {
            screen.keys(&key(Command::Action));
            screen.cx.simulate_input("larger");
            screen.keys("enter");
        }),
        ("the settings", |screen, key| {
            screen.keys(&key(Command::Settings));
            screen.keys(&key(Command::Settings));
        }),
        ("the terminal", |screen, _| {
            screen.run(Command::Terminal);
            screen.run(Command::Terminal);
        }),
        ("the list of changes", |screen, key| {
            screen.keys(&key(Command::Changes));
            screen.keys(&key(Command::Changes));
        }),
        ("a click on nothing", |screen, _| {
            screen.cx.simulate_click(gpui::point(px(700.), px(886.)), Modifiers::none());
        }),
        ("a click on a button", |screen, _| {
            screen.act(|khana, _| khana.side = None);
            screen.cx.simulate_click(gpui::point(px(35.), px(233.)), Modifiers::none());
            assert_eq!(screen.get(|khana| khana.side), Some(Side::Structure), "this is the button");
        }),
    ];
    with_both_sets(cx, |_, screen, key| {
        let mut lost = Vec::new();
        for (what, leave) in ways {
            screen.write();
            leave(screen, key);
            screen.settle();
            let (_, line) = edited(screen);
            screen.keys("down");
            screen.cx.simulate_input("mine");
            let (text, now) = edited(screen);
            if now != line + 1 || !text.contains("mine") {
                lost.push(*what);
            }
            screen.run(Command::Cancel);
        }
        assert!(lost.is_empty(), "the keys are lost after {lost:?}");
    });
}

#[gpui::test]
fn shortcuts_work_during_an_edit(cx: &mut TestAppContext) {
    let front = |screen: &Screen| (screen.file().unwrap(), screen.hunk(), screen.get(|khana| khana.view));
    let ends = [
        (Command::Next, ("a.go", 1, View::Unified)),
        (Command::Previous, ("b.go", 0, View::Unified)),
        (Command::Toggle, ("a.go", 0, View::Code)),
        (Command::NextTab, ("b.go", 0, View::Unified)),
        (Command::PreviousTab, ("b.go", 0, View::Unified)),
    ];
    with_both_sets(cx, |_, screen, key| {
        screen.act(|khana, cx| khana.pick("b.go", None, cx));
        let mut dead = Vec::new();
        for (command, (file, hunk, view)) in ends {
            screen.act(|khana, cx| {
                khana.set_view(View::Unified, cx);
                khana.pick("a.go", Some(Want::Hunk(0)), cx);
            });
            screen.write();
            screen.keys(&key(command));
            if front(screen) != (file.to_string(), hunk, view) || screen.get(|it| it.editing.is_some()) {
                dead.push(command);
            }
            screen.act(|khana, cx| khana.finish_edit(cx));
        }
        // This one is about the change in front, so the edit goes on.
        screen.write();
        let marks = |screen: &Screen| screen.get(|khana| khana.current().unwrap().shown.marks.len());
        let before = marks(screen);
        screen.keys(&key(Command::Bookmark));
        if marks(screen) == before {
            dead.push(Command::Bookmark);
        }
        assert!(dead.is_empty(), "these do nothing during an edit: {dead:?}");
    });
}

#[gpui::test]
fn a_line_and_a_definition_are_looked_for_from_the_cursor_of_an_edit(cx: &mut TestAppContext) {
    let code = "package a\n\nfunc target() {}\n\nfunc other() {\n\ttarget()\n}\n";
    let (project, data) = (Fixture::with(&[("a.go", code)]), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("a.go", None, cx));
    screen.write();
    screen.run(Command::Line);
    screen.cx.simulate_input("6");
    screen.keys("enter");
    assert_eq!(edited(&screen).1, 5);
    screen.keys("right");
    screen.run(Command::Definition);
    screen.wait(
        "the names",
        |khana, _| matches!(&khana.popup, Some(Popup::Palette(palette)) if !palette.entries.is_empty()),
    );
    assert_eq!(screen.results(), ["target"]);
}

#[gpui::test]
fn the_arrow_keys_move_the_file_after_an_edit_and_a_search(cx: &mut TestAppContext) {
    let (project, data) = (Fixture::with(&[("long.txt", &text(400, &[]))]), TempDir::new().unwrap());
    let mut screen = Screen::with(&[&project], &data, cx);
    screen.act(|khana, cx| khana.pick("long.txt", None, cx));
    let top = |screen: &Screen| {
        screen.khana.read_with(&screen.cx, |khana, cx| khana.code.read(cx).place().map(|it| it.0))
    };
    for side in [Some(Side::Project), Some(Side::Git), None] {
        for leave in ["an edit", "a search"] {
            screen.act(|khana, _| khana.side = side);
            if leave == "an edit" {
                screen.write();
                screen.keys("escape");
            } else {
                screen.run(Command::Files);
                screen.cx.simulate_input("long");
                screen.keys("enter");
            }
            let before = top(&screen);
            screen.keys("pagedown");
            screen.keys("down");
            assert!(top(&screen) > before, "after {leave} with {side:?}");
        }
    }
    // The tree has the keys once the user goes there.
    screen.act(|khana, _| khana.side = Some(Side::Project));
    screen.run(Command::Project);
    let before = top(&screen);
    screen.keys("down");
    assert_eq!(top(&screen), before);
}

fn page(screen: &Screen) -> Option<String> {
    let text = |khana: &Khana, cx: &gpui::App| Some(khana.page_here()?.editor.read(cx).text().to_string());
    screen.khana.read_with(&screen.cx, text)
}

#[gpui::test]
fn a_new_file_needs_no_project(cx: &mut TestAppContext) {
    for keymap in [Keymap::JetBrains, Keymap::VsCode] {
        let (data, folder) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let mut screen = Screen::open(&data, cx);
        screen.act(|khana, cx| khana.change_settings(cx, |settings| settings.keys.keymap = keymap));
        let keys = screen.get(|khana| khana.settings.keys.clone());
        screen.keys(keys.key(Command::New));
        assert_eq!(page(&screen).as_deref(), Some(""));
        screen.cx.simulate_input("one");
        screen.keys("enter");
        screen.cx.simulate_input("two");
        assert_eq!(page(&screen).as_deref(), Some("one\ntwo"));

        // The first save asks for a place, and the next ones know it.
        let file = folder.path().join("notes.md");
        screen.keys(keys.key(Command::Save));
        screen.cx.simulate_new_path_selection(|_| Some(file.clone()));
        screen.settle();
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\ntwo");
        screen.cx.simulate_input("!");
        screen.keys(keys.key(Command::Save));
        assert!(!screen.cx.did_prompt_for_new_path());
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\ntwo!");
        // Nothing is left to ask about.
        screen.keys(keys.key(Command::CloseTab));
        assert!(!screen.cx.has_pending_prompt());
        assert_eq!(page(&screen), None);
    }
}

#[gpui::test]
fn a_new_file_that_is_not_saved_waits(cx: &mut TestAppContext) {
    let (project, data) = (two_changes(), TempDir::new().unwrap());
    let mut screen = Screen::open(&data, cx);
    screen.run(Command::New);
    screen.cx.simulate_input("mine");
    // Another new file does not take its place.
    screen.run(Command::New);
    assert_eq!(page(&screen).as_deref(), Some("mine"));

    screen.add(&project);
    assert_eq!((page(&screen), screen.file().as_deref()), (None, Some("a.go")));
    screen.run(Command::New);
    assert_eq!((page(&screen), screen.file().as_deref()), (None, Some("a.go")));
    screen.run(Command::CloseProject);
    assert_eq!(page(&screen).as_deref(), Some("mine"));

    // The window closes right after the last letter.
    let khana = screen.khana.clone();
    screen.cx.simulate_input("!");
    screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.ask_to_end(window, cx, |_, _, _| {})));
    let mut screen = Screen::open(&data, cx);
    assert_eq!(page(&screen).as_deref(), Some("mine!"));
    screen.cx.simulate_input("?");
    assert_eq!(page(&screen).map(|text| text.len()), Some(6), "the keys go into the text");
}

#[gpui::test]
fn a_new_file_is_not_closed_without_a_question(cx: &mut TestAppContext) {
    let (data, folder) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let mut screen = Screen::open(&data, cx);
    let close = |screen: &mut Screen, answer: &str| {
        screen.run(Command::CloseTab);
        screen.cx.simulate_prompt_answer(answer);
        screen.settle();
    };
    screen.run(Command::New);
    screen.run(Command::CloseTab);
    assert_eq!((screen.cx.has_pending_prompt(), page(&screen)), (false, None));

    screen.run(Command::New);
    screen.cx.simulate_input("mine");
    close(&mut screen, "Cancel");
    assert_eq!(page(&screen).as_deref(), Some("mine"));
    // Somebody who changes their mind in the dialog keeps the text.
    close(&mut screen, "Save");
    screen.cx.simulate_new_path_selection(|_| None);
    screen.settle();
    assert_eq!(page(&screen).as_deref(), Some("mine"));
    close(&mut screen, "Save");
    let file = folder.path().join("notes.md");
    screen.cx.simulate_new_path_selection(|_| Some(file.clone()));
    screen.settle();
    assert_eq!((page(&screen), fs::read_to_string(&file).unwrap()), (None, "mine".to_string()));

    screen.run(Command::New);
    screen.cx.simulate_input("nothing");
    close(&mut screen, "Do not save");
    assert_eq!(page(&screen), None);
    screen.act(|khana, cx| khana.save_session(cx));
    assert_eq!(page(&Screen::open(&data, cx)), None);
}

#[gpui::test]
fn a_new_file_does_not_overwrite_what_somebody_else_wrote(cx: &mut TestAppContext) {
    let (data, folder) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (file, other) = (folder.path().join("notes.md"), folder.path().join("mine.md"));
    let mut screen = Screen::open(&data, cx);
    screen.run(Command::New);
    screen.cx.simulate_input("mine");
    screen.run(Command::Save);
    screen.cx.simulate_new_path_selection(|_| Some(file.clone()));
    screen.settle();
    fs::write(&file, "agent").unwrap();
    screen.cx.simulate_input("!");
    screen.run(Command::Save);
    assert_eq!(fs::read_to_string(&file).unwrap(), "agent");
    assert!(screen.get(|khana| khana.notice.as_ref().is_some_and(|it| it.contains("notes.md"))));
    // The way out is another place.
    screen.run(Command::Save);
    screen.cx.simulate_new_path_selection(|_| Some(other.clone()));
    screen.settle();
    assert_eq!(fs::read_to_string(&other).unwrap(), "mine!");
}

#[gpui::test]
fn khana_does_not_end_when_it_cannot_keep_a_new_file(cx: &mut TestAppContext) {
    let (data, folder) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let mut screen = Screen::open(&data, cx);
    screen.run(Command::New);
    screen.cx.simulate_input("mine");
    screen.settle();
    // A folder in the place of the file: nothing can be written there.
    let session = data.path().join("session.json");
    let _ = fs::remove_file(&session);
    fs::create_dir_all(session.join("in the way")).unwrap();
    let ended = std::rc::Rc::new(std::cell::Cell::new(false));
    let end = |screen: &mut Screen| {
        let (khana, ended) = (screen.khana.clone(), ended.clone());
        let act = move |_: &mut Khana, _: &mut gpui::Window, _: &mut gpui::Context<Khana>| ended.set(true);
        screen.cx.update(|window, cx| khana.update(cx, |khana, cx| khana.ask_to_end(window, cx, act)));
        screen.settle();
    };
    end(&mut screen);
    assert!(!ended.get());
    assert!(screen.get(|khana| khana.notice.as_ref().is_some_and(|it| it.contains("new file"))));
    screen.run(Command::Save);
    screen.cx.simulate_new_path_selection(|_| Some(folder.path().join("notes.md")));
    screen.settle();
    end(&mut screen);
    assert!(ended.get());
}
