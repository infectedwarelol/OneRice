use gtk4::prelude::*;
use gtk4::{
    EventSequenceState, GestureClick, GridView, ListItem, ListScrollFlags, Scale, ScrolledWindow,
    Text, Widget, Window,
};
use onerice_core::focus::{Bounds, Direction, nearest};

const SCALE_STEP: f64 = 5.0;
const SCROLL_STEP: f64 = 120.0;

fn is_candidate(widget: &Widget) -> bool {
    match widget.downcast_ref::<GridView>() {
        Some(grid) => item_count(grid) > 0,
        None => widget.is_focusable(),
    }
}

fn collect(widget: &Widget, focusable: &mut Vec<Widget>) {
    if !widget.get_visible() || !widget.is_child_visible() || !widget.is_sensitive() {
        return;
    }
    if is_candidate(widget) {
        focusable.push(widget.clone());
        return;
    }
    if widget.is::<GridView>() {
        return;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        collect(&current, focusable);
        child = current.next_sibling();
    }
}

fn focusable_within(root: &Widget) -> Vec<Widget> {
    let mut focusable = Vec::new();
    collect(root, &mut focusable);
    focusable
}

fn bounds_in(widget: &Widget, root: &Widget) -> Option<Bounds> {
    widget.compute_bounds(root).map(|bounds| Bounds {
        x: bounds.x(),
        y: bounds.y(),
        width: bounds.width(),
        height: bounds.height(),
    })
}

fn item_count(grid: &GridView) -> u32 {
    grid.model().map_or(0, |model| model.n_items())
}

pub fn selected_position(grid: &GridView) -> u32 {
    grid.model()
        .and_downcast::<gtk4::SingleSelection>()
        .map(|selection| selection.selected())
        .filter(|position| *position < item_count(grid))
        .unwrap_or(0)
}

pub fn focus_item(grid: &GridView, position: u32) -> bool {
    if position >= item_count(grid) {
        return false;
    }
    grid.scroll_to(
        position,
        ListScrollFlags::FOCUS | ListScrollFlags::SELECT,
        None,
    );
    grid.grab_focus()
}

pub fn activate_on_click(cell: &impl IsA<Widget>, item: &ListItem) {
    let click = GestureClick::new();
    click.set_button(gtk4::gdk::BUTTON_PRIMARY);
    click.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(EventSequenceState::Claimed);
    });
    let item = item.downgrade();
    click.connect_released(move |gesture, presses, x, y| {
        let (Some(cell), Some(item)) = (gesture.widget(), item.upgrade()) else {
            return;
        };
        let grid = cell
            .ancestor(GridView::static_type())
            .and_downcast::<GridView>();
        if let Some(grid) = grid
            && presses == 1
            && cell.contains(x, y)
        {
            focus_item(&grid, item.position());
            grid.emit_by_name::<()>("activate", &[&item.position()]);
        }
    });
    cell.add_controller(click);
}

pub fn select_item(grid: &GridView, position: u32) {
    if let Some(selection) = grid.model().and_downcast::<gtk4::SingleSelection>() {
        selection.set_selected(position);
    }
}

pub fn grab(widget: &Widget) -> bool {
    match widget.downcast_ref::<GridView>() {
        Some(grid) => focus_item(grid, selected_position(grid)),
        None => widget.grab_focus(),
    }
}

pub fn focus_named(root: &Widget, name: &str) -> bool {
    focusable_within(root)
        .iter()
        .find(|widget| widget.widget_name() == name)
        .is_some_and(grab)
}

pub fn activate(root: &Widget) -> bool {
    if let Some(button) = current_focus(root).and_downcast::<gtk4::Button>() {
        button.emit_clicked();
        return true;
    }
    if let Some(grid) = focused_grid(root) {
        grid.emit_by_name::<()>("activate", &[&selected_position(&grid)]);
        return true;
    }
    current_focus(root).is_some_and(|widget| widget.activate())
}

pub fn focus_first(root: &Widget) -> bool {
    focusable_within(root).iter().any(grab)
}

pub fn current_focus(root: &Widget) -> Option<Widget> {
    root.root()
        .and_downcast::<Window>()
        .and_then(|window| gtk4::prelude::GtkWindowExt::focus(&window))
        .filter(|focus| focus == root || focus.is_ancestor(root))
}

pub fn focused_grid(root: &Widget) -> Option<GridView> {
    current_focus(root)?
        .ancestor(GridView::static_type())
        .and_downcast()
}

fn grid_step(position: u32, count: u32, columns: u32, direction: Direction) -> Option<u32> {
    let columns = columns.max(1);
    let column = position % columns;
    match direction {
        Direction::Left => (column > 0).then(|| position - 1),
        Direction::Right => (column + 1 < columns && position + 1 < count).then_some(position + 1),
        Direction::Up => position.checked_sub(columns),
        Direction::Down => {
            let last = count.checked_sub(1)?;
            (position / columns < last / columns).then(|| (position + columns).min(last))
        }
    }
}

fn scroll_script(window: &ScrolledWindow, direction: Direction) -> bool {
    let step = match direction {
        Direction::Up => -SCROLL_STEP,
        Direction::Down => SCROLL_STEP,
        Direction::Left | Direction::Right => return false,
    };
    let adjustment = window.vadjustment();
    let target = (adjustment.value() + step).clamp(
        adjustment.lower(),
        (adjustment.upper() - adjustment.page_size()).max(adjustment.lower()),
    );
    let moved = (target - adjustment.value()).abs() > f64::EPSILON;
    adjustment.set_value(target);
    moved
}

fn adjust_scale(scale: &Scale, direction: Direction) -> bool {
    let step = match direction {
        Direction::Left => -SCALE_STEP,
        Direction::Right => SCALE_STEP,
        Direction::Up | Direction::Down => return false,
    };
    scale.set_value(scale.value() + step);
    true
}

pub fn move_focus(root: &Widget, direction: Direction) -> bool {
    let Some(current) = current_focus(root) else {
        return focus_first(root);
    };
    if let Some(scale) = current.downcast_ref::<Scale>()
        && adjust_scale(scale, direction)
    {
        return true;
    }
    if let Some(script) = current.downcast_ref::<ScrolledWindow>()
        && scroll_script(script, direction)
    {
        return true;
    }
    let grid = focused_grid(root);
    if let Some(grid) = &grid
        && let Some(target) = grid_step(
            selected_position(grid),
            item_count(grid),
            grid.max_columns(),
            direction,
        )
    {
        return focus_item(grid, target);
    }
    let Some(origin) = bounds_in(&current, root) else {
        return focus_first(root);
    };
    let (widgets, bounds): (Vec<_>, Vec<_>) = focusable_within(root)
        .into_iter()
        .filter(|widget| *widget != current && !current.is_ancestor(widget))
        .filter_map(|widget| bounds_in(&widget, root).map(|bounds| (widget, bounds)))
        .unzip();
    nearest(origin, &bounds, direction).is_some_and(|index| grab(&widgets[index]))
}

pub fn cycle_focus(root: &Widget, backwards: bool) -> bool {
    let candidates = focusable_within(root);
    if candidates.is_empty() {
        return false;
    }
    let current = current_focus(root).and_then(|focus| {
        candidates
            .iter()
            .position(|widget| *widget == focus || focus.is_ancestor(widget))
    });
    let count = candidates.len();
    let target = match (current, backwards) {
        (Some(index), false) => (index + 1) % count,
        (Some(index), true) => (index + count - 1) % count,
        (None, _) => 0,
    };
    grab(&candidates[target])
}

pub fn text_keeps_key(root: &Widget, direction: Direction) -> bool {
    let Some(text) = current_focus(root).and_downcast::<Text>() else {
        return false;
    };
    if text.selection_bounds().is_some() {
        return matches!(direction, Direction::Left | Direction::Right);
    }
    match direction {
        Direction::Left => text.position() > 0,
        Direction::Right => text.position() < i32::from(text.text_length()),
        Direction::Up | Direction::Down => false,
    }
}

pub fn text_is_focused(root: &Widget) -> bool {
    current_focus(root).is_some_and(|focus| focus.is::<Text>())
}

pub fn rebuild_keeping_focus(container: &impl IsA<Widget>, rebuild: impl FnOnce()) {
    let container = container.upcast_ref::<Widget>();
    let focus = current_focus(container);
    let name = focus.as_ref().map(|focus| focus.widget_name());
    let index = focus.as_ref().and_then(|focus| {
        focusable_within(container)
            .iter()
            .position(|widget| widget == focus)
    });
    rebuild();
    let Some(index) = index else {
        if focus.is_some() {
            focus_first(container);
        }
        return;
    };
    let candidates = focusable_within(container);
    let restored = candidates
        .iter()
        .find(|widget| {
            name.as_ref()
                .is_some_and(|name| widget.widget_name() == *name)
        })
        .or_else(|| candidates.get(index.min(candidates.len().saturating_sub(1))));
    if let Some(widget) = restored {
        grab(widget);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_moves_inside_and_leaves_at_edges() {
        assert_eq!(grid_step(0, 10, 4, Direction::Right), Some(1));
        assert_eq!(grid_step(3, 10, 4, Direction::Right), None);
        assert_eq!(grid_step(9, 10, 4, Direction::Right), None);
        assert_eq!(grid_step(4, 10, 4, Direction::Left), None);
        assert_eq!(grid_step(2, 10, 4, Direction::Up), None);
        assert_eq!(grid_step(6, 10, 4, Direction::Up), Some(2));
        assert_eq!(grid_step(7, 10, 4, Direction::Down), Some(9));
        assert_eq!(grid_step(9, 10, 4, Direction::Down), None);
        assert_eq!(grid_step(0, 0, 4, Direction::Down), None);
    }
}
