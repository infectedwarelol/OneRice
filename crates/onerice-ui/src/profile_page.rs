use crate::context::{Context, Topic};
use crate::glyph::Glyph;
use crate::picker::choose_image;
use crate::widgets::{button, clear, column, label, line, name_control, notice, scroller, waiting};
use crate::{artwork, navigation, theme};
use gtk4::prelude::*;
use gtk4::{Align, Entry, Widget};
use onerice_core::service::{Availability, Network};
use std::rc::Rc;

pub fn connectivity(network: &Availability<Network>) -> (Glyph, String) {
    match network {
        Availability::Pending => (Glyph::Wifi, "Checking the network".to_owned()),
        Availability::Unavailable(reason) => (Glyph::WifiOff, reason.clone()),
        Availability::Ready(network) => match (&network.connection, network.online) {
            (Some(name), true) => (Glyph::Wifi, format!("Online, {name}")),
            (None, true) => (Glyph::Wifi, "Online".to_owned()),
            (Some(name), false) => (Glyph::WifiOff, format!("{name}, no internet access")),
            (None, false) => (Glyph::WifiOff, "Offline".to_owned()),
        },
    }
}

fn field(title: &str, entry: &Entry) -> gtk4::Box {
    let layout = column(theme::SPACE_SMALL);
    layout.append(&label(title, &["muted"]));
    entry.set_width_request(theme::FIELD_WIDTH);
    entry.set_halign(Align::Start);
    name_control(entry, title);
    layout.append(entry);
    layout
}

fn fill_avatar(container: &gtk4::Box, context: &Rc<Context>) {
    clear(container);
    let avatar = context.config.borrow().profile.avatar.clone();
    container.append(&artwork::avatar(avatar.as_deref(), theme::AVATAR_LARGE));
    let actions = column(theme::SPACE_SMALL);
    actions.set_valign(Align::End);
    let source = context.clone();
    actions.append(&button("Change picture", &[], move || {
        let target = source.clone();
        choose_image(&source, "Profile picture", move |path| {
            target.update_config(|config| config.profile.avatar = Some(path));
        });
    }));
    if avatar.is_some() {
        let source = context.clone();
        actions.append(&button("Remove picture", &[], move || {
            source.update_config(|config| config.profile.avatar = None);
        }));
    }
    container.append(&actions);
}

fn fill_connectivity(container: &gtk4::Box, context: &Context) {
    clear(container);
    let network = context.network.borrow();
    let (glyph, text) = connectivity(&network);
    if *network == Availability::Pending {
        container.append(&waiting(&text));
    } else {
        container.append(&notice(glyph, &text));
    }
}

pub fn build(context: &Rc<Context>, choose_background: impl Fn() + 'static) -> Widget {
    let content = column(theme::SPACE_LARGE);
    content.set_margin_start(theme::SPACE_SMALL);
    content.set_margin_top(theme::SPACE_SMALL);
    content.set_margin_bottom(theme::SPACE_SMALL);
    content.set_halign(Align::Start);
    let avatar = line(theme::SPACE_LARGE);
    fill_avatar(&avatar, context);
    content.append(&avatar);

    let name = Entry::builder()
        .text(context.username())
        .max_length(48)
        .build();
    let source = Rc::downgrade(context);
    name.connect_changed(move |entry| {
        if let Some(context) = source.upgrade() {
            let text = entry.text().trim().to_owned();
            context.update_config(|config| {
                config.profile.username = (!text.is_empty()).then_some(text);
            });
        }
    });
    let status = Entry::builder()
        .text(context.config.borrow().profile.status.as_str())
        .placeholder_text("What are you up to?")
        .max_length(120)
        .build();
    let source = Rc::downgrade(context);
    status.connect_changed(move |entry| {
        if let Some(context) = source.upgrade() {
            let text = entry.text().trim().to_owned();
            context.update_config(|config| config.profile.status = text);
        }
    });
    content.append(&field("Name", &name));
    content.append(&field("Status", &status));
    let connection = column(0);
    fill_connectivity(&connection, context);
    content.append(&connection);
    let background = button("Change background", &[], choose_background);
    background.set_halign(Align::Start);
    content.append(&background);

    let source = Rc::downgrade(context);
    let shown_avatar = std::cell::RefCell::new(context.config.borrow().profile.avatar.clone());
    context.subscribe(move |topic| {
        let Some(context) = source.upgrade() else {
            return;
        };
        match topic {
            Topic::Network => fill_connectivity(&connection, &context),
            Topic::Config => {
                let profile = context.config.borrow().profile.clone();
                if *shown_avatar.borrow() != profile.avatar {
                    shown_avatar.replace(profile.avatar.clone());
                    navigation::rebuild_keeping_focus(&avatar, || fill_avatar(&avatar, &context));
                }
                if status.text().trim() != profile.status {
                    status.set_text(&profile.status);
                }
                if let Some(username) = profile.username
                    && name.text().trim() != username
                {
                    name.set_text(&username);
                }
            }
            _ => {}
        }
    });
    scroller(&content).upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connectivity_reports_what_the_service_says() {
        let network = |online, connection: Option<&str>| {
            connectivity(&Availability::Ready(Network {
                online,
                connection: connection.map(str::to_owned),
                wifi: Availability::Pending,
            }))
            .1
        };
        assert_eq!(network(true, Some("Home")), "Online, Home");
        assert_eq!(network(false, Some("Home")), "Home, no internet access");
        assert_eq!(network(false, None), "Offline");
        assert_eq!(
            connectivity(&Availability::Unavailable("No NetworkManager".to_owned())).1,
            "No NetworkManager"
        );
    }
}
