use crate::context::{Context, Topic};
use crate::glyph::Glyph;
use crate::widgets::{column, label, line, name_control, notice, scroller, waiting};
use crate::{artwork, entry_menu, navigation, terrace, theme, tiles};
use gtk4::prelude::*;
use gtk4::{Align, Button, Grid, Widget};
use onerice_core::config::{PinnedTile, TileSize};
use onerice_core::focus::Direction;
use onerice_core::library::LibraryEntry;
use std::rc::Rc;

pub fn visible_tiles(context: &Context) -> Vec<(PinnedTile, LibraryEntry)> {
    let state = context.state.borrow();
    let library = context.library.borrow();
    state
        .tiles
        .iter()
        .filter(|tile| !state.hidden.contains(&tile.id))
        .filter_map(|tile| {
            let entry = library.iter().find(|entry| entry.id == tile.id)?;
            Some((tile.clone(), entry.clone()))
        })
        .collect()
}

pub fn move_tile(context: &Context, direction: Direction) {
    let Some(id) = context.moving.borrow().clone() else {
        return;
    };
    let visible: Vec<PinnedTile> = visible_tiles(context)
        .into_iter()
        .map(|(tile, _)| tile)
        .collect();
    context.update_layout(|state| {
        tiles::move_towards(state, &visible, &id, direction, theme::HOME_COLUMNS);
    });
}

pub fn finish_move(context: &Context) -> bool {
    let finished = context.moving.take().is_some();
    if finished {
        context.publish(Topic::Layout);
    }
    finished
}

fn activate_tile(context: &Context, id: &str) {
    let moving = context.moving.borrow().clone();
    match moving {
        Some(moving) => {
            context.update_layout(|state| tiles::move_onto(state, &moving, id));
            finish_move(context);
        }
        None => context.launch(id),
    }
}

fn tile_face(entry: &LibraryEntry, hero: bool, icon_size: i32) -> gtk4::Overlay {
    let face = gtk4::Overlay::new();
    match &entry.artwork {
        Some(path) => {
            let base = terrace::tile_art(&entry.id, hero);
            face.set_child(Some(&base));
            face.add_overlay(&artwork::cover(path, theme::HERO_ARTWORK));
        }
        None => {
            face.set_child(Some(&terrace::tile_art(&entry.id, hero)));
            let icon = artwork::entry_image(entry, icon_size);
            icon.set_can_target(false);
            if hero {
                icon.set_halign(Align::End);
                icon.set_margin_end(theme::SPACE_PAGE);
            } else {
                icon.set_halign(Align::Center);
            }
            icon.set_valign(Align::Center);
            icon.set_margin_bottom(theme::SPACE_LARGE);
            face.add_overlay(&icon);
        }
    }
    face
}

fn build_tile(context: &Rc<Context>, tile: &PinnedTile, entry: &LibraryEntry) -> Button {
    let hero = tile.size == TileSize::Large;
    let moving = context.moving.borrow().as_deref() == Some(tile.id.as_str());
    let icon_size = if hero {
        theme::HERO_ICON
    } else {
        theme::HOME_ICON
    };
    let face = tile_face(entry, hero, icon_size);
    let plate = column(0);
    plate.add_css_class("plate");
    plate.set_valign(Align::End);
    plate.append(&label(&entry.name, &["tile-name"]));
    if moving {
        plate.append(&label("Arrows move, Enter places", &["small"]));
    } else if hero {
        plate.append(&label(
            entry_menu::source_name(entry.source),
            &["muted", "small"],
        ));
    }
    face.add_overlay(&plate);

    let button = Button::builder().child(&face).build();
    button.add_css_class("tile");
    if hero {
        button.add_css_class("hero");
    }
    if moving {
        button.add_css_class("moving");
    }
    button.set_widget_name(&format!("tile:{}", tile.id));
    name_control(&button, &entry.name);
    connect_entry(&button, context, &tile.id, activate_tile);
    button
}

fn build_recent(context: &Rc<Context>, entry: &LibraryEntry) -> Button {
    let face = column(theme::SPACE_SMALL);
    face.set_valign(Align::Center);
    face.append(&artwork::entry_image(entry, theme::RECENT_ICON));
    let name = label(&entry.name, &["small"]);
    name.set_xalign(0.5);
    name.set_margin_start(theme::SPACE_SMALL);
    name.set_margin_end(theme::SPACE_SMALL);
    face.append(&name);
    let button = Button::builder().child(&face).build();
    button.add_css_class("tile");
    button.set_size_request(-1, theme::RECENT_HEIGHT);
    button.set_widget_name(&format!("recent:{}", entry.id));
    name_control(&button, &entry.name);
    connect_entry(&button, context, &entry.id, |context, id| {
        finish_move(context);
        context.launch(id);
    });
    button
}

fn connect_entry(
    button: &Button,
    context: &Rc<Context>,
    id: &str,
    activated: impl Fn(&Context, &str) + 'static,
) {
    let menu_id = id.to_owned();
    entry_menu::attach(button, context, move || Some(menu_id.clone()));
    let id = id.to_owned();
    let context = Rc::downgrade(context);
    button.connect_clicked(move |_| {
        if let Some(context) = context.upgrade() {
            activated(&context, &id);
        }
    });
}

fn fill(content: &gtk4::Box, context: &Rc<Context>) {
    if !context.library_loaded.get() {
        content.append(&waiting("Looking for your games and apps"));
        return;
    }
    let visible = visible_tiles(context);
    if visible.is_empty() {
        content.append(&notice(
            Glyph::Library,
            "Nothing is pinned. Open My Games & Apps, then use the menu on anything you want here.",
        ));
    } else {
        let sizes: Vec<TileSize> = visible.iter().map(|(tile, _)| tile.size).collect();
        let grid = Grid::builder()
            .column_homogeneous(true)
            .column_spacing(theme::SPACE_MEDIUM)
            .row_spacing(theme::SPACE_MEDIUM)
            .build();
        for column in 0..theme::HOME_COLUMNS {
            grid.attach(
                &gtk4::Box::new(gtk4::Orientation::Vertical, 0),
                column,
                0,
                1,
                1,
            );
        }
        for (cell, (tile, entry)) in tiles::arrange(&sizes, theme::HOME_COLUMNS)
            .into_iter()
            .zip(&visible)
        {
            let button = build_tile(context, tile, entry);
            button.set_hexpand(true);
            button.set_size_request(
                -1,
                cell.height * theme::HOME_ROW_HEIGHT + (cell.height - 1) * theme::SPACE_MEDIUM,
            );
            grid.attach(&button, cell.column, cell.row, cell.width, cell.height);
        }
        content.append(&grid);
    }

    content.append(&label("Recent", &["section-title"]));
    let recents: Vec<LibraryEntry> = context
        .state
        .borrow()
        .recents
        .iter()
        .filter(|recent| !context.is_hidden(&recent.id))
        .filter_map(|recent| context.entry(&recent.id))
        .take(theme::RECENT_SLOTS)
        .collect();
    if recents.is_empty() {
        content.append(&label("What you launch is kept here.", &["muted"]));
        return;
    }
    let row = line(theme::SPACE_MEDIUM);
    row.set_homogeneous(true);
    for entry in &recents {
        row.append(&build_recent(context, entry));
    }
    for _ in recents.len()..theme::RECENT_SLOTS {
        row.append(&gtk4::Box::new(gtk4::Orientation::Vertical, 0));
    }
    content.append(&row);
}

pub fn build(context: &Rc<Context>) -> Widget {
    let content = column(theme::SPACE_MEDIUM);
    for (set_margin, margin) in [
        (gtk4::Box::set_margin_start as fn(&gtk4::Box, i32), 8),
        (gtk4::Box::set_margin_end, 8),
        (gtk4::Box::set_margin_top, 8),
        (gtk4::Box::set_margin_bottom, 8),
    ] {
        set_margin(&content, margin);
    }
    fill(&content, context);
    let target = content.clone();
    let source = Rc::downgrade(context);
    context.subscribe(move |topic| {
        if let (Topic::Library | Topic::Layout | Topic::Moving, Some(context)) =
            (topic, source.upgrade())
        {
            navigation::rebuild_keeping_focus(&target, || {
                crate::widgets::clear(&target);
                fill(&target, &context);
            });
        }
    });
    scroller(&content).upcast()
}
