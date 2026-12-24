use crate::rows::{self, Choice};
use crate::{Change, OnChange};
use gtk4::prelude::*;
use onerice_core::config::{Appearance, Background};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

const ACCENTS: [(&str, &str); 6] = [
    ("#3f9b46", "Paddy"),
    ("#7f9a2f", "Moss"),
    ("#2f9484", "Jade"),
    ("#4a86c5", "Rain"),
    ("#b9772f", "Clay"),
    ("#b5566a", "Plum"),
];
pub struct AppearanceSection {
    pub container: gtk4::Box,
    value: RefCell<Appearance>,
    choose_background: Rc<dyn Fn()>,
    changed: OnChange,
    this: Weak<Self>,
}

impl AppearanceSection {
    pub fn new(value: Appearance, choose_background: Rc<dyn Fn()>, changed: OnChange) -> Rc<Self> {
        let section = Rc::new_cyclic(|this| Self {
            container: rows::section(),
            value: RefCell::new(value),
            choose_background,
            changed,
            this: this.clone(),
        });
        section.render();
        section
    }

    fn update(&self, change: impl FnOnce(&mut Appearance)) {
        change(&mut self.value.borrow_mut());
        let value = self.value.borrow().clone();
        self.render();
        (self.changed)(Change::Appearance(value));
    }

    fn render(&self) {
        let value = self.value.borrow().clone();
        let accent = {
            let this = self.this.clone();
            let options = ACCENTS
                .iter()
                .map(|(color, name)| Choice {
                    key: (*color).to_owned(),
                    label: (*name).to_owned(),
                    selected: value.accent.eq_ignore_ascii_case(color),
                })
                .collect();
            rows::choices("accent", options, move |color| {
                if let Some(section) = this.upgrade() {
                    section.update(|appearance| appearance.accent = color.to_owned());
                }
            })
        };
        let motion = {
            let this = self.this.clone();
            rows::row(
                "reduced-motion",
                "Reduce motion",
                if value.reduced_motion { "On" } else { "Off" },
                move || {
                    if let Some(section) = this.upgrade() {
                        section.update(|appearance| {
                            appearance.reduced_motion = !appearance.reduced_motion;
                        });
                    }
                },
            )
        };
        let background = {
            let choose = self.choose_background.clone();
            let current = match &value.background {
                Background::Bundled(_) => "Bundled wallpaper".to_owned(),
                Background::Color(_) => "Solid color".to_owned(),
                Background::Image(path) => path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            };
            rows::row("background", "Change background", &current, move || {
                choose();
            })
        };
        rows::refill(
            &self.container,
            vec![
                rows::heading("Accent").upcast(),
                accent.upcast(),
                rows::heading("Motion").upcast(),
                motion.upcast(),
                rows::heading("Background").upcast(),
                background.upcast(),
            ],
        );
    }

    pub fn sync(&self, appearance: &Appearance) {
        if *self.value.borrow() != *appearance {
            self.value.replace(appearance.clone());
            self.render();
        }
    }
}
