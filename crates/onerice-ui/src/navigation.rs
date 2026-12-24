use gtk4::prelude::*;
use gtk4::{Widget, Window};
use onerice_core::focus::{Bounds, Direction, nearest};

fn collect(widget: &Widget, focusable: &mut Vec<Widget>) {
    if !widget.is_mapped() || !widget.is_sensitive() {
        return;
    }
    if widget.is_focusable() {
        focusable.push(widget.clone());
        return;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        collect(&current, focusable);
        child = current.next_sibling();
    }
}

fn bounds_in(widget: &Widget, root: &Widget) -> Option<Bounds> {
    widget.compute_bounds(root).map(|bounds| Bounds {
        x: bounds.x(),
        y: bounds.y(),
        width: bounds.width(),
        height: bounds.height(),
    })
}

pub fn focus_first(container: &Widget) -> bool {
    let mut focusable = Vec::new();
    collect(container, &mut focusable);
    focusable.first().is_some_and(Widget::grab_focus)
}

pub fn move_focus(window: &Window, direction: Direction) -> bool {
    let Some(root) = window.child() else {
        return false;
    };
    let Some(current) = gtk4::prelude::GtkWindowExt::focus(window) else {
        return focus_first(&root);
    };
    let Some(origin) = bounds_in(&current, &root) else {
        return focus_first(&root);
    };
    let mut focusable = Vec::new();
    collect(&root, &mut focusable);
    let (widgets, bounds): (Vec<_>, Vec<_>) = focusable
        .into_iter()
        .filter(|widget| *widget != current && !current.is_ancestor(widget))
        .filter_map(|widget| bounds_in(&widget, &root).map(|bounds| (widget, bounds)))
        .unzip();
    nearest(origin, &bounds, direction).is_some_and(|index| widgets[index].grab_focus())
}
