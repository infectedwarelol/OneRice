use crate::context::Context;
use crate::entry_menu::{self, source_name};
use crate::overlay::Placement;
use crate::ranking::rank;
use crate::widgets::{Row, clear, column, label, name_control, row};
use crate::{artwork, theme};
use gtk4::prelude::*;
use gtk4::{Button, Entry};
use onerice_core::library::Kind;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

pub const SEARCH_PANEL: &str = "search";
const RESULT_LIMIT: usize = 8;
const RECENT_BONUS: i32 = 40;
const KEYWORD_PENALTY: i32 = -150;

#[derive(Clone)]
pub struct Shortcut {
    pub title: String,
    pub keywords: String,
    pub kind: &'static str,
    pub open: Rc<dyn Fn()>,
}

#[derive(Clone)]
enum Target {
    Entry(String),
    Shortcut(Shortcut),
}

pub struct SearchPanel {
    context: Rc<Context>,
    panel: gtk4::Box,
    entry: Entry,
    results: gtk4::Box,
    shortcuts: RefCell<Vec<Shortcut>>,
}

impl SearchPanel {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let entry = Entry::builder()
            .placeholder_text("Search games, apps, settings and pages")
            .build();
        name_control(&entry, "Search");
        let results = column(theme::SPACE_SMALL);
        let panel = column(theme::SPACE_MEDIUM);
        panel.set_size_request(theme::SEARCH_WIDTH, -1);
        panel.append(&entry);
        panel.append(&results);
        let search = Rc::new(Self {
            context: context.clone(),
            panel,
            entry: entry.clone(),
            results,
            shortcuts: RefCell::default(),
        });
        let changed = Rc::downgrade(&search);
        entry.connect_changed(move |_| {
            if let Some(search) = changed.upgrade() {
                search.refresh();
            }
        });
        let activated = Rc::downgrade(&search);
        entry.connect_activate(move |_| {
            if let Some(first) = activated
                .upgrade()
                .and_then(|search| search.results.first_child())
                .and_downcast::<Button>()
            {
                first.emit_clicked();
            }
        });
        search
    }

    pub fn add_shortcuts(&self, shortcuts: impl IntoIterator<Item = Shortcut>) {
        self.shortcuts.borrow_mut().extend(shortcuts);
    }

    pub fn open(&self) {
        self.entry.set_text("");
        self.refresh();
        self.context
            .overlay
            .open(SEARCH_PANEL, &self.panel, Placement::Top);
    }

    fn find(&self, query: &str) -> Vec<Target> {
        let library = self.context.library.borrow().clone();
        let state = self.context.state.borrow();
        if query.is_empty() {
            return state
                .recents
                .iter()
                .filter(|recent| !state.hidden.contains(&recent.id))
                .filter(|recent| library.iter().any(|entry| entry.id == recent.id))
                .take(RESULT_LIMIT)
                .map(|recent| Target::Entry(recent.id.clone()))
                .collect();
        }
        let shortcuts = self.shortcuts.borrow();
        let entries = library
            .iter()
            .filter(|entry| !state.hidden.contains(&entry.id))
            .map(|entry| {
                let recent = state.recents.iter().any(|recent| recent.id == entry.id);
                (
                    (entry.id.as_str(), None),
                    entry.name.as_str(),
                    if recent { RECENT_BONUS } else { 0 },
                )
            });
        let titles = shortcuts.iter().map(|shortcut| {
            (
                (shortcut.title.as_str(), Some(shortcut)),
                shortcut.title.as_str(),
                0,
            )
        });
        let keywords = shortcuts.iter().map(|shortcut| {
            (
                (shortcut.title.as_str(), Some(shortcut)),
                shortcut.keywords.as_str(),
                KEYWORD_PENALTY,
            )
        });
        let mut seen = HashSet::new();
        rank(
            query,
            entries.chain(titles).chain(keywords),
            RESULT_LIMIT * 2,
        )
        .into_iter()
        .filter(|(key, shortcut)| seen.insert((*key, shortcut.is_some())))
        .take(RESULT_LIMIT)
        .map(|(key, shortcut)| match shortcut {
            Some(shortcut) => Target::Shortcut(shortcut.clone()),
            None => Target::Entry(key.to_owned()),
        })
        .collect()
    }

    fn refresh(&self) {
        clear(&self.results);
        let query = self.entry.text();
        let query = query.trim();
        let targets = self.find(query);
        if targets.is_empty() {
            let text = if query.is_empty() {
                "Type a name, a few letters or initials."
            } else {
                "Nothing matches."
            };
            self.results.append(&label(text, &["muted"]));
        }
        for target in targets {
            if let Some(result) = self.build_result(target) {
                self.results.append(&result);
            }
        }
    }

    fn build_result(&self, target: Target) -> Option<Button> {
        let context = Rc::downgrade(&self.context);
        match target {
            Target::Entry(id) => {
                let entry = self.context.entry(&id)?;
                let kind = match entry.kind {
                    Kind::Game => "Game",
                    Kind::App => "App",
                };
                let content = Row {
                    glyph: None,
                    title: &entry.name,
                    subtitle: Some(&format!("{kind}, {}", source_name(entry.source))),
                    trailing: Some(artwork::entry_image(&entry, theme::ROW_ICON).upcast()),
                };
                let launched = id.clone();
                let button = row(&format!("result:{id}"), content, move || {
                    if let Some(context) = context.upgrade() {
                        context.overlay.close(SEARCH_PANEL);
                        context.launch(&launched);
                    }
                });
                entry_menu::attach(&button, &self.context, move || Some(id.clone()));
                Some(button)
            }
            Target::Shortcut(shortcut) => {
                let content = Row {
                    glyph: None,
                    title: &shortcut.title,
                    subtitle: Some(shortcut.kind),
                    trailing: None,
                };
                let open = shortcut.open.clone();
                Some(row(&shortcut.title, content, move || {
                    if let Some(context) = context.upgrade() {
                        context.overlay.close(SEARCH_PANEL);
                    }
                    open();
                }))
            }
        }
    }
}
