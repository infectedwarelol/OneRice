use crate::hyprland::{self, Mode, Monitor};
use crate::rows::{self, Choice};
use crate::{Change, OnChange};
use gtk4::prelude::*;
use gtk4::{Widget, gio, glib};
use onerice_core::config::DisplayMode;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

const REVERT_SECONDS: u32 = 15;
const SCALES: [&str; 4] = ["1", "1.25", "1.5", "2"];

struct Pending {
    previous: DisplayMode,
    next: DisplayMode,
}

pub struct DisplaySection {
    pub container: gtk4::Box,
    prompt: gtk4::Box,
    content: gtk4::Box,
    countdown: gtk4::Label,
    monitors: RefCell<Vec<Monitor>>,
    pending: RefCell<Option<Pending>>,
    remaining: Cell<u32>,
    busy: Cell<bool>,
    saved: RefCell<Vec<DisplayMode>>,
    changed: OnChange,
    this: Weak<Self>,
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, String> {
    match gio::spawn_blocking(work).await {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(_) => Err("Display request stopped unexpectedly".to_owned()),
    }
}

impl DisplaySection {
    pub fn new(saved: Vec<DisplayMode>, changed: OnChange) -> Rc<Self> {
        let container = rows::section();
        let prompt = rows::section();
        prompt.add_css_class("settings-prompt");
        prompt.set_visible(false);
        let content = rows::section();
        container.append(&prompt);
        container.append(&content);
        let countdown = rows::text("", "settings-heading");
        prompt.append(&countdown);
        let section = Rc::new_cyclic(|this: &Weak<Self>| {
            let keep = this.clone();
            prompt.append(&rows::row("keep", "Keep this mode", "", move || {
                if let Some(section) = keep.upgrade() {
                    section.keep();
                }
            }));
            let revert = this.clone();
            prompt.append(&rows::row("revert", "Go back now", "", move || {
                if let Some(section) = revert.upgrade() {
                    section.revert();
                }
            }));
            Self {
                container,
                prompt,
                content,
                countdown,
                monitors: RefCell::default(),
                pending: RefCell::new(None),
                remaining: Cell::new(0),
                busy: Cell::new(false),
                saved: RefCell::new(saved),
                changed,
                this: this.clone(),
            }
        });
        let this = Rc::downgrade(&section);
        section.container.connect_map(move |_| {
            if let Some(section) = this.upgrade() {
                section.refresh();
            }
        });
        section
    }

    fn refresh(&self) {
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            let result = blocking(hyprland::monitors).await;
            let Some(section) = this.upgrade() else {
                return;
            };
            match result {
                Ok(monitors) if monitors.is_empty() => section.show_message("No active displays"),
                Ok(monitors) => {
                    section.monitors.replace(monitors);
                    section.render();
                }
                Err(error) => section.show_message(&format!("Display unavailable: {error}")),
            }
        });
    }

    fn show_message(&self, message: &str) {
        rows::refill(&self.content, vec![rows::note(message).upcast()]);
    }

    fn render(&self) {
        let mut children: Vec<Widget> = Vec::new();
        for monitor in self.monitors.borrow().iter() {
            let current = monitor.current();
            let modes = monitor.modes();
            let title = if monitor.description.is_empty() {
                monitor.name.clone()
            } else {
                format!("{} ({})", monitor.description, monitor.name)
            };
            children.push(rows::heading(&title).upcast());

            let mut resolutions: Vec<(u32, u32)> =
                modes.iter().map(|mode| (mode.width, mode.height)).collect();
            resolutions.dedup();
            children.push(rows::note("Resolution").upcast());
            children.push(
                self.mode_choices(
                    "resolution",
                    &current,
                    resolutions
                        .into_iter()
                        .filter_map(|(width, height)| {
                            let best = modes
                                .iter()
                                .find(|mode| (mode.width, mode.height) == (width, height))?;
                            Some(Choice {
                                key: best.text(),
                                label: format!("{width} × {height}"),
                                selected: (monitor.width, monitor.height) == (width, height),
                            })
                        })
                        .collect(),
                    |display, mode| display.mode = mode.to_owned(),
                ),
            );

            children.push(rows::note("Refresh rate").upcast());
            children.push(
                self.mode_choices(
                    "refresh",
                    &current,
                    modes
                        .iter()
                        .filter(|mode| (mode.width, mode.height) == (monitor.width, monitor.height))
                        .map(|mode: &Mode| Choice {
                            key: mode.text(),
                            label: format!("{:.2} Hz", mode.refresh),
                            selected: (mode.refresh - monitor.refresh_rate).abs() < 0.01,
                        })
                        .collect(),
                    |display, mode| display.mode = mode.to_owned(),
                ),
            );

            children.push(rows::note("Scale").upcast());
            children.push(
                self.mode_choices(
                    "scale",
                    &current,
                    SCALES
                        .iter()
                        .map(|scale| Choice {
                            key: (*scale).to_owned(),
                            label: format!("{:.0}%", scale.parse::<f64>().unwrap_or(1.0) * 100.0),
                            selected: *scale == current.scale,
                        })
                        .collect(),
                    |display, scale| display.scale = scale.to_owned(),
                ),
            );
        }
        rows::refill(&self.content, children);
    }

    fn mode_choices(
        &self,
        prefix: &str,
        current: &DisplayMode,
        options: Vec<Choice>,
        change: fn(&mut DisplayMode, &str),
    ) -> Widget {
        let this = self.this.clone();
        let current = current.clone();
        rows::choices(
            &format!("{}-{prefix}", current.output),
            options,
            move |key| {
                if let Some(section) = this.upgrade() {
                    let mut next = current.clone();
                    change(&mut next, key);
                    section.request(current.clone(), next);
                }
            },
        )
        .upcast()
    }

    fn request(&self, previous: DisplayMode, next: DisplayMode) {
        if previous == next || self.busy.get() || self.pending.borrow().is_some() {
            return;
        }
        self.busy.set(true);
        self.pending.replace(Some(Pending {
            previous,
            next: next.clone(),
        }));
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            let applied = blocking(move || {
                hyprland::apply(&next)?;
                std::thread::sleep(Duration::from_millis(400));
                let monitors = hyprland::monitors()?;
                let accepted = monitors
                    .iter()
                    .any(|monitor| monitor.name == next.output && monitor.matches(&next));
                if accepted {
                    Ok(())
                } else {
                    Err(std::io::Error::other("The display refused this mode"))
                }
            })
            .await;
            let Some(section) = this.upgrade() else {
                return;
            };
            section.busy.set(false);
            match applied {
                Ok(()) => section.start_countdown(),
                Err(error) => {
                    section.countdown.set_text(&error);
                    section.revert();
                }
            }
        });
    }

    fn start_countdown(&self) {
        self.remaining.set(REVERT_SECONDS);
        self.update_countdown();
        self.content.set_sensitive(false);
        self.prompt.set_visible(true);
        if let Some(keep) = self.countdown.next_sibling() {
            keep.grab_focus();
        }
        let this = self.this.clone();
        glib::timeout_add_seconds_local(1, move || {
            let Some(section) = this.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if section.pending.borrow().is_none() {
                return glib::ControlFlow::Break;
            }
            section
                .remaining
                .set(section.remaining.get().saturating_sub(1));
            if section.remaining.get() == 0 {
                section.revert();
                return glib::ControlFlow::Break;
            }
            section.update_countdown();
            glib::ControlFlow::Continue
        });
    }

    fn update_countdown(&self) {
        self.countdown.set_text(&format!(
            "Going back to the previous mode in {} s",
            self.remaining.get()
        ));
    }

    fn close_prompt(&self) {
        self.content.set_sensitive(true);
        let had_focus = self
            .prompt
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is_ancestor(&self.prompt));
        if had_focus {
            self.content.child_focus(gtk4::DirectionType::TabForward);
        }
        self.prompt.set_visible(false);
    }

    fn keep(&self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let saved = {
            let mut saved = self.saved.borrow_mut();
            saved.retain(|display| display.output != pending.next.output);
            saved.push(pending.next);
            saved.clone()
        };
        self.close_prompt();
        self.refresh();
        (self.changed)(Change::Displays(saved));
    }

    fn revert(&self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.busy.set(true);
        self.close_prompt();
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            let result = blocking(move || hyprland::apply(&pending.previous)).await;
            if let Some(section) = this.upgrade() {
                section.busy.set(false);
                match result {
                    Ok(()) => section.refresh(),
                    Err(error) => {
                        section.show_message(&format!("Could not restore the display: {error}"));
                    }
                }
            }
        });
    }

    pub fn shutdown(&self) {
        if let Some(pending) = self.pending.take()
            && let Err(error) = hyprland::apply(&pending.previous)
        {
            eprintln!("onerice: could not restore display: {error}");
        }
    }
}

impl Drop for DisplaySection {
    fn drop(&mut self) {
        self.shutdown();
    }
}
