use crate::context::Context;
use crate::overlay::Placement;
use crate::theme;
use crate::widgets::{column, label, line};
use gtk4::prelude::*;
use gtk4::{Align, Button, Label, Text, pango};
use std::cell::Cell;
use std::rc::Rc;

const PANEL: &str = "keyboard";
const COLUMNS: usize = 10;
const LOWER: &str = "1234567890qwertyuiopasdfghjkl-zxcvbnm,.@";
const UPPER: &str = "1234567890QWERTYUIOPASDFGHJKL_ZXCVBNM;:?";
const SYMBOLS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~€£°§äöüß";

fn character(layout: &str, index: usize) -> String {
    layout
        .chars()
        .nth(index)
        .map(String::from)
        .unwrap_or_default()
}

fn insert(target: &Text, text: &str) {
    target.delete_selection();
    let mut position = target.position();
    target.insert_text(text, &mut position);
    target.set_position(position);
}

fn erase(target: &Text) {
    if target.selection_bounds().is_some() {
        target.delete_selection();
        return;
    }
    let position = target.position();
    if position > 0 {
        target.delete_text(position - 1, position);
    }
}

fn show_text(preview: &Label, target: &Text) {
    let text = target.text();
    if target.property::<bool>("visibility") {
        preview.set_text(&text);
    } else {
        preview.set_text(&"•".repeat(text.chars().count()));
    }
}

fn key(text: &str, width: i32, pressed: impl Fn() + 'static) -> Button {
    let button = Button::with_label(text);
    button.add_css_class("key");
    button.set_size_request(width, theme::KEY_HEIGHT);
    button.connect_clicked(move |_| pressed());
    button
}

pub fn open(context: &Rc<Context>, target: &Text) {
    target.set_position(-1);
    let panel = column(theme::SPACE_SMALL);
    panel.add_css_class("keyboard");
    let preview = label("", &["keyboard-preview"]);
    preview.set_ellipsize(pango::EllipsizeMode::Start);
    preview.set_max_width_chars(1);
    preview.set_hexpand(true);
    show_text(&preview, target);
    panel.append(&preview);

    let edit = {
        let (target, preview) = (target.downgrade(), preview.downgrade());
        Rc::new(move |change: &dyn Fn(&Text)| {
            if let (Some(target), Some(preview)) = (target.upgrade(), preview.upgrade()) {
                change(&target);
                show_text(&preview, &target);
            }
        })
    };
    let layout = Rc::new(Cell::new(LOWER));
    let mut keys = Vec::new();
    for row in 0..LOWER.chars().count() / COLUMNS {
        let content = line(theme::SPACE_SMALL);
        for index in row * COLUMNS..(row + 1) * COLUMNS {
            let (edit, layout) = (edit.clone(), layout.clone());
            let button = key(&character(LOWER, index), theme::KEY_WIDTH, move || {
                edit(&|target| insert(target, &character(layout.get(), index)));
            });
            content.append(&button);
            keys.push(button.downgrade());
        }
        panel.append(&content);
    }
    let keys = Rc::new(keys);
    let switch = move |wanted: &'static str| {
        let next = if layout.get() == wanted {
            LOWER
        } else {
            wanted
        };
        layout.set(next);
        for (index, button) in keys.iter().enumerate() {
            if let Some(button) = button.upgrade() {
                button.set_label(&character(next, index));
            }
        }
    };

    let wide = theme::KEY_WIDTH * 2 + theme::SPACE_SMALL;
    let actions = line(theme::SPACE_SMALL);
    let shift = switch.clone();
    actions.append(&key("Shift", wide, move || shift(UPPER)));
    actions.append(&key("Symbols", wide, move || switch(SYMBOLS)));
    let space = edit.clone();
    actions.append(&key("Space", wide, move || {
        space(&|target| insert(target, " "));
    }));
    actions.append(&key("Delete", wide, move || edit(&erase)));
    let (overlay, target) = (Rc::downgrade(&context.overlay), target.downgrade());
    let done = key("Done", wide, move || {
        if let Some(overlay) = overlay.upgrade() {
            overlay.close(PANEL);
        }
        if let Some(target) = target.upgrade() {
            target.emit_activate();
        }
    });
    done.add_css_class("primary");
    actions.append(&done);
    panel.append(&actions);

    context.overlay.open(PANEL, &panel, Placement::Center);
    panel.set_valign(Align::End);
    panel.set_margin_bottom(theme::SPACE_PAGE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_character_can_be_typed() {
        for layout in [LOWER, UPPER, SYMBOLS] {
            assert_eq!(layout.chars().count(), 4 * COLUMNS);
        }
        for character in '!'..='~' {
            assert!(
                [LOWER, UPPER, SYMBOLS]
                    .iter()
                    .any(|layout| layout.contains(character)),
                "{character} is missing"
            );
        }
    }
}
