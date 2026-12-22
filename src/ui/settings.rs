//! The settings panel on the right.

use gpui::accesskit::{Role, Toggled};
use gpui::{ClickEvent, Context, IntoElement, Keystroke, Window, div, prelude::*, px};

use super::code::View;
use super::kit::{checkbox, heading, icon_button, link, ring, segments, select, tap, theme, tip};
use super::menu::{Item, item};
use super::{Khana, Settings, TEXT_SIZES};
use crate::core::update::VERSION;
use crate::icons::Icon;
use crate::keymap::{COMMANDS, Command, Keymap, PARTS};
use crate::theme::ThemeId;

/// A pressed key the way the keymap writes it, when it can be a shortcut.
pub fn written(press: &Keystroke) -> Option<String> {
    let m = press.modifiers;
    let function = press.key.len() > 1 && press.key.starts_with('f') && press.key[1..].parse::<u8>().is_ok();
    // A plain letter would stop the user from typing it.
    if !(m.platform || m.control || m.alt || function) {
        return None;
    }
    let names = [(m.platform, "cmd-"), (m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-")];
    Some(names.iter().filter(|it| it.0).map(|it| it.1).collect::<String>() + &press.key)
}

/// A setting with a few values to choose from.
fn choice<T: Copy + PartialEq + 'static>(
    label: &'static str,
    now: T,
    all: &'static [T],
    name: fn(T) -> String,
    set: fn(&mut Settings, T),
    cx: &Context<Khana>,
) -> impl IntoElement + use<T> {
    let button = select(label, label, name(now), theme(cx)).w(px(86.)).on_click(cx.listener(
        move |this, event: &ClickEvent, window, cx| {
            let choice = |value: &T| {
                let value = *value;
                let act = move |this: &mut Khana, _: &mut Window, cx: &mut Context<Khana>| {
                    this.change_settings(cx, |settings| set(settings, value));
                };
                Item { on: value == now, ..item(name(value), act) }
            };
            this.open_menu(event.position(), all.iter().map(choice).collect(), window, cx);
        },
    ));
    div().flex().items_center().justify_between().gap(px(10.)).min_h(px(40.)).child(label).child(button)
}

impl Khana {
    /// Takes the pressed key for the command that waits for one.
    pub fn record(&mut self, press: &Keystroke, cx: &mut Context<Self>) {
        let plain = !press.modifiers.modified();
        match press.key.as_str() {
            "escape" => self.recording = None,
            "backspace" | "delete" if plain => {
                if let Some(command) = self.recording.take() {
                    self.change_settings(cx, |settings| settings.keys.clear(command));
                }
            }
            _ => {
                if let (Some(key), Some(command)) = (written(press), self.recording) {
                    self.recording = None;
                    self.give_key(command, &key, cx);
                }
            }
        }
        cx.notify();
    }

    /// Gives a command its keys, and says which command has lost them.
    pub fn give_key(&mut self, command: Command, key: &str, cx: &mut Context<Self>) {
        let had =
            |it: &&(Command, &'static str, [&str; 4])| it.0 != command && self.settings.keys.key(it.0) == key;
        let lost = COMMANDS.iter().find(had).map(|it| it.1);
        self.change_settings(cx, |settings| settings.keys.set(command, key));
        if let Some(name) = lost {
            let key = self.settings.keys.text(command);
            self.fail(format!("{key} was for “{name}”, which has no keys now."), cx);
        }
    }

    pub fn settings_panel(&self, _: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.settings_open {
            return None;
        }
        let t = theme(cx);
        let now = &self.settings;
        let section = || div().flex().flex_col().gap(px(10.));
        let change =
            |change: fn(&mut Settings)| Self::press(cx, move |this, _, cx| this.change_settings(cx, change));

        let themes = ThemeId::ALL.map(|id| {
            let look = id.theme();
            let on = now.theme == id;
            let strip =
                |share: f32, color: gpui::Rgba| div().h_full().flex_basis(gpui::relative(share)).bg(color);
            tap(look.name, look.name, t)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .w(px(135.))
                .h(px(64.))
                .p(px(8.))
                .flex_col()
                .items_start()
                .justify_between()
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .when(on, |it| it.shadow(vec![ring(t.accent, 1.)]))
                .rounded(px(10.))
                .bg(t.bg)
                .on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change_settings(cx, |settings| settings.theme = id)
                    }),
                )
                .child(
                    div()
                        .flex()
                        .w_full()
                        .h(px(22.))
                        .rounded(px(5.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(t.border)
                        .child(strip(0.5, look.bg))
                        .child(strip(0.25, look.accent))
                        .child(strip(0.25, look.keyword)),
                )
                .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::MEDIUM).child(look.name))
        });

        let split = now.diff == View::Split;
        let diffs = [
            (
                "Unified".into(),
                !split,
                Self::press(cx, |this, _, cx| this.set_view(View::Unified, cx)),
                Some(self.hint("Old and new code in one column", Command::Unified)),
            ),
            (
                "Side by side".into(),
                split,
                Self::press(cx, |this, _, cx| this.set_view(View::Split, cx)),
                Some(self.hint("Old and new code next to each other", Command::Split)),
            ),
        ];

        let toggle = |label: &'static str, on: bool, about: Option<String>, flip: fn(&mut Settings)| {
            tap(label, label, t)
                .when_some(about, |it, about| it.tooltip(tip(about)))
                .role(Role::CheckBox)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .gap(px(10.))
                .min_h(px(36.))
                .on_click(cx.listener(move |this, _, _, cx| this.change_settings(cx, flip)))
                .child(checkbox("box", label, on, t).tab_stop(false))
                .child(label)
        };
        let keys = |command: Command| Some(now.keys.text(command)).filter(|key| !key.is_empty());
        let toggles = [
            toggle("Wrap long lines", now.wrap, keys(Command::Wrap), |settings| {
                settings.wrap = !settings.wrap
            }),
            toggle("Hide unchanged lines", now.fold, keys(Command::Fold), |settings| {
                settings.fold = !settings.fold
            }),
            toggle("Notify me when an agent finishes", now.notify, keys(Command::Notify), |settings| {
                settings.notify = !settings.notify
            }),
        ];
        let updates = section()
            .gap(px(2.))
            .child(heading("Updates", t))
            .when(self.place.is_some(), |it| {
                it.child(toggle("Look for a new version once a day", now.updates, None, |settings| {
                    settings.updates = !settings.updates
                }))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .min_h(px(36.))
                    .child(format!("Khana {VERSION}"))
                    .when(self.place.is_some(), |it| {
                        it.child(
                            link("check-now", "Check now", t)
                                .tooltip(tip(self.hint("Look for a new version", Command::Update)))
                                .on_click(cx.listener(|this, _, _, cx| this.look_for_update(true, cx))),
                        )
                    }),
            );
        let text_size = choice(
            "Text size",
            now.text_size,
            TEXT_SIZES,
            |size| format!("{size} px"),
            |settings, size| settings.text_size = size,
            cx,
        );
        let quiet = choice(
            "Agent is done after no edits for",
            now.done_after,
            &[5, 10, 20, 30, 60, 120],
            |seconds| format!("{seconds} s"),
            |settings, seconds| settings.done_after = seconds,
            cx,
        );

        let keys = &now.keys;
        let custom = keys.keymap == Keymap::Custom;
        let keymaps = [
            (
                "JetBrains".into(),
                keys.keymap == Keymap::JetBrains,
                change(|it| it.keys.keymap = Keymap::JetBrains),
                None,
            ),
            (
                "VS Code".into(),
                keys.keymap == Keymap::VsCode,
                change(|it| it.keys.keymap = Keymap::VsCode),
                None,
            ),
            ("Custom".into(), custom, change(|it| it.keys.keymap = Keymap::Custom), None),
        ];
        let base = keys.base;
        let base_name = if base == Keymap::VsCode { "VS Code" } else { "JetBrains" };
        let copied = custom.then(|| {
            div().flex().items_center().justify_between().child("Copied from").child(
                select("key-base", "Copied from", base_name, t).w(px(120.)).on_click(cx.listener(
                    move |this, event: &ClickEvent, window, cx| {
                        let choice = |label: &'static str, it: Keymap| Item {
                            on: it == base,
                            ..item(label, move |this, _, cx| {
                                this.change_settings(cx, |settings| settings.keys.base = it);
                            })
                        };
                        let items =
                            vec![choice("JetBrains", Keymap::JetBrains), choice("VS Code", Keymap::VsCode)];
                        this.open_menu(event.position(), items, window, cx);
                    },
                )),
            )
        });
        let row = |label: &'static str, key: String| {
            let key_box = div()
                .flex_none()
                .px(px(7.))
                .py(px(2.))
                .rounded(px(5.))
                .bg(t.bg)
                .border_1()
                .border_color(t.border)
                .text_color(t.strong)
                .text_size(px(11.5))
                .whitespace_nowrap()
                .child(key);
            (label, key_box)
        };
        let line = || {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(32.))
                .border_b_1()
                .border_color(t.border)
                .text_size(px(12.))
        };
        let shortcuts = COMMANDS.iter().map(|(command, label, _)| {
            let waiting = self.recording == Some(*command);
            let text = match keys.text(*command) {
                _ if waiting => "Press keys…".into(),
                text if text.is_empty() => "None".into(),
                text => text,
            };
            let part = PARTS.iter().find(|part| part.0 == *command);
            let label =
                if *command == Command::Palette && !keys.jetbrains() { "Command palette" } else { *label };
            let (label, key) = row(label, text);
            let command = *command;
            let change = link(("change-key", command as usize), if waiting { "Cancel" } else { "Change" }, t)
                .aria_label(format!("Change keys: {label}"))
                .text_color(t.muted)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.recording = if this.recording == Some(command) { None } else { Some(command) };
                    cx.notify();
                }));
            div().children(part.map(|part| heading(part.1, t).pt(px(14.)).pb(px(4.)))).child(
                line().child(div().flex_1().min_w_0().child(label)).child(change.flex_none()).child(key),
            )
        });
        let mac = cfg!(target_os = "macos");
        let fixed = [
            row("Move in file tree", if mac { "↑ ↓" } else { "Up Down" }.into()),
            row("Open or close folder", if mac { "→ ←" } else { "Right Left" }.into()),
        ]
        .map(|(label, key)| line().child(div().flex_1().child(label)).child(key));
        let more = if custom { "" } else { " Your first own keys make a Custom set out of this one." };
        let hint = div().text_size(px(12.)).line_height(px(18.)).text_color(t.muted).child(format!(
            "Press Change, then the new keys. Backspace takes the keys away, Escape cancels.{more}"
        ));

        Some(
            div()
                .id("settings-panel")
                .role(Role::Complementary)
                .aria_label("Settings")
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(22.))
                .w(px(320.))
                .h_full()
                .overflow_y_scroll()
                .px(px(20.))
                .pt(px(8.))
                .pb(px(20.))
                .bg(t.panel)
                .border_l_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .min_h(px(36.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.strong)
                                .child("Settings"),
                        )
                        .child(
                            icon_button(
                                "close-settings",
                                Icon::Close,
                                32.,
                                self.hint("Close settings", Command::Settings),
                                t,
                            )
                            .mr(px(-8.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.run(Command::Settings, window, cx)),
                            ),
                        ),
                )
                .child(
                    section()
                        .child(heading("Theme", t))
                        .child(div().flex().flex_wrap().gap(px(8.)).children(themes)),
                )
                .child(
                    section()
                        .child(heading("Default diff view", t))
                        .child(segments("diff", 34., true, diffs, t)),
                )
                .child(
                    section()
                        .gap(px(2.))
                        .child(heading("Review", t))
                        .child(text_size)
                        .children(toggles)
                        .child(quiet),
                )
                .child(updates)
                .child(
                    section()
                        .child(heading("Keymap", t))
                        .child(segments("keymap", 34., true, keymaps, t))
                        .children(copied)
                        .child(hint)
                        .child(div().flex().flex_col().children(shortcuts).children(fixed)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_needs_more_than_a_letter() {
        let keys = [
            ("a", None),
            ("shift-a", None),
            ("f5", Some("f5")),
            ("shift-cmd-a", Some("cmd-shift-a")),
            ("shift-alt-ctrl-n", Some("ctrl-alt-shift-n")),
        ];
        for (pressed, expected) in keys {
            assert_eq!(written(&Keystroke::parse(pressed).unwrap()).as_deref(), expected, "{pressed}");
        }
    }
}
