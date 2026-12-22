//! Tells about a newer Khana and installs it when the user says so.

use std::time::{Duration, SystemTime};

use anyhow::Result;
use gpui::{Context, IntoElement, Window, div, prelude::*, px};

use super::kit::{button, dot, link, primary, tap, theme, tip};
use super::notices::card;
use super::{Command, Khana};
use crate::core::update::{Release, VERSION, install, newest};

const DAY: Duration = Duration::from_secs(24 * 3600);
/// How often to look whether a day has gone by. A sleeping computer does not count along.
const LOOK: Duration = Duration::from_secs(3600);

/// A newer Khana, and how far it has come.
pub struct Update {
    pub release: Release,
    pub step: Step,
    /// The user has closed the message, so only the status bar tells about it.
    pub later: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Offered,
    Installing,
    /// It runs with the next start.
    Installed,
}

impl Khana {
    /// Asks for a newer version once a day, as long as the user lets it.
    pub fn watch_updates(&self, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else { return };
        cx.background_spawn(async move { place.clean() }).detach();
        cx.spawn(async move |this, cx| {
            let look = |this: &mut Self, cx: &mut Context<Self>| {
                if this.update_is_due() {
                    this.look_for_update(false, cx);
                }
            };
            while this.update(cx, look).is_ok() {
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    pub fn update_is_due(&self) -> bool {
        let long_ago = |time: SystemTime| time.elapsed().map_or(true, |it| it >= DAY);
        self.place.is_some()
            && self.settings.updates
            && self.update.as_ref().is_none_or(|it| it.later && it.step == Step::Offered)
            && self.looked.is_none_or(long_ago)
    }

    /// `asked`: the user wants to know now, so every answer is shown.
    pub fn look_for_update(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else {
            if asked {
                self.fail("You have built this Khana yourself, so it does not look for new versions.", cx);
            }
            return;
        };
        let look = cx.background_spawn(async move { newest(&place) });
        cx.spawn(async move |this, cx| {
            let found = look.await;
            this.update(cx, |this, cx| this.found_update(found, asked, cx)).ok();
        })
        .detach();
    }

    pub fn found_update(&mut self, found: Result<Option<Release>>, asked: bool, cx: &mut Context<Self>) {
        let release = match found {
            Ok(release) => release,
            Err(error) if asked => return self.fail(format!("GitHub did not answer. {error:#}"), cx),
            Err(error) => return eprintln!("khana: no answer about a new version: {error:#}"),
        };
        self.looked = Some(SystemTime::now());
        self.remember(cx);
        if release.is_none() && asked {
            self.fail(format!("Khana {VERSION} is the newest version."), cx);
        }
        // One that is on its way or installed already stays.
        if self.update.as_ref().is_none_or(|it| it.step == Step::Offered) {
            self.update = release.map(|release| Update { release, step: Step::Offered, later: false });
        } else if asked && let Some(update) = &mut self.update {
            update.later = false;
        }
        cx.notify();
    }

    pub fn start_update(&mut self, cx: &mut Context<Self>) {
        let (Some(update), Some(place)) = (&mut self.update, self.place.clone()) else { return };
        (update.step, update.later) = (Step::Installing, false);
        let release = update.release.clone();
        let work = cx.background_spawn(async move { install(&place, &release) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                if let Some(update) = &mut this.update {
                    update.step = if done.is_ok() { Step::Installed } else { Step::Offered };
                }
                if let Err(error) = done {
                    this.fail(
                        format!("The update did not work, so Khana is still the old one. {error:#}"),
                        cx,
                    );
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Goes one step on: look for a new version, install it, start it.
    pub fn run_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.update.as_ref().map(|update| update.step) {
            None => self.look_for_update(true, cx),
            Some(Step::Offered) => self.start_update(cx),
            Some(Step::Installing) => {}
            Some(Step::Installed) => self.restart(window, cx),
        }
    }

    /// Closes the message about a new version. Says whether there was one to close.
    pub fn put_off_update(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(update) = self.update.as_mut().filter(|it| !it.later && it.step != Step::Installing) else {
            return false;
        };
        update.later = true;
        self.remember(cx);
        cx.notify();
        true
    }

    /// A new version in the status bar. It stays there when the message is closed.
    pub fn update_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let t = theme(cx);
        self.place.as_ref()?;
        let update = self.update.as_ref()?;
        let version = &update.release.version;
        let (label, about) = match update.step {
            Step::Offered => (format!("Update to Khana {version}"), "Install the new version"),
            Step::Installing => (format!("Getting Khana {version}…"), "You can go on working"),
            Step::Installed => (format!("Restart for Khana {version}"), "Start the new version"),
        };
        Some(
            tap("update-status", label.clone(), t)
                .flex_none()
                .gap(px(6.))
                .h(px(24.))
                .px(px(9.))
                .rounded(px(6.))
                .hover(|style| style.bg(t.sel))
                .text_color(t.strong)
                .tooltip(tip(self.hint(about, Command::Update)))
                .on_click(cx.listener(|this, _, window, cx| this.run_update(window, cx)))
                .child(dot(7., t.accent))
                .child(label),
        )
    }

    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_first(&self.roots(), window, cx, |this, _, cx| {
            if let Some(place) = &this.place {
                cx.set_restart_path(place.start());
                cx.restart();
            }
        });
    }

    pub fn update_card(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let t = theme(cx);
        let update = self.update.as_ref().filter(|update| !update.later)?;
        let version = &update.release.version;
        let (title, about) = match update.step {
            Step::Offered => (format!("Khana {version} is here"), format!("You have {VERSION}.")),
            Step::Installing => (format!("Getting Khana {version}…"), "You can go on working.".into()),
            Step::Installed => {
                (format!("Khana {version} is installed"), "It opens with the next start of Khana.".into())
            }
        };
        let page = update.release.page.clone();
        let later = |label: &'static str| {
            button("update-later", label, t)
                .tooltip(tip(self.hint("Close this message", Command::Dismiss)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.put_off_update(cx);
                }))
        };
        let buttons = div().flex().items_center().gap(px(8.)).justify_end();
        let buttons = match update.step {
            Step::Offered => Some(
                buttons
                    .child(
                        link("update-news", "What is new", t)
                            .ml(px(-8.))
                            .on_click(move |_, _, cx| cx.open_url(&page)),
                    )
                    .child(div().flex_1())
                    .child(later("Later"))
                    .child(
                        primary("update-start", "Update", t)
                            .tooltip(tip(self.hint("Install the new version", Command::Update)))
                            .on_click(cx.listener(|this, _, _, cx| this.start_update(cx))),
                    ),
            ),
            Step::Installing => None,
            Step::Installed => Some(
                buttons.child(later("Later")).child(
                    primary("update-restart", "Restart", t)
                        .tooltip(tip(self.hint("Start the new version", Command::Update)))
                        .on_click(cx.listener(|this, _, window, cx| this.restart(window, cx))),
                ),
            ),
        };
        let text = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.strong).child(title))
            .child(div().text_size(px(12.)).text_color(t.muted).child(about));
        Some(card("update", t).child(text).children(buttons))
    }
}
