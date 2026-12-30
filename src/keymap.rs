//! Commands and their shortcuts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Keymap {
    #[default]
    JetBrains,
    VsCode,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Command {
    Palette,
    Action,
    Files,
    Symbols,
    Text,
    Line,
    Definition,
    Next,
    Previous,
    Accept,
    Reject,
    Restore,
    Viewed,
    Bookmark,
    Follow,
    Compare,
    FromNow,
    Sort,
    Commit,
    Browser,
    Edit,
    Save,
    Cancel,
    Toggle,
    Unified,
    Split,
    Code,
    Fold,
    Wrap,
    Larger,
    Smaller,
    Project,
    Changes,
    Git,
    Structure,
    Bookmarks,
    Pulls,
    Problems,
    Terminal,
    SidePanel,
    BottomPanel,
    Usage,
    Notifications,
    News,
    Dismiss,
    Settings,
    Open,
    New,
    CloseProject,
    NextProject,
    PreviousProject,
    NextTab,
    PreviousTab,
    CloseTab,
    Rename,
    MoveOut,
    Ungroup,
    Theme,
    Notify,
    Server,
    Update,
}

/// Pressing Shift twice. gpui has no name for it, so the window watches for it itself.
pub const DOUBLE_SHIFT: &str = "shift shift";

/// Command, label, then keys for JetBrains Mac, JetBrains Linux, VS Code Mac and VS Code Linux.
#[rustfmt::skip]
pub const COMMANDS: &[(Command, &str, [&str; 4])] = &[
    (Command::Palette, "Search everywhere", [DOUBLE_SHIFT, DOUBLE_SHIFT, "cmd-shift-p", "ctrl-shift-p"]),
    (Command::Action, "Find action", ["cmd-shift-a", "ctrl-shift-a", "f1", "f1"]),
    (Command::Files, "Go to file", ["cmd-shift-o", "ctrl-shift-n", "cmd-p", "ctrl-p"]),
    (Command::Symbols, "Go to symbol", ["cmd-alt-o", "ctrl-alt-shift-n", "cmd-shift-o", "ctrl-shift-o"]),
    (Command::Text, "Find in files", ["cmd-shift-f", "ctrl-shift-f", "cmd-shift-f", "ctrl-shift-f"]),
    (Command::Line, "Go to line", ["cmd-l", "ctrl-g", "ctrl-g", "ctrl-g"]),
    (Command::Definition, "Go to definition", ["cmd-b", "ctrl-b", "f12", "f12"]),
    (Command::Next, "Next change", ["f7", "f7", "alt-f5", "alt-f5"]),
    (Command::Previous, "Previous change", ["shift-f7", "shift-f7", "alt-shift-f5", "alt-shift-f5"]),
    (Command::Accept, "Accept this change", ["alt-a", "alt-a", "alt-a", "alt-a"]),
    (Command::Reject, "Reject this change", ["alt-r", "alt-r", "alt-r", "alt-r"]),
    (Command::Restore, "Take back the last accept or reject", ["cmd-z", "ctrl-z", "cmd-z", "ctrl-z"]),
    (Command::Viewed, "Mark file as viewed", ["alt-v", "alt-v", "alt-v", "alt-v"]),
    (Command::Bookmark, "Bookmark this change", ["f3", "f11", "cmd-alt-k", "ctrl-alt-k"]),
    (Command::Follow, "Follow the agent", ["alt-f", "alt-f", "alt-f", "alt-f"]),
    (Command::Compare, "Compare with…", ["alt-p", "alt-p", "alt-p", "alt-p"]),
    (Command::FromNow, "Count changes from now", ["alt-t", "alt-t", "alt-t", "alt-t"]),
    (Command::Sort, "Sort changes by folder or time", ["alt-o", "alt-o", "alt-o", "alt-o"]),
    (Command::Commit, "Commit", ["cmd-k", "ctrl-k", "cmd-enter", "ctrl-enter"]),
    (Command::Browser, "Open the pull request in the browser", ["alt-g", "alt-g", "alt-g", "alt-g"]),
    (Command::Edit, "Edit this file, or stop editing", ["f4", "f4", "f4", "f4"]),
    (Command::Save, "Save the edit now", ["cmd-s", "ctrl-s", "cmd-s", "ctrl-s"]),
    (Command::Cancel, "Cancel the edit", ["cmd-alt-z", "ctrl-alt-z", "cmd-alt-z", "ctrl-alt-z"]),
    (Command::Toggle, "Diff / code view", ["cmd-d", "ctrl-d", "cmd-k d", "ctrl-k d"]),
    (Command::Unified, "Unified view", ["alt-d", "alt-d", "alt-d", "alt-d"]),
    (Command::Split, "Side by side view", ["alt-s", "alt-s", "alt-s", "alt-s"]),
    (Command::Code, "Code view", ["alt-c", "alt-c", "alt-c", "alt-c"]),
    (Command::Fold, "Hide unchanged lines", ["alt-h", "alt-h", "alt-h", "alt-h"]),
    (Command::Wrap, "Wrap long lines", ["alt-w", "alt-w", "alt-z", "alt-z"]),
    (Command::Larger, "Larger text", ["cmd-=", "ctrl-=", "cmd-=", "ctrl-="]),
    (Command::Smaller, "Smaller text", ["cmd--", "ctrl--", "cmd--", "ctrl--"]),
    (Command::Project, "Project", ["cmd-1", "alt-1", "cmd-shift-e", "ctrl-shift-e"]),
    (Command::Changes, "Changes", ["cmd-0", "alt-0", "ctrl-shift-g", "ctrl-shift-g"]),
    (Command::Git, "Git", ["cmd-9", "alt-9", "ctrl-shift-h", "ctrl-shift-h"]),
    (Command::Structure, "Structure", ["cmd-7", "alt-7", "ctrl-shift-s", "ctrl-shift-s"]),
    (Command::Bookmarks, "Bookmarks", ["cmd-2", "alt-2", "ctrl-shift-b", "ctrl-shift-b"]),
    (Command::Pulls, "Pull requests", ["cmd-3", "alt-3", "ctrl-shift-r", "ctrl-shift-r"]),
    (Command::Problems, "Problems", ["cmd-6", "alt-6", "cmd-shift-m", "ctrl-shift-m"]),
    (Command::Terminal, "Terminal", ["alt-f12", "alt-f12", "ctrl-`", "ctrl-`"]),
    (Command::SidePanel, "Show or hide the side panel", ["shift-escape", "shift-escape", "cmd-b", "ctrl-b"]),
    (Command::BottomPanel, "Show or hide the bottom panel", ["alt-shift-f12", "alt-shift-f12", "cmd-j", "ctrl-j"]),
    (Command::Usage, "Resource usage", ["alt-m", "alt-m", "alt-m", "alt-m"]),
    (Command::Notifications, "Notifications", ["alt-b", "alt-b", "alt-b", "alt-b"]),
    (Command::News, "Go to the project an agent finished in", ["alt-j", "alt-j", "alt-j", "alt-j"]),
    (Command::Dismiss, "Close a message or a list", ["escape", "escape", "escape", "escape"]),
    (Command::Settings, "Settings", ["cmd-,", "ctrl-alt-s", "cmd-,", "ctrl-,"]),
    (Command::Open, "Open a project folder", ["cmd-o", "ctrl-o", "cmd-o", "ctrl-o"]),
    (Command::New, "New file, when no project is open", ["cmd-n", "ctrl-n", "cmd-n", "ctrl-n"]),
    (Command::CloseProject, "Close project", ["cmd-shift-w", "ctrl-shift-f4", "cmd-k f", "ctrl-k f"]),
    (Command::NextProject, "Next project", ["cmd-alt-right", "alt-shift-right", "cmd-alt-right", "alt-shift-right"]),
    (Command::PreviousProject, "Previous project", ["cmd-alt-left", "alt-shift-left", "cmd-alt-left", "alt-shift-left"]),
    (Command::NextTab, "Next file tab", ["ctrl-right", "alt-right", "ctrl-tab", "ctrl-tab"]),
    (Command::PreviousTab, "Previous file tab", ["ctrl-left", "alt-left", "ctrl-shift-tab", "ctrl-shift-tab"]),
    (Command::CloseTab, "Close file tab", ["cmd-w", "ctrl-f4", "cmd-w", "ctrl-w"]),
    (Command::Rename, "Rename group", ["shift-f6", "shift-f6", "f2", "f2"]),
    (Command::MoveOut, "Move project out of its group", ["alt-shift-m", "alt-shift-m", "alt-shift-m", "alt-shift-m"]),
    (Command::Ungroup, "Ungroup, keep projects open", ["alt-shift-g", "alt-shift-g", "alt-shift-g", "alt-shift-g"]),
    (Command::Theme, "Next theme", ["alt-shift-t", "alt-shift-t", "alt-shift-t", "alt-shift-t"]),
    (Command::Notify, "Notify me when an agent finishes", ["alt-shift-b", "alt-shift-b", "alt-shift-b", "alt-shift-b"]),
    (Command::Server, "Install the language server", ["alt-shift-s", "alt-shift-s", "alt-shift-s", "alt-shift-s"]),
    (Command::Update, "Look for a new version, or install it", ["alt-shift-l", "alt-shift-l", "alt-shift-l", "alt-shift-l"]),
];

/// What the commands are for. Each part starts at its command and goes on to the next one.
pub const PARTS: &[(Command, &str)] = &[
    (Command::Palette, "Find"),
    (Command::Next, "Review"),
    (Command::Edit, "Edit"),
    (Command::Toggle, "View"),
    (Command::Project, "Panels"),
    (Command::Open, "Projects and files"),
    (Command::Theme, "Khana"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub keymap: Keymap,
    /// The set a custom keymap starts from.
    pub base: Keymap,
    /// The user's own keys. An empty text takes the key away.
    mine: BTreeMap<Command, String>,
}

impl Keys {
    /// Whether searching works the JetBrains way.
    pub fn jetbrains(&self) -> bool {
        self.set_in_use() == Keymap::JetBrains
    }

    fn set_in_use(&self) -> Keymap {
        if self.keymap == Keymap::Custom { self.base } else { self.keymap }
    }

    pub fn key(&self, command: Command) -> &str {
        self.key_on(command, cfg!(target_os = "macos"))
    }

    fn key_on(&self, command: Command, mac: bool) -> &str {
        if self.keymap == Keymap::Custom
            && let Some(key) = self.mine.get(&command)
        {
            return key;
        }
        let column = if self.jetbrains() { 0 } else { 2 } + if mac { 0 } else { 1 };
        let key = COMMANDS.iter().find(|it| it.0 == command).map_or("", |it| it.2[column]);
        // The user's own keys come first, also before those of a command that is new in this version.
        let taken = self.keymap == Keymap::Custom && self.mine.values().any(|it| it == key);
        if taken { "" } else { key }
    }

    /// The first own key makes a custom set out of the one in use.
    fn own(&mut self) {
        if self.keymap != Keymap::Custom {
            (self.base, self.keymap) = (self.keymap, Keymap::Custom);
        }
    }

    /// Gives a command its own key and takes that key from any other command.
    pub fn set(&mut self, command: Command, key: &str) {
        self.own();
        for (other, ..) in COMMANDS {
            if self.key(*other) == key {
                self.mine.insert(*other, String::new());
            }
        }
        self.mine.insert(command, key.to_string());
    }

    /// Takes the key of a command away.
    pub fn clear(&mut self, command: Command) {
        self.own();
        self.mine.insert(command, String::new());
    }

    pub fn text(&self, command: Command) -> String {
        text(self.key(command), cfg!(target_os = "macos"))
    }
}

/// How a key is written for people: `cmd-shift-a` is `⇧⌘A` on a Mac.
pub fn text(key: &str, mac: bool) -> String {
    if key == DOUBLE_SHIFT {
        return if mac { "⇧⇧" } else { "Shift Shift" }.into();
    }
    key.split(' ').map(|press| press_text(press, mac)).collect::<Vec<_>>().join(" ")
}

fn press_text(press: &str, mac: bool) -> String {
    // The key itself can be a minus: `cmd--`.
    let (modifiers, key) = match press.strip_suffix("--") {
        Some(modifiers) => (modifiers, "-"),
        None => press.rsplit_once('-').filter(|it| !it.1.is_empty()).unwrap_or(("", press)),
    };
    let has = |name| modifiers.split('-').any(|it| it == name);
    let arrow = |mac_key: &str| if mac { mac_key.to_string() } else { capital(key) };
    let key = match key {
        "up" => arrow("↑"),
        "down" => arrow("↓"),
        "left" => arrow("←"),
        "right" => arrow("→"),
        "enter" => arrow("↩"),
        "backspace" => arrow("⌫"),
        _ => capital(key),
    };
    let names = if mac {
        [("ctrl", "⌃"), ("alt", "⌥"), ("shift", "⇧"), ("cmd", "⌘")]
    } else {
        [("ctrl", "Ctrl+"), ("cmd", "Super+"), ("alt", "Alt+"), ("shift", "Shift+")]
    };
    names.iter().filter(|it| has(it.0)).map(|it| it.1).collect::<String>() + &key
}

fn capital(key: &str) -> String {
    let mut letters = key.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_the_way_each_system_does() {
        let mac = [
            ("cmd-shift-a", "⇧⌘A"),
            (DOUBLE_SHIFT, "⇧⇧"),
            ("cmd-alt-o", "⌥⌘O"),
            ("cmd-k d", "⌘K D"),
            ("alt-f12", "⌥F12"),
            ("ctrl-right", "⌃→"),
            ("cmd-,", "⌘,"),
            ("cmd--", "⌘-"),
            ("", ""),
        ];
        for (key, shown) in mac {
            assert_eq!(text(key, true), shown);
        }
        let linux = [
            ("ctrl-alt-shift-n", "Ctrl+Alt+Shift+N"),
            (DOUBLE_SHIFT, "Shift Shift"),
            ("ctrl-k d", "Ctrl+K D"),
            ("ctrl-`", "Ctrl+`"),
            ("alt-right", "Alt+Right"),
        ];
        for (key, shown) in linux {
            assert_eq!(text(key, false), shown);
        }
    }

    #[test]
    fn each_set_has_its_own_keys() {
        let mut keys = Keys::default();
        assert_eq!(
            (keys.key_on(Command::Files, true), keys.key_on(Command::Files, false)),
            ("cmd-shift-o", "ctrl-shift-n")
        );
        keys.keymap = Keymap::VsCode;
        assert_eq!(
            (keys.key_on(Command::Files, true), keys.key_on(Command::Files, false)),
            ("cmd-p", "ctrl-p")
        );
        assert!(!keys.jetbrains());
    }

    #[test]
    fn a_custom_key_only_counts_in_the_custom_set() {
        let mut keys = Keys { keymap: Keymap::Custom, base: Keymap::VsCode, ..Default::default() };
        keys.set(Command::Files, "f5");
        assert_eq!(keys.key_on(Command::Files, true), "f5");
        assert_eq!(keys.key_on(Command::Text, true), "cmd-shift-f");
        keys.keymap = Keymap::JetBrains;
        assert_eq!(keys.key_on(Command::Files, true), "cmd-shift-o");
    }

    #[test]
    fn a_key_belongs_to_one_command() {
        let mut keys = Keys { keymap: Keymap::Custom, ..Default::default() };
        let taken = keys.key(Command::Next).to_string();
        keys.set(Command::Viewed, &taken);
        assert_eq!((keys.key(Command::Viewed), keys.key(Command::Next)), (taken.as_str(), ""));
        keys.set(Command::Next, &taken);
        assert_eq!((keys.key(Command::Viewed), keys.key(Command::Next)), ("", taken.as_str()));
    }

    #[test]
    fn a_new_command_leaves_the_key_the_user_gave_to_another_one() {
        // Written by a Khana that did not know `Larger` yet.
        let mine = BTreeMap::from([(Command::Viewed, "cmd-=".to_string())]);
        let keys = Keys { keymap: Keymap::Custom, base: Keymap::JetBrains, mine };
        assert_eq!((keys.key_on(Command::Viewed, true), keys.key_on(Command::Larger, true)), ("cmd-=", ""));
        assert_eq!(keys.key_on(Command::Smaller, true), "cmd--");
    }

    #[test]
    fn a_change_to_a_built_in_set_makes_a_custom_one() {
        let mut keys = Keys { keymap: Keymap::VsCode, ..Default::default() };
        keys.set(Command::Viewed, "f8");
        assert_eq!((keys.keymap, keys.base), (Keymap::Custom, Keymap::VsCode));
        assert_eq!((keys.key_on(Command::Viewed, true), keys.key_on(Command::Files, true)), ("f8", "cmd-p"));
        let mut keys = Keys::default();
        keys.clear(Command::Viewed);
        assert_eq!((keys.keymap, keys.key(Command::Viewed)), (Keymap::Custom, ""));
    }

    #[test]
    fn every_command_has_a_key_in_every_set() {
        for (_, name, keys) in COMMANDS {
            assert!(keys.iter().all(|key| !key.is_empty()), "{name} has no key");
        }
    }

    #[test]
    fn no_built_in_set_uses_a_key_twice() {
        for column in 0..4 {
            let mut keys: Vec<_> = COMMANDS.iter().map(|it| it.2[column]).collect();
            let count = keys.len();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), count, "column {column}");
        }
    }

    #[test]
    fn the_guide_lists_every_shortcut() {
        let guides =
            [include_str!("../site/en/src/shortcuts.md"), include_str!("../site/fa/src/shortcuts.md")];
        for (_, name, keys) in COMMANDS {
            let cells = [0, 1, 2, 3].map(|column| match text(keys[column], column % 2 == 0) {
                key if key.is_empty() => "–".to_string(),
                key if key.contains('`') => format!("`` {key} ``"),
                key => format!("`{key}`"),
            });
            let row = format!("| {name} | {} |", cells.join(" | "));
            for guide in guides {
                assert!(guide.contains(&row), "missing in the guide: {row}");
            }
        }
    }
}
