//! A new file without a project. It stays here until the user has saved or closed it.

use std::path::{Path, PathBuf};

use gpui::{App, Context, Entity, Focusable, IntoElement, PromptLevel, Window, div, prelude::*, px};
use serde::{Deserialize, Serialize};

use super::editor::{Editor, EditorEvent};
use super::kit::{button, line, primary, theme, tip};
use super::{Command, Khana};
use crate::core::engine::save_alone;

pub struct Page {
    pub editor: Entity<Editor>,
    /// Where it has been saved.
    file: Option<PathBuf>,
    /// What Khana has written there.
    // shortcut: a change somebody else makes there only shows with the next save. Watch the file when
    // Khana opens single files.
    disk: String,
}

/// A page that is not saved, as it comes back after a restart.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Unsaved {
    file: Option<PathBuf>,
    disk: String,
    text: String,
}

impl Page {
    /// Whether the last words are not on disk yet.
    pub fn waits(&self, cx: &App) -> bool {
        self.editor.read(cx).text() != self.disk
    }

    pub fn unsaved(&self, cx: &App) -> Option<Unsaved> {
        let text = || self.editor.read(cx).text().to_string();
        self.waits(cx).then(|| Unsaved { file: self.file.clone(), disk: self.disk.clone(), text: text() })
    }
}

impl Khana {
    /// The new file on screen. An open project is in front of it.
    pub fn page_here(&self) -> Option<&Page> {
        self.page.as_ref().filter(|_| self.workspace.open.is_none())
    }

    pub fn new_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.open.is_some() {
            return;
        }
        if self.page.as_ref().is_some_and(|page| page.waits(cx)) {
            return self.fail("Save or close this file first.", cx);
        }
        self.open_page(Unsaved::default(), window, cx);
    }

    pub fn open_page(&mut self, page: Unsaved, window: &mut Window, cx: &mut Context<Self>) {
        let Unsaved { file, disk, text } = page;
        let name = file.as_deref().map(Path::to_string_lossy).unwrap_or_default();
        let editor = cx.new(|cx| Editor::file(&name, &text, window, cx));
        cx.subscribe(&editor, |this, _, event, cx| match event {
            EditorEvent::Changed => {
                this.remember(cx);
                cx.notify();
            }
            EditorEvent::Save => this.save_page(false, cx),
            _ => {}
        })
        .detach();
        self.popup = None;
        window.focus(&editor.focus_handle(cx), cx);
        self.page = Some(Page { editor, file, disk });
        cx.notify();
    }

    /// Saves the new file. The first time the user picks the place.
    pub fn save_page(&mut self, close: bool, cx: &mut Context<Self>) {
        let Some(page) = self.page_here() else { return };
        if let Some(file) = page.file.clone() {
            return self.put_page(file, close, cx);
        }
        let home = std::env::home_dir().unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&home, Some("untitled.txt"));
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(file))) => this.put_page(file, close, cx),
                Ok(Err(error)) => this.fail(format!("The save dialog did not open: {error:#}"), cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn put_page(&mut self, file: PathBuf, close: bool, cx: &mut Context<Self>) {
        let Some(page) = &mut self.page else { return };
        let text = page.editor.read(cx).text().to_string();
        let before = page.file.is_some().then_some(page.disk.as_str());
        match save_alone(&file, before, &text) {
            Ok(()) if close => self.page = None,
            Ok(()) => {
                page.editor.update(cx, |editor, cx| editor.rename(&file.to_string_lossy(), cx));
                (page.file, page.disk) = (Some(file), text);
            }
            Err(error) => {
                (page.file, page.disk) = (None, String::new());
                self.fail(format!("{error:#} Save again to pick another place."), cx);
            }
        }
        self.remember(cx);
        cx.notify();
    }

    pub fn close_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.page_here() else { return };
        if !page.waits(cx) {
            return self.drop_page(cx);
        }
        let answers = ["Save", "Do not save", "Cancel"];
        let answer = window.prompt(PromptLevel::Warning, "This file is not saved.", None, &answers, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| match answer {
                Ok(0) => this.save_page(true, cx),
                Ok(1) => this.drop_page(cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn drop_page(&mut self, cx: &mut Context<Self>) {
        self.page = None;
        self.remember(cx);
        cx.notify();
    }

    pub fn page_bar(&self, page: &Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = theme(cx);
        let name = page.file.as_ref().map_or("New file".into(), |file| file.display().to_string());
        let story = match () {
            _ if page.waits(cx) => "Not saved yet",
            _ if page.file.is_some() => "Saved",
            _ => "",
        };
        self.bar(t).child(line(name).max_w_full()).child(div().flex_1()).child(story).child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    button("page-close", "Close", t)
                        .text_color(t.text)
                        .tooltip(tip(self.hint("Close this file", Command::CloseTab)))
                        .on_click(cx.listener(|this, _, window, cx| this.close_page(window, cx))),
                )
                .child(
                    primary("page-save", "Save", t)
                        .tooltip(tip(self.hint("Save this file", Command::Save)))
                        .on_click(cx.listener(|this, _, _, cx| this.save_page(false, cx))),
                ),
        )
    }
}
