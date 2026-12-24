use crate::context::{Context, Topic};
use crate::dialog::{Question, confirm};
use crate::glyph::Glyph;
use crate::overlay::Placement;
use crate::widgets::{Row, column, label, row, small_glyph};
use crate::{navigation, theme, tiles};
use gtk4::glib::BoxedAnyObject;
use gtk4::prelude::*;
use gtk4::{GestureClick, GridView, Widget};
use onerice_core::config::TileSize;
use onerice_core::library::{LibraryEntry, Source};
use onerice_core::service::Command;
use std::rc::Rc;

const MENU_PANEL: &str = "menu";
const NAME_PREFIXES: [&str; 3] = ["tile:", "recent:", "result:"];

pub fn source_name(source: Source) -> &'static str {
    match source {
        Source::Desktop => "Installed",
        Source::Steam => "Steam",
        Source::Lutris => "Lutris",
        Source::Heroic => "Heroic",
        Source::Flatpak => "Flatpak",
    }
}

fn size_name(size: TileSize) -> &'static str {
    match size {
        TileSize::Small => "Small tile",
        TileSize::Wide => "Wide tile",
        TileSize::Large => "Large tile",
    }
}

fn entry_in_grid(grid: &GridView) -> Option<String> {
    let item = grid
        .model()?
        .item(navigation::selected_position(grid))?
        .downcast::<BoxedAnyObject>()
        .ok()?;
    let entry = item.try_borrow::<LibraryEntry>().ok()?;
    Some(entry.id.clone())
}

pub fn open_for_focus(context: &Rc<Context>, root: &Widget) -> bool {
    let Some(focus) = navigation::current_focus(root) else {
        return false;
    };
    let id = match navigation::focused_grid(root) {
        Some(grid) => entry_in_grid(&grid),
        None => {
            let name = focus.widget_name();
            NAME_PREFIXES
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix))
                .map(str::to_owned)
        }
    };
    id.is_some_and(|id| open(context, &id, &focus))
}

pub fn attach(
    widget: &impl IsA<Widget>,
    context: &Rc<Context>,
    id: impl Fn() -> Option<String> + 'static,
) {
    let click = GestureClick::new();
    click.set_button(gtk4::gdk::BUTTON_SECONDARY);
    let context = Rc::downgrade(context);
    click.connect_pressed(move |gesture, _, _, _| {
        if let (Some(context), Some(id), Some(anchor)) = (context.upgrade(), id(), gesture.widget())
        {
            gesture.set_state(gtk4::EventSequenceState::Claimed);
            open(&context, &id, &anchor);
        }
    });
    widget.add_controller(click);
}

fn placement(anchor: &Widget, rows: i32) -> Placement {
    let Some(root) = anchor.root().and_upcast::<Widget>() else {
        return Placement::Center;
    };
    let Some(bounds) = anchor.compute_bounds(&root) else {
        return Placement::Center;
    };
    let height = (rows + 1) * theme::MENU_ROW_HEIGHT + theme::SPACE_LARGE;
    let furthest_x = (root.width() - theme::MENU_WIDTH - theme::SPACE_LARGE).max(0);
    let furthest_y = (root.height() - height - theme::SPACE_LARGE).max(0);
    Placement::At {
        x: (bounds.x() as i32 + bounds.width() as i32 / 2).clamp(0, furthest_x),
        y: (bounds.y() as i32 + bounds.height() as i32 / 2).clamp(0, furthest_y),
    }
}

fn ask_uninstall(context: &Rc<Context>, entry: &LibraryEntry) {
    let commands = context.clone();
    let id = entry.id.clone();
    confirm(
        context,
        Question {
            title: &format!("Uninstall {}?", entry.name),
            explanation: "It is removed from this computer. Saved data may be removed with it.",
            evidence: None,
            accept: "Uninstall",
            destructive: true,
        },
        move || commands.send(Command::UninstallEntry(id.clone())),
    );
}

pub fn open(context: &Rc<Context>, id: &str, anchor: &Widget) -> bool {
    let Some(entry) = context.entry(id) else {
        return false;
    };
    let hidden = context.is_hidden(id);
    let size = context
        .state
        .borrow()
        .tiles
        .iter()
        .find(|tile| tile.id == id)
        .map(|tile| tile.size);

    type Choice = (
        &'static str,
        Option<Glyph>,
        Box<dyn Fn(&Rc<Context>, &LibraryEntry)>,
    );
    let mut choices: Vec<Choice> = vec![(
        "Launch",
        Some(Glyph::Forward),
        Box::new(|context, entry| context.launch(&entry.id)),
    )];
    choices.push((
        if size.is_some() {
            "Unpin from Home"
        } else {
            "Pin to Home"
        },
        None,
        Box::new(|context, entry| {
            context.update_layout(|state| tiles::toggle_pin(state, &entry.id));
        }),
    ));
    if let Some(current) = size {
        if !hidden {
            choices.push((
                "Move",
                None,
                Box::new(|context, entry| {
                    context.moving.replace(Some(entry.id.clone()));
                    context.publish(Topic::Moving);
                }),
            ));
        }
        for size in [TileSize::Small, TileSize::Wide, TileSize::Large] {
            choices.push((
                size_name(size),
                (size == current).then_some(Glyph::Check),
                Box::new(move |context, entry| {
                    context.update_layout(|state| tiles::resize(state, &entry.id, size));
                }),
            ));
        }
    }
    choices.push((
        if hidden { "Show again" } else { "Hide" },
        None,
        Box::new(move |context, entry| {
            context.update_layout(|state| {
                state.hidden.retain(|other| *other != entry.id);
                if !hidden {
                    state.hidden.push(entry.id.clone());
                }
            });
        }),
    ));
    if entry.removable {
        choices.push(("Uninstall", None, Box::new(ask_uninstall)));
    }

    let panel = column(0);
    panel.set_size_request(theme::MENU_WIDTH, -1);
    let heading = label(&entry.name, &["muted", "small"]);
    heading.set_max_width_chars(28);
    heading.set_margin_start(theme::SPACE_MEDIUM);
    heading.set_margin_top(theme::SPACE_SMALL);
    heading.set_margin_bottom(theme::SPACE_SMALL);
    panel.append(&heading);
    let rows = i32::try_from(choices.len()).unwrap_or(0);
    for (title, glyph, choose) in choices {
        let context = Rc::downgrade(context);
        let entry = entry.clone();
        let content = Row {
            glyph: None,
            title,
            subtitle: None,
            trailing: glyph.map(small_glyph),
        };
        panel.append(&row(title, content, move || {
            if let Some(context) = context.upgrade() {
                context.overlay.close(MENU_PANEL);
                choose(&context, &entry);
            }
        }));
    }
    context
        .overlay
        .open(MENU_PANEL, &panel, placement(anchor, rows));
    true
}
