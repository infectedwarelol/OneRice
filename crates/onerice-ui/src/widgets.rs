use crate::canvas::Canvas;
use crate::glyph::Glyph;
use crate::theme;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, Label, Orientation, PolicyType, ScrolledWindow, Widget, accessible, gdk, pango,
};
use onerice_core::service::Availability;

pub fn label(text: &str, classes: &[&str]) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_ellipsize(pango::EllipsizeMode::End);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

pub fn paragraph(text: &str, classes: &[&str]) -> Label {
    let label = label(text, classes);
    label.set_ellipsize(pango::EllipsizeMode::None);
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label
}

pub fn column(spacing: i32) -> gtk4::Box {
    gtk4::Box::new(Orientation::Vertical, spacing)
}

pub fn line(spacing: i32) -> gtk4::Box {
    gtk4::Box::new(Orientation::Horizontal, spacing)
}

pub fn clear(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn scroller(content: &impl IsA<Widget>) -> ScrolledWindow {
    ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .focusable(false)
        .vexpand(true)
        .child(content)
        .build()
}

pub fn fitting_height(wanted: i32) -> i32 {
    gdk::Display::default()
        .into_iter()
        .flat_map(|display| {
            display
                .monitors()
                .iter::<gdk::Monitor>()
                .filter_map(Result::ok)
                .map(|monitor| monitor.geometry().height() - theme::DIALOG_CHROME)
                .collect::<Vec<_>>()
        })
        .min()
        .map_or(wanted, |available| {
            wanted.min(available.max(theme::THUMBNAIL))
        })
}

pub fn name_control(widget: &impl IsA<gtk4::Accessible>, name: &str) {
    widget.update_property(&[accessible::Property::Label(name)]);
}

pub fn button(text: &str, classes: &[&str], clicked: impl Fn() + 'static) -> Button {
    let button = Button::with_label(text);
    for class in classes {
        button.add_css_class(class);
    }
    button.set_widget_name(text);
    button.connect_clicked(move |_| clicked());
    button
}

pub fn glyph_button(glyph: Glyph, name: &str, clicked: impl Fn() + 'static) -> Button {
    let button = Button::builder()
        .child(&glyph.widget(theme::GLYPH_MEDIUM))
        .tooltip_text(name)
        .build();
    button.set_widget_name(name);
    name_control(&button, name);
    button.connect_clicked(move |_| clicked());
    button
}

pub struct Row<'a> {
    pub glyph: Option<Glyph>,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub trailing: Option<Widget>,
}

pub fn row(key: &str, content: Row<'_>, clicked: impl Fn() + 'static) -> Button {
    let layout = line(theme::SPACE_MEDIUM);
    if let Some(glyph) = content.glyph {
        layout.append(&glyph.widget(theme::GLYPH_MEDIUM));
    }
    let text = column(0);
    text.set_hexpand(true);
    text.set_valign(Align::Center);
    text.append(&label(content.title, &[]));
    if let Some(subtitle) = content.subtitle.filter(|subtitle| !subtitle.is_empty()) {
        text.append(&label(subtitle, &["muted", "small"]));
    }
    layout.append(&text);
    if let Some(trailing) = content.trailing {
        layout.append(&trailing);
    }
    let button = Button::builder().child(&layout).build();
    button.add_css_class("row");
    button.set_widget_name(key);
    name_control(&button, content.title);
    button.connect_clicked(move |_| clicked());
    button
}

pub fn small_glyph(glyph: Glyph) -> Widget {
    glyph.widget(theme::GLYPH_SMALL).upcast()
}

pub fn activity() -> gtk4::Box {
    let bars = line(theme::SPACE_TINY);
    bars.add_css_class("activity");
    bars.set_valign(Align::Center);
    for (class, height) in [("first", 8), ("second", 14), ("third", 20)] {
        let bar = gtk4::Box::new(Orientation::Vertical, 0);
        bar.add_css_class(class);
        bar.set_size_request(8, height);
        bar.set_valign(Align::End);
        bars.append(&bar);
    }
    bars
}

pub fn waiting(text: &str) -> gtk4::Box {
    let layout = line(theme::SPACE_MEDIUM);
    layout.add_css_class("notice");
    layout.append(&activity());
    layout.append(&paragraph(text, &["muted"]));
    layout
}

pub fn notice(glyph: Glyph, text: &str) -> gtk4::Box {
    let layout = line(theme::SPACE_MEDIUM);
    layout.add_css_class("notice");
    layout.append(&glyph.widget(theme::GLYPH_MEDIUM));
    let text = paragraph(text, &["muted"]);
    text.set_hexpand(true);
    layout.append(&text);
    layout
}

pub fn ready_or_explain<'a, T>(
    container: &gtk4::Box,
    availability: &'a Availability<T>,
    pending: &str,
    glyph: Glyph,
) -> Option<&'a T> {
    match availability {
        Availability::Ready(value) => return Some(value),
        Availability::Pending => container.append(&waiting(pending)),
        Availability::Unavailable(reason) => container.append(&notice(glyph, reason)),
    }
    None
}

pub fn panel_header(title: &str) -> Label {
    let title = label(title, &["panel-title"]);
    title.set_margin_bottom(theme::SPACE_SMALL);
    title
}

pub fn framed(child: &Canvas, width: i32, height: i32) -> gtk4::Box {
    let frame = column(0);
    frame.set_size_request(width, height);
    child.set_hexpand(true);
    child.set_vexpand(true);
    frame.append(child);
    frame
}
