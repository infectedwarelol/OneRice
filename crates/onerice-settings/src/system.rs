use crate::rows::{self, Choice};
use crate::{Change, OnChange, hyprland};
use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::cell::RefCell;
use std::fs;
use std::rc::{Rc, Weak};

const OVERLAY_BUTTONS: [(&str, &str); 3] = [
    ("BTN_MODE", "Guide"),
    ("BTN_SELECT", "Select"),
    ("BTN_THUMBL", "Left stick press"),
];

pub struct SystemSection {
    pub container: gtk4::Box,
    button_choices: gtk4::Box,
    information: gtk4::Box,
    overlay_button: RefCell<String>,
    changed: OnChange,
    this: Weak<Self>,
}

fn read_line(path: &str) -> String {
    fs::read_to_string(path)
        .map(|text| text.trim().to_owned())
        .unwrap_or_else(|_| "Unknown".to_owned())
}

fn system_name(release: &str) -> Option<String> {
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|name| name.trim_matches(['"', '\'']).to_owned())
}

fn memory_gibibytes(information: &str) -> Option<f64> {
    let kibibytes: f64 = information
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(kibibytes / 1024.0 / 1024.0)
}

fn collect() -> Vec<(&'static str, String)> {
    let unknown = || "Unknown".to_owned();
    vec![
        ("OneRice", env!("CARGO_PKG_VERSION").to_owned()),
        (
            "System",
            system_name(&read_line("/etc/os-release")).unwrap_or_else(unknown),
        ),
        ("Kernel", read_line("/proc/sys/kernel/osrelease")),
        (
            "Hyprland",
            hyprland::version().unwrap_or_else(|_| "Not running".to_owned()),
        ),
        ("Computer name", read_line("/proc/sys/kernel/hostname")),
        (
            "Memory",
            memory_gibibytes(&read_line("/proc/meminfo"))
                .map_or_else(unknown, |size| format!("{size:.1} GiB")),
        ),
    ]
}

impl SystemSection {
    pub fn new(overlay_button: String, changed: OnChange) -> Rc<Self> {
        let container = rows::section();
        let button_choices = rows::section();
        let information = rows::section();
        container.append(&rows::heading("Controller button for the quick menu"));
        container.append(&button_choices);
        container.append(&rows::note("Takes effect the next time OneRice starts."));
        container.append(&rows::heading("About this computer"));
        container.append(&information);
        let section = Rc::new_cyclic(|this| Self {
            container,
            button_choices,
            information,
            overlay_button: RefCell::new(overlay_button),
            changed,
            this: this.clone(),
        });
        section.render();
        section.load();
        section
    }

    fn render(&self) {
        let current = self.overlay_button.borrow().clone();
        let options = OVERLAY_BUTTONS
            .iter()
            .map(|(key, label)| Choice {
                key: (*key).to_owned(),
                label: (*label).to_owned(),
                selected: *key == current,
            })
            .collect();
        let this = self.this.clone();
        let choices = rows::choices("overlay", options, move |button| {
            if let Some(section) = this.upgrade() {
                section.overlay_button.replace(button.to_owned());
                section.render();
                (section.changed)(Change::OverlayButton(button.to_owned()));
            }
        });
        rows::refill(&self.button_choices, vec![choices.upcast()]);
    }

    fn load(&self) {
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            if let (Ok(values), Some(section)) =
                (gio::spawn_blocking(collect).await, this.upgrade())
            {
                let children = values
                    .iter()
                    .map(|(title, value)| rows::information(title, value).upcast())
                    .collect();
                rows::refill(&section.information, children);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_system_files() {
        assert_eq!(
            system_name("NAME=x\nPRETTY_NAME=\"Arch Linux\"\n").as_deref(),
            Some("Arch Linux")
        );
        assert_eq!(memory_gibibytes("MemTotal: 2097152 kB"), Some(2.0));
        assert_eq!(memory_gibibytes("MemTotal:"), None);
    }
}
