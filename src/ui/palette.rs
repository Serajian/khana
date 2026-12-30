//! Search everywhere and the command palette.

use std::rc::Rc;
use std::time::Duration;

use gpui::accesskit::Role;
use gpui::{
    Context, Entity, Focusable, IntoElement, MouseButton, ScrollStrategy, SharedString, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use super::bottom::Bottom;
use super::code::{View, Want};
use super::editor::{Editor, EditorEvent};
use super::kit::{CODE_FONT, line, note, shadow, tap, theme};
use super::servers;
use super::side::{file_name, folder_name, status_color, status_letter};
use super::{Act, Command, Khana, Popup, Side};
use crate::core::git::{Base, Status};
use crate::core::review::Viewed;
use crate::core::search::{self, fits, words};
use crate::core::syntax::Symbol;
use crate::core::workspace::Slot;
use crate::keymap::Keymap;
use crate::theme::ThemeId;

const ROW: f32 = 38.;
const MOST: usize = 200;
/// Wait this long after a letter before searching files.
const PAUSE: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    All,
    Files,
    Symbols,
    Actions,
    Text,
    Line,
}

const TABS: [(Mode, &str); 5] = [
    (Mode::All, "All"),
    (Mode::Files, "Files"),
    (Mode::Symbols, "Symbols"),
    (Mode::Actions, "Actions"),
    (Mode::Text, "Text"),
];

/// Letters that change what the VS Code palette looks for.
const SIGNS: [(char, Mode); 4] =
    [('>', Mode::Actions), (':', Mode::Line), ('@', Mode::Symbols), ('%', Mode::Text)];

#[derive(Clone, Copy, PartialEq)]
enum State {
    None,
    On,
    Off,
    Current,
    File(Status),
}

#[derive(Clone)]
pub struct Entry {
    pub label: SharedString,
    pub sub: SharedString,
    state: State,
    key: SharedString,
    act: Act,
}

pub struct Palette {
    mode: Mode,
    input: Entity<Editor>,
    index: usize,
    pub entries: Vec<Entry>,
    /// Where results that arrive later belong.
    later: usize,
    waiting: bool,
    scroll: UniformListScrollHandle,
    _search: Option<Task<()>>,
    _events: Subscription,
}

fn entry(
    label: impl Into<SharedString>,
    act: impl Fn(&mut Khana, &mut Window, &mut Context<Khana>) + 'static,
) -> Entry {
    Entry {
        label: label.into(),
        sub: SharedString::default(),
        state: State::None,
        key: SharedString::default(),
        act: Rc::new(act),
    }
}

impl Entry {
    fn on(self, on: bool) -> Entry {
        Entry { state: if on { State::On } else { State::Off }, ..self }
    }

    fn current(self, on: bool) -> Entry {
        Entry { state: if on { State::Current } else { State::None }, ..self }
    }

    fn sub(self, sub: impl Into<SharedString>) -> Entry {
        Entry { sub: sub.into(), ..self }
    }
}

impl Khana {
    pub fn open_palette(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| Editor::field("Search", window, cx).sized(15., false));
        let _events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            let Some(Popup::Palette(palette)) = &mut this.popup else { return };
            let count = palette.entries.len();
            match event {
                EditorEvent::Changed => return this.palette_typed(cx),
                EditorEvent::Escape => return this.close_popup(window, cx),
                EditorEvent::Enter => {
                    let index = palette.index;
                    return this.palette_pick(index, window, cx);
                }
                EditorEvent::Down if count > 0 => palette.index = (palette.index + 1) % count,
                EditorEvent::Up if count > 0 => palette.index = (palette.index + count - 1) % count,
                EditorEvent::Tab { back } if this.settings.keys.jetbrains() => {
                    let at = TABS.iter().position(|tab| tab.0 == palette.mode).unwrap_or(0);
                    let next = (at + if *back { TABS.len() - 1 } else { 1 }) % TABS.len();
                    return this.palette_mode(TABS[next].0, cx);
                }
                EditorEvent::Empty if !this.settings.keys.jetbrains() => {
                    return this.palette_mode(Mode::Files, cx);
                }
                _ => return,
            }
            palette.scroll.scroll_to_item(palette.index, ScrollStrategy::Nearest);
            cx.notify();
        });
        window.focus(&input.focus_handle(cx), cx);
        self.popup = Some(Popup::Palette(Palette {
            mode,
            input,
            index: 0,
            entries: Vec::new(),
            later: 0,
            waiting: false,
            scroll: UniformListScrollHandle::new(),
            _search: None,
            _events,
        }));
        self.palette_mode(mode, cx);
    }

    fn palette_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let Some(Popup::Palette(palette)) = &mut self.popup else { return };
        palette.mode = mode;
        let hint = match mode {
            Mode::All => "Files, symbols, actions and settings",
            Mode::Files => "File name",
            Mode::Symbols => "Function or type name",
            Mode::Actions => "Type a command, for example wrap",
            Mode::Text => "Text to find in this project",
            Mode::Line => "Line number",
        };
        palette.input.update(cx, |input, cx| {
            input.placeholder = hint.into();
            cx.notify();
        });
        self.palette_search(cx);
    }

    /// Writes something into the field, as if the user had done it.
    pub fn palette_ask(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(Popup::Palette(palette)) = &self.popup else { return };
        palette.input.clone().update(cx, |input, cx| input.set(text, cx));
        self.palette_search(cx);
    }

    fn palette_typed(&mut self, cx: &mut Context<Self>) {
        let Some(Popup::Palette(palette)) = &self.popup else { return };
        let text = palette.input.read(cx).text().to_string();
        let sign =
            SIGNS.iter().find(|sign| text.starts_with(sign.0)).filter(|_| !self.settings.keys.jetbrains());
        if let Some((letter, mode)) = sign {
            palette.input.update(cx, |input, cx| input.set(&text[letter.len_utf8()..], cx));
            return self.palette_mode(*mode, cx);
        }
        self.palette_search(cx);
    }

    fn palette_pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup::Palette(palette)) = &self.popup else { return };
        let Some(act) = palette.entries.get(index).map(|entry| entry.act.clone()) else { return };
        self.close_popup(window, cx);
        act(self, window, cx);
    }

    /// Fills the list: at once with what is known, and a moment later with what has to be read.
    fn palette_search(&mut self, cx: &mut Context<Self>) {
        let Some(Popup::Palette(palette)) = &self.popup else { return };
        let (mode, query) = (palette.mode, palette.input.read(cx).text().trim().to_string());
        let asked = words(&query);
        let actions =
            || self.actions().into_iter().filter(|it| fits(&format!("{} {}", it.label, it.sub), &asked));
        let mut later = 0;
        let entries: Vec<Entry> = match mode {
            Mode::Files => self.file_entries(&asked, MOST),
            Mode::Actions => actions().collect(),
            Mode::Line => self.line_entry(&query).into_iter().collect(),
            Mode::All if query.is_empty() => {
                self.file_entries(&asked, 4).into_iter().chain(actions().take(14)).collect()
            }
            Mode::All => {
                let files = self.file_entries(&asked, 5);
                later = files.len();
                files.into_iter().chain(actions()).collect()
            }
            Mode::Symbols | Mode::Text => Vec::new(),
        };
        let search = match mode {
            Mode::Symbols => self.find_names(query, MOST, cx),
            Mode::All if !query.is_empty() => self.find_names(query, 4, cx),
            Mode::Text if query.chars().count() > 1 => self.find_text(query, cx),
            _ => None,
        };
        let Some(Popup::Palette(palette)) = &mut self.popup else { return };
        palette.waiting = search.is_some();
        palette._search = search;
        (palette.entries, palette.later, palette.index) = (entries, later, 0);
        palette.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn palette_found(&mut self, found: Vec<Entry>, cx: &mut Context<Self>) {
        let Some(Popup::Palette(palette)) = &mut self.popup else { return };
        let at = palette.later;
        // Someone who already moved down keeps the row they are on.
        if palette.index >= at && palette.index > 0 {
            palette.index += found.len();
        }
        palette.entries.splice(at..at, found);
        palette.waiting = false;
        cx.notify();
    }

    fn file_entries(&self, asked: &[String], most: usize) -> Vec<Entry> {
        let Some(project) = self.current() else { return Vec::new() };
        let changed = project.listing.scan.changes.iter().filter(|change| change.status == Status::Deleted);
        let all = project.listing.scan.files.iter().chain(changed.map(|change| &change.path));
        let first = asked.first().map_or("", |word| word.as_str());
        let rank = |path: &str| {
            let name = file_name(path).to_lowercase();
            let open = project.shown.tabs.iter().any(|tab| tab.path == path);
            (!name.starts_with(first), !name.contains(first), !open)
        };
        let mut paths: Vec<&String> = all.filter(|path| fits(path, asked)).collect();
        paths.sort_by_cached_key(|path| (rank(path), path.len(), path.to_string()));
        paths.dedup();
        let entries = paths.into_iter().take(most).map(|path| {
            let to = path.clone();
            let entry = entry(file_name(path).to_string(), move |this, _, cx| this.pick(&to, None, cx));
            let state = project.change(path).map_or(State::None, |change| State::File(change.status));
            Entry { state, ..entry.sub(folder_name(path).to_string()) }
        });
        entries.collect()
    }

    fn line_entry(&self, query: &str) -> Option<Entry> {
        let project = self.current()?;
        let (document, reading) = (project.front_document()?, project.pull.is_some());
        let number: usize = query.parse().ok()?;
        let path = document.path.clone();
        (1..=document.new.lines.len()).contains(&number).then(|| {
            let to = path.clone();
            entry(format!("Go to line {number}"), move |this, _, cx| {
                if let Some(editing) = this.editing_here() {
                    return editing.editor.clone().update(cx, |editor, cx| editor.go_to(number - 1, 0, cx));
                }
                let want = Want::Line(number - 1);
                if reading {
                    return this.code.update(cx, |code, cx| code.go(want, cx));
                }
                this.pick(&to, Some(want), cx)
            })
            .sub(path)
        })
    }

    fn find_names(&self, query: String, most: usize, cx: &mut Context<Self>) -> Option<Task<()>> {
        let project = self.current()?;
        let (root, names) = (project.root.clone(), project.names.clone());
        // VS Code looks in the open file only.
        let files = match self.settings.keys.jetbrains() {
            true => project.listing.scan.files.clone(),
            false => project.shown.file.iter().cloned().collect(),
        };
        let find = move || {
            let mut names = names.lock().unwrap_or_else(|error| error.into_inner());
            names.find(&root, &files, &query, most)
        };
        let show = |(path, symbol): (String, Symbol)| {
            let (sub, line) = (format!("{path}:{}", symbol.line + 1), symbol.line);
            entry(symbol.name, move |this, _, cx| this.pick(&path, Some(Want::Line(line)), cx)).sub(sub)
        };
        Some(Self::find_later(find, show, cx))
    }

    fn find_text(&self, query: String, cx: &mut Context<Self>) -> Option<Task<()>> {
        let project = self.current()?;
        let (root, files) = (project.root.clone(), project.listing.scan.files.clone());
        let find = move || search::text(&root, &files, &query, MOST);
        let show = |hit: search::Hit| {
            let sub = format!("{}:{}", hit.path, hit.line + 1);
            entry(hit.text, move |this, _, cx| this.pick(&hit.path, Some(Want::Line(hit.line)), cx)).sub(sub)
        };
        Some(Self::find_later(find, show, cx))
    }

    fn find_later<T: Send + 'static>(
        find: impl FnOnce() -> Vec<T> + Send + 'static,
        show: impl Fn(T) -> Entry + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let found = cx.background_spawn(async move { find() }).await;
            this.update(cx, |this, cx| this.palette_found(found.into_iter().map(show).collect(), cx)).ok();
        })
    }

    /// Everything the palette can do.
    fn actions(&self) -> Vec<Entry> {
        let keys = &self.settings.keys;
        let run = |label: &str, command: Command| {
            let entry = entry(label.to_string(), move |this, window, cx| this.run(command, window, cx));
            Entry { key: keys.text(command).into(), ..entry }
        };
        let now = &self.settings;
        let project = self.current();
        let mut all = vec![
            run("Wrap long lines", Command::Wrap).on(now.wrap),
            run("Hide unchanged lines", Command::Fold).on(now.fold),
            run("Larger text", Command::Larger),
            run("Smaller text", Command::Smaller),
            run("Follow the agent", Command::Follow).on(self.follow),
            run("Notify me when an agent finishes", Command::Notify).on(now.notify),
            run("Open a project folder…", Command::Open),
        ];
        if let Some(project) = project {
            let viewed = project.shown.file.as_ref().is_some_and(|file| project.viewed(file) == Viewed::Yes);
            all.extend([
                run("Next change", Command::Next),
                run("Previous change", Command::Previous),
                run("Accept this change", Command::Accept),
                run("Reject this change", Command::Reject),
                run("Take back the last accept or reject", Command::Restore),
                run("Mark file as viewed", Command::Viewed).on(viewed),
                run("Bookmark this change", Command::Bookmark),
                run("Go to definition", Command::Definition),
            ]);
            match self.editing_here() {
                Some(_) => all.extend([
                    run("Save the edit now", Command::Save),
                    run("Stop editing", Command::Edit),
                    run("Cancel the edit", Command::Cancel),
                ]),
                None => all.push(run("Edit this file", Command::Edit)),
            }
            if project.pull.is_some() {
                all.push(run("Open the pull request in the browser", Command::Browser));
            }
        } else {
            all.push(run("New file", Command::New));
        }
        all.extend([
            run("View: Unified", Command::Unified).current(self.view == View::Unified),
            run("View: Side by side", Command::Split).current(self.view == View::Split),
            run("View: Code", Command::Code).current(self.view == View::Code),
            run("View: Diff / code", Command::Toggle),
        ]);
        if let Some(project) = project.filter(|project| project.has_git()) {
            let bases = [
                ("Last commit", Base::Commit),
                ("Main branch", Base::Main),
                ("Start of agent's work", Base::Agent),
            ];
            for (label, base) in bases {
                let act =
                    move |this: &mut Khana, _: &mut Window, cx: &mut Context<Khana>| this.set_base(base, cx);
                all.push(entry(format!("Compare with: {label}"), act).current(project.listing.base == base));
            }
            all.extend([
                run("Compare with…", Command::Compare),
                run("Count changes from now", Command::FromNow),
                run("Sort changes by folder or time", Command::Sort),
                run("Commit…", Command::Commit),
            ]);
        }
        all.extend([
            run("Go to file…", Command::Files),
            run("Go to symbol…", Command::Symbols),
            run("Go to line…", Command::Line),
            run("Find in files…", Command::Text),
        ]);
        let panels = [
            ("Project", Side::Project, Command::Project),
            ("Changes", Side::Changes, Command::Changes),
            ("Git", Side::Git, Command::Git),
            ("Structure", Side::Structure, Command::Structure),
            ("Bookmarks", Side::Bookmarks, Command::Bookmarks),
            ("Pull requests", Side::Pulls, Command::Pulls),
        ];
        for (label, side, command) in panels {
            let verb = if self.side == Some(side) { "Hide" } else { "Show" };
            let flip = move |this: &mut Khana, window: &mut Window, cx: &mut Context<Khana>| {
                let side = if this.side == Some(side) { None } else { Some(side) };
                this.turn_side(side, window, cx);
            };
            all.push(Entry {
                key: keys.text(command).into(),
                ..entry(format!("{verb} panel: {label}"), flip)
            });
        }
        for (label, bottom, command) in [
            ("Problems", Bottom::Problems, Command::Problems),
            ("Terminal", Bottom::Terminal, Command::Terminal),
        ] {
            let on = self.bottom == Some(bottom);
            let verb = if on { "Hide" } else { "Show" };
            let next = if on { None } else { Some(bottom) };
            let flip = move |this: &mut Khana, window: &mut Window, cx: &mut Context<Khana>| {
                this.show_bottom(next, window, cx);
            };
            all.push(Entry {
                key: keys.text(command).into(),
                ..entry(format!("{verb} panel: {label}"), flip)
            });
        }
        all.extend([
            run("Show or hide the side panel", Command::SidePanel),
            run("Show or hide the bottom panel", Command::BottomPanel),
            run("Show resource usage", Command::Usage),
            run("Show notifications", Command::Notifications),
            run("Look for a new version, or install it", Command::Update),
        ]);
        if !self.notes.is_empty() {
            all.push(run("Go to the project an agent finished in", Command::News));
        }
        if let Some(helper) = self.helper.as_ref().filter(|helper| helper.state == servers::State::Missing) {
            let label = format!("Install language server: {}", helper.server.name);
            all.push(run(&label, Command::Server));
        }
        all.push(run("Next theme", Command::Theme));
        for id in ThemeId::ALL {
            let pick = move |this: &mut Khana, _: &mut Window, cx: &mut Context<Khana>| {
                this.change_settings(cx, |settings| settings.theme = id);
            };
            all.push(entry(format!("Theme: {}", id.theme().name), pick).current(now.theme == id));
        }
        for (label, keymap) in
            [("JetBrains", Keymap::JetBrains), ("VS Code", Keymap::VsCode), ("Custom", Keymap::Custom)]
        {
            let pick = move |this: &mut Khana, _: &mut Window, cx: &mut Context<Khana>| {
                this.change_settings(cx, |settings| settings.keys.keymap = keymap);
            };
            all.push(entry(format!("Keymap: {label}"), pick).current(keys.keymap == keymap));
        }
        self.project_actions(&mut all);
        if let Some(open) = &self.workspace.open {
            let label = self.workspace.label(open);
            let slot = self.workspace.slot_of(open).map(|slot| &self.workspace.slots[slot]);
            if let Some(Slot::Group { name, .. }) = slot {
                all.extend([
                    run(&format!("Rename group: {name}"), Command::Rename),
                    run(&format!("Ungroup: {name}"), Command::Ungroup),
                    run(&format!("Move {label} out of its group"), Command::MoveOut),
                ]);
            }
            all.extend([
                run(&format!("Close project: {label}"), Command::CloseProject),
                run("Next project", Command::NextProject),
                run("Previous project", Command::PreviousProject),
                run("Next file tab", Command::NextTab),
                run("Previous file tab", Command::PreviousTab),
                run("Close file tab", Command::CloseTab),
            ]);
        }
        all.push(run("Settings", Command::Settings));
        all
    }

    fn project_actions(&self, all: &mut Vec<Entry>) {
        for slot in &self.workspace.slots {
            let group = if let Slot::Group { name, .. } = slot { name.as_str() } else { "" };
            for root in slot.projects() {
                let to = root.clone();
                let go =
                    move |this: &mut Khana, _: &mut Window, cx: &mut Context<Khana>| this.go_project(&to, cx);
                let label = format!("Switch to project: {}", self.workspace.label(root));
                all.push(entry(label, go).current(self.is_open(root)).sub(group.to_string()));
            }
        }
    }

    pub fn palette_view(
        &self,
        palette: &Palette,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = theme(cx);
        let jetbrains = self.settings.keys.jetbrains();
        let name = if jetbrains { "Search everywhere" } else { "Command palette" };
        let tabs = TABS.iter().enumerate().map(|(at, (mode, label))| {
            let on = palette.mode == *mode;
            tap(("mode", at), *label, t)
                .role(Role::Tab)
                .aria_selected(on)
                .tab_stop(false)
                .h(px(32.))
                .px(px(12.))
                .rounded(px(6.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if on { t.strong } else { t.muted })
                .when(on, |it| it.bg(t.sel))
                .when(!on, |it| it.hover(|style| style.text_color(t.strong)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.palette_mode(*mode, cx);
                    if let Some(Popup::Palette(palette)) = &this.popup {
                        window.focus(&palette.input.focus_handle(cx), cx);
                    }
                }))
                .child(*label)
        });
        let sign = SIGNS.iter().find(|sign| sign.1 == palette.mode).filter(|_| !jetbrains);
        let count = palette.entries.len();
        let list = uniform_list(
            "results",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let Some(Popup::Palette(palette)) = &this.popup else { return Vec::new() };
                range
                    .filter_map(|at| Some(palette_row(palette.entries.get(at)?, at, palette.index, cx)))
                    .collect()
            }),
        );
        let typed = !palette.input.read(cx).text().is_empty();
        let nothing = match palette.mode {
            _ if palette.waiting => "Searching…",
            Mode::Line if !typed => "Type a line number.",
            Mode::Text if palette.input.read(cx).text().trim().chars().count() < 2 => {
                "Type at least two letters."
            }
            _ if !typed => "Nothing here yet.",
            _ => "No matches.",
        };
        let foot = match jetbrains {
            true => "↑ ↓ to move, Enter to run, Tab for the next group",
            false => {
                "Type a file name, or start with  >  for commands,  @  for symbols,  :  for a line,  %  for text"
            }
        };
        let dialog = div()
            .id("palette")
            .role(Role::Dialog)
            .aria_label(name)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(660.))
            .max_h(px(520.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(t.border)
            .rounded(px(12.))
            .bg(t.raised)
            .shadow(shadow(24., 64., 0.45))
            .when(jetbrains && palette.mode != Mode::Line, |it| {
                it.child(div().flex().flex_none().gap(px(2.)).px(px(10.)).pt(px(8.)).children(tabs))
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .h(px(52.))
                    .px(px(16.))
                    .border_b_1()
                    .border_color(t.border)
                    .children(sign.map(|sign| {
                        div()
                            .font_family(CODE_FONT)
                            .text_size(px(16.))
                            .text_color(t.accent)
                            .child(sign.0.to_string())
                    }))
                    .child(palette.input.clone()),
            )
            .child(
                div()
                    .p(px(6.))
                    .when(count > 0, |it| {
                        // Half a row shows that there is more.
                        let height = (count as f32 * ROW).min(ROW * 9.5);
                        it.child(list.track_scroll(&palette.scroll).h(px(height)))
                    })
                    .when(count == 0, |it| it.child(note(nothing, t))),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(px(9.))
                    .border_t_1()
                    .border_color(t.border)
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(foot),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(t.scrim)
            .flex()
            .justify_center()
            .items_start()
            .pt(px(84.))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_popup(window, cx)))
            .child(dialog)
    }
}

fn palette_row(entry: &Entry, at: usize, index: usize, cx: &mut Context<Khana>) -> impl IntoElement + use<> {
    let t = theme(cx);
    let (state, color) = match entry.state {
        State::None => ("", t.muted),
        State::On => ("On", t.accent),
        State::Off => ("Off", t.muted),
        State::Current => ("Current", t.accent),
        State::File(status) => (status_letter(status), status_color(status, t)),
    };
    div()
        .id(("result", at))
        .role(Role::ListBoxOption)
        .aria_label(entry.label.clone())
        .aria_selected(at == index)
        .flex()
        .items_center()
        .w_full()
        .gap(px(12.))
        .h(px(ROW))
        .px(px(10.))
        .rounded(px(8.))
        .cursor_pointer()
        .when(at == index, |it| it.bg(t.sel))
        .hover(|style| style.bg(t.sel))
        .on_click(cx.listener(move |this, _, window, cx| this.palette_pick(at, window, cx)))
        .child(line(entry.label.clone()).flex_shrink_0().max_w(px(400.)))
        .child(line(entry.sub.clone()).flex_1().text_size(px(12.)).text_color(t.muted))
        .child(
            div()
                .flex_none()
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(color)
                .child(state),
        )
        .when(!entry.key.is_empty(), |it| {
            it.child(div().flex_none().text_size(px(11.5)).text_color(t.muted).child(entry.key.clone()))
        })
}
