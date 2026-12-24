use crate::navigation;
use gtk4::prelude::*;
use gtk4::{ApplicationWindow, EventControllerKey, PropagationPhase, Widget, gdk, glib};
use onerice_core::focus::{Action, Direction};

fn direction_of(key: gdk::Key) -> Option<Direction> {
    match key {
        gdk::Key::Up | gdk::Key::KP_Up => Some(Direction::Up),
        gdk::Key::Down | gdk::Key::KP_Down => Some(Direction::Down),
        gdk::Key::Left | gdk::Key::KP_Left => Some(Direction::Left),
        gdk::Key::Right | gdk::Key::KP_Right => Some(Direction::Right),
        _ => None,
    }
}

fn action_of(key: gdk::Key, modifiers: gdk::ModifierType, typing: bool) -> Option<Action> {
    let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
    match key {
        gdk::Key::Escape => Some(Action::Back),
        gdk::Key::BackSpace if !typing => Some(Action::Back),
        gdk::Key::Page_Up => Some(Action::PreviousPage),
        gdk::Key::Page_Down => Some(Action::NextPage),
        gdk::Key::Menu => Some(Action::Menu),
        gdk::Key::F10 if shift => Some(Action::Menu),
        gdk::Key::F1 => Some(Action::Overlay),
        gdk::Key::f if control => Some(Action::Search),
        gdk::Key::slash if !typing => Some(Action::Search),
        _ => None,
    }
}

pub fn connect(
    window: &ApplicationWindow,
    root: impl Fn() -> Option<Widget> + 'static,
    moving: impl Fn() -> bool + 'static,
    handle: impl Fn(Action) -> bool + 'static,
) {
    let keys = EventControllerKey::new();
    keys.set_propagation_phase(PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let Some(root) = root() else {
            return glib::Propagation::Proceed;
        };
        if matches!(key, gdk::Key::Tab | gdk::Key::ISO_Left_Tab) {
            let backwards =
                key == gdk::Key::ISO_Left_Tab || modifiers.contains(gdk::ModifierType::SHIFT_MASK);
            navigation::cycle_focus(&root, backwards);
            return glib::Propagation::Stop;
        }
        if let Some(direction) = direction_of(key) {
            let editing = modifiers
                .intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK);
            let typing = navigation::text_is_focused(&root);
            if typing && (editing || navigation::text_keeps_key(&root, direction)) {
                return glib::Propagation::Proceed;
            }
            handle(Action::Move(direction));
            return glib::Propagation::Stop;
        }
        if moving() && matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space) {
            handle(Action::Activate);
            return glib::Propagation::Stop;
        }
        let typing = navigation::text_is_focused(&root);
        match action_of(key, modifiers, typing) {
            Some(action) if handle(action) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        }
    });
    window.add_controller(keys);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_keeps_backspace_and_slash() {
        let none = gdk::ModifierType::empty();
        assert_eq!(action_of(gdk::Key::BackSpace, none, true), None);
        assert_eq!(action_of(gdk::Key::slash, none, true), None);
        assert_eq!(
            action_of(gdk::Key::BackSpace, none, false),
            Some(Action::Back)
        );
        assert_eq!(action_of(gdk::Key::Escape, none, true), Some(Action::Back));
    }
}
