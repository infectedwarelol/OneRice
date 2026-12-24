use gtk4::prelude::*;
use gtk4::{Align, Button, Grid, Label, Orientation, Widget, pango};

const CHOICE_COLUMNS: usize = 4;

pub fn section() -> gtk4::Box {
    gtk4::Box::new(Orientation::Vertical, 8)
}

pub fn text(content: &str, class: &str) -> Label {
    let label = Label::new(Some(content));
    label.add_css_class(class);
    label.set_halign(Align::Start);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label
}

pub fn heading(content: &str) -> Label {
    text(content, "settings-heading")
}

pub fn note(content: &str) -> Label {
    text(content, "muted")
}

fn pair(title: &str, value: &str) -> gtk4::Box {
    let content = gtk4::Box::new(Orientation::Horizontal, 16);
    let title = Label::new(Some(title));
    title.set_hexpand(true);
    title.set_xalign(0.0);
    title.set_ellipsize(pango::EllipsizeMode::End);
    let value = Label::new(Some(value));
    value.add_css_class("muted");
    value.set_ellipsize(pango::EllipsizeMode::End);
    content.append(&title);
    content.append(&value);
    content
}

pub fn row(key: &str, title: &str, value: &str, activate: impl Fn() + 'static) -> Button {
    let button = Button::builder().child(&pair(title, value)).build();
    button.add_css_class("settings-row");
    button.set_widget_name(key);
    button.connect_clicked(move |_| activate());
    button
}

pub fn information(title: &str, value: &str) -> gtk4::Box {
    let content = pair(title, value);
    content.add_css_class("settings-information");
    content.set_focusable(true);
    content.set_widget_name(title);
    content
}

pub struct Choice {
    pub key: String,
    pub label: String,
    pub selected: bool,
}

pub fn choices(prefix: &str, options: Vec<Choice>, select: impl Fn(&str) + 'static) -> Grid {
    let grid = Grid::builder()
        .column_spacing(8)
        .row_spacing(8)
        .column_homogeneous(true)
        .build();
    let select = std::rc::Rc::new(select);
    for (index, option) in options.into_iter().enumerate() {
        let label = Label::new(Some(&option.label));
        label.set_ellipsize(pango::EllipsizeMode::End);
        let button = Button::builder().child(&label).hexpand(true).build();
        button.add_css_class("settings-choice");
        button.set_widget_name(&format!("{prefix}-{}", option.key));
        if option.selected {
            button.add_css_class("selected");
        }
        let select = select.clone();
        button.connect_clicked(move |_| select(&option.key));
        grid.attach(
            &button,
            (index % CHOICE_COLUMNS) as i32,
            (index / CHOICE_COLUMNS) as i32,
            1,
            1,
        );
    }
    grid
}

fn focus_named(widget: &Widget, name: &str) -> bool {
    if widget.widget_name() == name {
        return widget.grab_focus();
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if focus_named(&current, name) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

fn focus_any(widget: &Widget) -> bool {
    if widget.is_focusable() && widget.is_sensitive() {
        return widget.grab_focus();
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if focus_any(&current) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

pub fn refill(container: &gtk4::Box, children: Vec<Widget>) {
    let focused = container
        .root()
        .and_then(|root| root.focus())
        .filter(|widget| widget.is_ancestor(container))
        .map(|widget| widget.widget_name());
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
    for child in children {
        container.append(&child);
    }
    if let Some(name) = focused
        && !focus_named(container.upcast_ref(), &name)
    {
        focus_any(container.upcast_ref());
    }
}
