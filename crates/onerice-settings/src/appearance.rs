use crate::rows::{self, Choice};
use crate::{Change, OnChange, Wallpaper};
use gtk4::gio;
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
const COLORS: [(&str, &str); 4] = [
    ("#17191a", "Charcoal"),
    ("#0b0c0c", "Black"),
    ("#26302b", "Fern"),
    ("#2b2d33", "Slate"),
];

pub struct AppearanceSection {
    pub container: gtk4::Box,
    value: RefCell<Appearance>,
    wallpapers: Vec<Wallpaper>,
    changed: OnChange,
    this: Weak<Self>,
}

impl AppearanceSection {
    pub fn new(value: Appearance, wallpapers: Vec<Wallpaper>, changed: OnChange) -> Rc<Self> {
        let section = Rc::new_cyclic(|this| Self {
            container: rows::section(),
            value: RefCell::new(value),
            wallpapers,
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
        let wallpapers = {
            let this = self.this.clone();
            let options = self
                .wallpapers
                .iter()
                .map(|wallpaper| Choice {
                    key: wallpaper.name.clone(),
                    label: wallpaper.title.clone(),
                    selected: value.background == Background::Bundled(wallpaper.name.clone()),
                })
                .collect();
            rows::choices("wallpaper", options, move |name| {
                if let Some(section) = this.upgrade() {
                    section.update(|appearance| {
                        appearance.background = Background::Bundled(name.to_owned());
                    });
                }
            })
        };
        let colors = {
            let this = self.this.clone();
            let options = COLORS
                .iter()
                .map(|(color, name)| Choice {
                    key: (*color).to_owned(),
                    label: (*name).to_owned(),
                    selected: value.background == Background::Color((*color).to_owned()),
                })
                .collect();
            rows::choices("color", options, move |color| {
                if let Some(section) = this.upgrade() {
                    section.update(|appearance| {
                        appearance.background = Background::Color(color.to_owned());
                    });
                }
            })
        };
        let image = {
            let this = self.this.clone();
            let current = match &value.background {
                Background::Image(path) => path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                _ => "Choose".to_owned(),
            };
            rows::row("image", "Your own image", &current, move || {
                if let Some(section) = this.upgrade() {
                    section.choose_image();
                }
            })
        };
        rows::refill(
            &self.container,
            vec![
                rows::heading("Accent").upcast(),
                accent.upcast(),
                rows::heading("Motion").upcast(),
                motion.upcast(),
                rows::heading("Wallpaper").upcast(),
                wallpapers.upcast(),
                rows::heading("Solid background").upcast(),
                colors.upcast(),
                image.upcast(),
            ],
        );
    }

    fn choose_image(&self) {
        let filter = gtk4::FileFilter::new();
        filter.add_mime_type("image/*");
        filter.set_name(Some("Images"));
        let filters = gio::ListStore::new::<gtk4::FileFilter>();
        filters.append(&filter);
        let dialog = gtk4::FileDialog::builder()
            .title("Choose a background")
            .filters(&filters)
            .build();
        let window = self
            .container
            .root()
            .and_then(|root| root.downcast::<gtk4::Window>().ok());
        let this = self.this.clone();
        dialog.open(window.as_ref(), gio::Cancellable::NONE, move |result| {
            if let (Some(section), Some(path)) =
                (this.upgrade(), result.ok().and_then(|file| file.path()))
            {
                section.update(|appearance| appearance.background = Background::Image(path));
            }
        });
    }
}
