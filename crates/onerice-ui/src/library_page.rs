use crate::context::{Context, Topic};
use crate::entry_menu::{self, source_name};
use crate::glyph::Glyph;
use crate::widgets::{button, clear, column, label, line, notice, scroller, waiting};
use crate::{artwork, navigation, theme};
use gtk4::glib::{self, BoxedAnyObject};
use gtk4::prelude::*;
use gtk4::{
    Align, GridView, Image, Label, ListItem, SignalListItemFactory, SingleSelection, Widget, gio,
};
use onerice_core::library::{Kind, LibraryEntry, Source};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SOURCES: [Source; 5] = [
    Source::Steam,
    Source::Lutris,
    Source::Heroic,
    Source::Flatpak,
    Source::Desktop,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Kind(Kind),
    Source(Source),
    Hidden,
}

impl Filter {
    fn title(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Kind(Kind::Game) => "Games",
            Self::Kind(Kind::App) => "Apps",
            Self::Source(source) => source_name(source),
            Self::Hidden => "Hidden",
        }
    }

    fn accepts(self, entry: &LibraryEntry, hidden: bool) -> bool {
        match self {
            Self::Hidden => hidden,
            _ if hidden => false,
            Self::All => true,
            Self::Kind(kind) => entry.kind == kind,
            Self::Source(source) => entry.source == source,
        }
    }
}

fn available_filters(entries: &[LibraryEntry], hidden: &[String]) -> Vec<Filter> {
    let mut filters = vec![
        Filter::All,
        Filter::Kind(Kind::Game),
        Filter::Kind(Kind::App),
    ];
    filters.extend(
        SOURCES
            .into_iter()
            .filter(|source| entries.iter().any(|entry| entry.source == *source))
            .map(Filter::Source),
    );
    if entries.iter().any(|entry| hidden.contains(&entry.id)) {
        filters.push(Filter::Hidden);
    }
    filters
}

fn select(entries: &[LibraryEntry], hidden: &[String], filter: Filter) -> Vec<LibraryEntry> {
    let mut selected: Vec<LibraryEntry> = entries
        .iter()
        .filter(|entry| filter.accepts(entry, hidden.contains(&entry.id)))
        .cloned()
        .collect();
    selected.sort_by_cached_key(|entry| entry.name.to_lowercase());
    selected
}

struct LibraryPage {
    context: Rc<Context>,
    filter: Cell<Filter>,
    chips: gtk4::Box,
    count: Label,
    status: gtk4::Box,
    store: gio::ListStore,
    grid: GridView,
    shown: RefCell<Vec<LibraryEntry>>,
}

fn entry_of(item: &ListItem) -> Option<LibraryEntry> {
    let object = item.item().and_downcast::<BoxedAnyObject>()?;
    let entry = object.try_borrow::<LibraryEntry>().ok()?;
    Some(entry.clone())
}

fn build_factory(context: &Rc<Context>) -> SignalListItemFactory {
    let factory = SignalListItemFactory::new();
    let context = context.clone();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<ListItem>() else {
            return;
        };
        let cell = column(theme::SPACE_MEDIUM);
        cell.add_css_class("cell");
        cell.set_size_request(-1, theme::LIBRARY_TILE_HEIGHT);
        let icon = Image::new();
        icon.set_vexpand(true);
        icon.set_valign(Align::Center);
        let name = label("", &["small"]);
        name.set_xalign(0.5);
        cell.append(&icon);
        cell.append(&name);
        let source = item.downgrade();
        entry_menu::attach(&cell, &context, move || {
            Some(entry_of(&source.upgrade()?)?.id)
        });
        navigation::activate_on_click(&cell, item);
        item.set_child(Some(&cell));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<ListItem>() else {
            return;
        };
        let (Some(entry), Some(cell)) = (entry_of(item), item.child()) else {
            return;
        };
        if let Some(icon) = cell.first_child().and_downcast::<Image>() {
            artwork::show_entry(&icon, &entry, theme::LIBRARY_ICON);
        }
        if let Some(name) = cell.last_child().and_downcast::<Label>() {
            name.set_text(&entry.name);
        }
        item.set_accessible_label(&entry.name);
    });
    factory
}

impl LibraryPage {
    fn refresh_chips(self: &Rc<Self>) {
        let filters = available_filters(
            &self.context.library.borrow(),
            &self.context.state.borrow().hidden,
        );
        if !filters.contains(&self.filter.get()) {
            self.filter.set(Filter::All);
        }
        navigation::rebuild_keeping_focus(&self.chips, || {
            clear(&self.chips);
            for filter in filters {
                let page = Rc::downgrade(self);
                let chip = button(filter.title(), &["chip"], move || {
                    if let Some(page) = page.upgrade() {
                        page.filter.set(filter);
                        page.refresh();
                    }
                });
                if filter == self.filter.get() {
                    chip.add_css_class("selected");
                }
                self.chips.append(&chip);
            }
        });
    }

    fn refresh(self: &Rc<Self>) {
        self.refresh_chips();
        let selected = select(
            &self.context.library.borrow(),
            &self.context.state.borrow().hidden,
            self.filter.get(),
        );
        clear(&self.status);
        if !self.context.library_loaded.get() {
            self.status
                .append(&waiting("Looking for your games and apps"));
        } else if selected.is_empty() {
            self.status
                .append(&notice(Glyph::Library, "Nothing here matches this filter."));
        }
        self.count.set_text(&match selected.len() {
            1 => "1 item".to_owned(),
            count => format!("{count} items"),
        });
        if *self.shown.borrow() == selected {
            return;
        }
        let position = navigation::selected_position(&self.grid);
        let selected_id = self
            .shown
            .borrow()
            .get(position as usize)
            .map(|entry| entry.id.clone());
        let focused = navigation::current_focus(self.grid.upcast_ref()).is_some();
        let objects: Vec<BoxedAnyObject> =
            selected.iter().cloned().map(BoxedAnyObject::new).collect();
        self.store.splice(0, self.store.n_items(), &objects);
        let target = selected
            .iter()
            .position(|entry| Some(&entry.id) == selected_id.as_ref())
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(position)
            .min(self.store.n_items().saturating_sub(1));
        self.shown.replace(selected);
        navigation::select_item(&self.grid, target);
        if focused && !navigation::focus_item(&self.grid, target) {
            navigation::focus_first(self.chips.upcast_ref());
        }
    }
}

pub fn build(context: &Rc<Context>) -> Widget {
    let store = gio::ListStore::new::<BoxedAnyObject>();
    let selection = SingleSelection::new(Some(store.clone()));
    let grid = GridView::new(Some(selection), Some(build_factory(context)));
    grid.add_css_class("entries");
    let scroller = scroller(&grid);
    let columns = grid.clone();
    scroller
        .hadjustment()
        .connect_page_size_notify(move |adjustment| {
            let width = adjustment.page_size() as i32;
            let count = u32::try_from(width / theme::LIBRARY_TILE_WIDTH)
                .unwrap_or(2)
                .clamp(2, 16);
            if columns.max_columns() != count {
                let columns = columns.clone();
                glib::idle_add_local_once(move || {
                    columns.set_min_columns(1);
                    columns.set_max_columns(count);
                    columns.set_min_columns(count);
                });
            }
        });

    let chips = line(theme::SPACE_SMALL);
    let count = label("", &["muted"]);
    count.set_hexpand(true);
    count.set_xalign(1.0);
    let toolbar = line(theme::SPACE_MEDIUM);
    toolbar.append(&chips);
    toolbar.append(&count);
    let status = column(0);
    let content = column(theme::SPACE_MEDIUM);
    content.set_margin_start(theme::SPACE_SMALL);
    content.set_margin_top(theme::SPACE_SMALL);
    content.append(&toolbar);
    content.append(&status);
    content.append(&scroller);

    let page = Rc::new(LibraryPage {
        context: context.clone(),
        filter: Cell::new(Filter::All),
        chips,
        count,
        status,
        store,
        grid: grid.clone(),
        shown: RefCell::default(),
    });
    page.refresh();
    let activated = page.clone();
    grid.connect_activate(move |_, position| {
        let id = activated
            .shown
            .borrow()
            .get(position as usize)
            .map(|entry| entry.id.clone());
        if let Some(id) = id {
            activated.context.launch(&id);
        }
    });
    context.subscribe(move |topic| {
        if matches!(topic, Topic::Library | Topic::Layout) {
            page.refresh();
        }
    });
    content.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::library::Icon;

    fn entry(id: &str, kind: Kind, source: Source) -> LibraryEntry {
        LibraryEntry {
            id: id.to_owned(),
            name: id.to_owned(),
            source,
            kind,
            icon: Icon::Missing,
            artwork: None,
            command: Vec::new(),
            working_directory: None,
            terminal: false,
            removable: false,
        }
    }

    #[test]
    fn filters_follow_kind_source_and_hidden_state() {
        let entries = [
            entry("zed", Kind::App, Source::Desktop),
            entry("Celeste", Kind::Game, Source::Steam),
            entry("old", Kind::Game, Source::Steam),
        ];
        let hidden = ["old".to_owned()];
        let names = |filter| -> Vec<String> {
            select(&entries, &hidden, filter)
                .into_iter()
                .map(|entry| entry.name)
                .collect()
        };
        assert_eq!(names(Filter::All), ["Celeste", "zed"]);
        assert_eq!(names(Filter::Kind(Kind::Game)), ["Celeste"]);
        assert_eq!(names(Filter::Source(Source::Desktop)), ["zed"]);
        assert_eq!(names(Filter::Hidden), ["old"]);
        assert!(available_filters(&entries, &hidden).contains(&Filter::Hidden));
        assert!(!available_filters(&entries, &[]).contains(&Filter::Hidden));
    }
}
