use crate::context::{Context, Topic};
use crate::glyph::Glyph;
use crate::overlay::Placement;
use crate::widgets::{
    button, clear, column, glyph_button, label, line, notice, panel_header, paragraph, scroller,
};
use crate::{navigation, theme};
use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow, glib, pango};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use onerice_core::service::{Availability, Command, Notification};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub const NOTIFICATIONS_PANEL: &str = "notifications";
const VISIBLE_TOASTS: usize = 3;
const HISTORY_LIMIT: usize = 100;

pub fn remember(history: &mut Vec<Notification>, notification: Notification) {
    history.retain(|other| other.id != notification.id);
    history.insert(0, notification);
    history.truncate(HISTORY_LIMIT);
}

fn shows_toast(notification: &Notification, do_not_disturb: bool) -> bool {
    notification.critical || !do_not_disturb
}

fn toast_duration(notification: &Notification) -> Option<Duration> {
    match (notification.critical, notification.timeout_ms) {
        (true, _) | (_, Some(0)) => None,
        (false, timeout) => Some(Duration::from_millis(u64::from(
            timeout.unwrap_or(theme::TOAST_DEFAULT_MS),
        ))),
    }
}

fn received_time(received_at: u64) -> String {
    i64::try_from(received_at)
        .ok()
        .and_then(|seconds| glib::DateTime::from_unix_local(seconds).ok())
        .and_then(|time| time.format("%H:%M").ok())
        .map(|text| text.to_string())
        .unwrap_or_default()
}

pub fn forget(context: &Context, id: u32) {
    context
        .notifications
        .borrow_mut()
        .retain(|notification| notification.id != id);
    context.publish(Topic::Closed(id));
    context.publish(Topic::Notifications);
}

fn dismiss(context: &Context, id: u32) {
    context.send(Command::DismissNotification(id));
    forget(context, id);
}

fn message(context: &Rc<Context>, notification: &Notification, lines: i32) -> gtk4::Box {
    let layout = column(theme::SPACE_SMALL);
    let id = notification.id;
    let heading = line(theme::SPACE_SMALL);
    let application = label(&notification.application, &["muted", "small"]);
    application.set_hexpand(true);
    heading.append(&application);
    heading.append(&label(
        &received_time(notification.received_at),
        &["muted", "small"],
    ));
    let owner = Rc::downgrade(context);
    let close = glyph_button(Glyph::Close, "Dismiss", move || {
        if let Some(context) = owner.upgrade() {
            dismiss(&context, id);
        }
    });
    close.set_widget_name(&format!("dismiss:{id}"));
    heading.append(&close);
    layout.append(&heading);
    layout.append(&paragraph(&notification.summary, &[]));
    if !notification.body.is_empty() {
        let body = paragraph(&notification.body, &["muted", "small"]);
        body.set_lines(lines);
        body.set_ellipsize(pango::EllipsizeMode::End);
        layout.append(&body);
    }
    if !notification.actions.is_empty() {
        let actions = gtk4::FlowBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .column_spacing(theme::SPACE_SMALL as u32)
            .row_spacing(theme::SPACE_SMALL as u32)
            .max_children_per_line(3)
            .build();
        for action in &notification.actions {
            let owner = Rc::downgrade(context);
            let key = action.key.clone();
            let choice = button(&action.label, &[], move || {
                if let Some(context) = owner.upgrade() {
                    context.overlay.close(NOTIFICATIONS_PANEL);
                    context.send(Command::InvokeNotification {
                        id,
                        key: key.clone(),
                    });
                    forget(&context, id);
                }
            });
            choice.set_widget_name(&format!("action:{id}:{}", action.key));
            let slot = gtk4::FlowBoxChild::new();
            slot.set_focusable(false);
            slot.set_child(Some(&choice));
            actions.append(&slot);
        }
        layout.append(&actions);
    }
    layout
}

struct Toast {
    id: Option<u32>,
    widget: gtk4::Box,
}

pub struct Toasts {
    window: ApplicationWindow,
    stack: gtk4::Box,
    shown: RefCell<Vec<Toast>>,
    context: Rc<Context>,
}

impl Toasts {
    pub fn new(application: &Application, context: &Rc<Context>) -> Rc<Self> {
        let window = ApplicationWindow::new(application);
        window.set_title(Some("OneRice notifications"));
        window.add_css_class("onerice");
        window.add_css_class("toasts");
        window.set_resizable(false);
        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("onerice-notifications"));
            window.set_layer(Layer::Overlay);
            window.set_keyboard_mode(KeyboardMode::None);
            for edge in [Edge::Top, Edge::Right] {
                window.set_anchor(edge, true);
                window.set_margin(edge, theme::SPACE_LARGE);
            }
        } else {
            window.set_decorated(false);
        }
        let stack = column(theme::SPACE_MEDIUM);
        window.set_child(Some(&stack));
        let toasts = Rc::new(Self {
            window,
            stack,
            shown: RefCell::default(),
            context: context.clone(),
        });
        let owner = Rc::downgrade(&toasts);
        context.subscribe(move |topic| {
            let Some(toasts) = owner.upgrade() else {
                return;
            };
            match topic {
                Topic::Received(notification) => toasts.receive(notification),
                Topic::Closed(id) => toasts.remove(|toast| toast.id == Some(*id)),
                Topic::Notice(text) => toasts.show_text(text),
                _ => {}
            }
        });
        toasts
    }

    fn receive(self: &Rc<Self>, notification: &Notification) {
        let id = notification.id;
        self.remove(|toast| toast.id == Some(id));
        let quiet = self.context.state.borrow().do_not_disturb;
        if !shows_toast(notification, quiet) || self.context.overlay.contains(NOTIFICATIONS_PANEL) {
            return;
        }
        let content = message(&self.context, notification, 3);
        if notification.critical {
            content.add_css_class("critical");
        }
        self.show(Some(id), content, toast_duration(notification));
    }

    fn show_text(self: &Rc<Self>, text: &str) {
        let content = line(theme::SPACE_MEDIUM);
        let text = paragraph(text, &[]);
        text.set_hexpand(true);
        content.append(&text);
        self.show(
            None,
            content,
            Some(Duration::from_millis(u64::from(theme::TOAST_DEFAULT_MS))),
        );
    }

    fn show(self: &Rc<Self>, id: Option<u32>, widget: gtk4::Box, duration: Option<Duration>) {
        widget.add_css_class("toast");
        widget.set_can_focus(false);
        widget.set_size_request(theme::TOAST_WIDTH, -1);
        limit_width(&widget);
        self.stack.prepend(&widget);
        self.shown.borrow_mut().insert(
            0,
            Toast {
                id,
                widget: widget.clone(),
            },
        );
        while self.shown.borrow().len() > VISIBLE_TOASTS {
            if let Some(oldest) = self.shown.borrow_mut().pop() {
                self.stack.remove(&oldest.widget);
            }
        }
        self.window.set_default_size(-1, -1);
        self.window.set_visible(true);
        if let Some(duration) = duration {
            let owner = Rc::downgrade(self);
            glib::timeout_add_local_once(duration, move || {
                if let Some(toasts) = owner.upgrade() {
                    toasts.remove(|toast| toast.widget == widget);
                }
            });
        }
    }

    fn remove(&self, matches: impl Fn(&Toast) -> bool) {
        let removed: Vec<Toast> = self
            .shown
            .borrow_mut()
            .extract_if(.., |toast| matches(toast))
            .collect();
        for toast in &removed {
            self.stack.remove(&toast.widget);
        }
        if self.shown.borrow().is_empty() {
            self.window.set_visible(false);
        } else if !removed.is_empty() {
            self.window.set_default_size(-1, -1);
        }
    }
}

fn limit_width(widget: &gtk4::Box) {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(text) = current.downcast_ref::<gtk4::Label>() {
            text.set_max_width_chars(38);
        }
        child = current.next_sibling();
    }
}

pub struct NotificationsPanel {
    context: Rc<Context>,
    panel: gtk4::Box,
    list: gtk4::Box,
    controls: gtk4::Box,
    stale: Cell<bool>,
}

impl NotificationsPanel {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let panel = column(theme::SPACE_MEDIUM);
        panel.set_size_request(theme::SIDE_PANEL_WIDTH, -1);
        panel.append(&panel_header("Notifications"));
        let controls = line(theme::SPACE_SMALL);
        panel.append(&controls);
        let list = column(theme::SPACE_MEDIUM);
        panel.append(&scroller(&list));
        let history = Rc::new(Self {
            context: context.clone(),
            panel,
            list,
            controls,
            stale: Cell::new(true),
        });
        let owner = Rc::downgrade(&history);
        context.subscribe(move |topic| {
            if let (Topic::Notifications | Topic::DoNotDisturb, Some(history)) =
                (topic, owner.upgrade())
            {
                history.stale.set(true);
                if history.context.overlay.contains(NOTIFICATIONS_PANEL) {
                    history.refresh();
                }
            }
        });
        history
    }

    pub fn open(&self) {
        self.refresh();
        self.context
            .overlay
            .open(NOTIFICATIONS_PANEL, &self.panel, Placement::Side);
    }

    fn refresh(&self) {
        if !self.stale.replace(false) {
            return;
        }
        navigation::rebuild_keeping_focus(&self.panel, || {
            self.fill_controls();
            self.fill_list();
        });
    }

    fn fill_controls(&self) {
        clear(&self.controls);
        let quiet = self.context.state.borrow().do_not_disturb;
        let context = self.context.clone();
        let toggle = button(
            if quiet {
                "Do not disturb is on"
            } else {
                "Do not disturb is off"
            },
            &["chip"],
            move || context.toggle_do_not_disturb(),
        );
        toggle.set_widget_name("do-not-disturb");
        if quiet {
            toggle.add_css_class("selected");
        }
        self.controls.append(&toggle);
        if !self.context.notifications.borrow().is_empty() {
            let context = self.context.clone();
            self.controls.append(&button("Clear all", &[], move || {
                let ids: Vec<u32> = context
                    .notifications
                    .borrow()
                    .iter()
                    .map(|notification| notification.id)
                    .collect();
                for id in ids {
                    dismiss(&context, id);
                }
            }));
        }
    }

    fn fill_list(&self) {
        clear(&self.list);
        if let Availability::Unavailable(reason) = &*self.context.notification_server.borrow() {
            self.list.append(&notice(Glyph::BellOff, reason));
        }
        let notifications = self.context.notifications.borrow().clone();
        if notifications.is_empty() {
            self.list
                .append(&label("You have no notifications.", &["muted"]));
        }
        for notification in &notifications {
            let card = message(&self.context, notification, 8);
            card.add_css_class("card");
            self.list.append(&card);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(id: u32, critical: bool, timeout_ms: Option<u32>) -> Notification {
        Notification {
            id,
            application: "Mail".to_owned(),
            icon: String::new(),
            summary: "Summary".to_owned(),
            body: String::new(),
            critical,
            timeout_ms,
            received_at: 0,
            actions: Vec::new(),
        }
    }

    #[test]
    fn replacing_a_notification_keeps_one_copy_in_front() {
        let mut history = Vec::new();
        for id in [1, 2, 1] {
            remember(&mut history, notification(id, false, None));
        }
        let ids: Vec<u32> = history.iter().map(|notification| notification.id).collect();
        assert_eq!(ids, [1, 2]);
        for id in 0..200 {
            remember(&mut history, notification(id, false, None));
        }
        assert_eq!(history.len(), HISTORY_LIMIT);
    }

    #[test]
    fn quiet_mode_and_timeouts_respect_urgency() {
        assert!(!shows_toast(&notification(1, false, None), true));
        assert!(shows_toast(&notification(1, true, None), true));
        assert_eq!(toast_duration(&notification(1, true, Some(10))), None);
        assert_eq!(toast_duration(&notification(1, false, Some(0))), None);
        assert_eq!(
            toast_duration(&notification(1, false, Some(10))),
            Some(Duration::from_millis(10))
        );
    }
}
