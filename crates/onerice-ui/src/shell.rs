use crate::backdrop::Backdrop;
use crate::context::{Context, Topic};
use crate::glyph::Glyph;
use crate::overlay::cover_screen;
use crate::profile_page::connectivity;
use crate::widgets::{clear, column, glyph_button, label, line, name_control};
use crate::{artwork, navigation, terrace, theme};
use gtk4::glib::{self, WeakRef};
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Button, Label, Stack, StackTransitionType, Widget,
};
use gtk4_layer_shell::Layer;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const CLOCK_INTERVAL_SECONDS: u32 = 5;
const HINTS: [(&str, &str); 5] = [
    ("Enter", "Open"),
    ("Menu", "Options"),
    ("Ctrl F", "Search"),
    ("F1", "Quick menu"),
    ("Esc", "Back"),
];

pub(crate) struct Page {
    pub name: &'static str,
    pub title: &'static str,
    pub glyph: Glyph,
    pub content: Widget,
    pub go_back: Box<dyn Fn() -> bool>,
}

pub(crate) struct RailActions {
    pub search: Box<dyn Fn()>,
    pub quick_menu: Box<dyn Fn()>,
    pub notifications: Box<dyn Fn()>,
    pub power: Box<dyn Fn()>,
}

struct Entry {
    page: Page,
    container: gtk4::Box,
    button: Button,
    last_focus: WeakRef<Widget>,
}

pub struct Shell {
    pub(crate) window: ApplicationWindow,
    stack: Stack,
    rail: gtk4::Box,
    entries: Vec<Entry>,
    current: Cell<usize>,
    history: RefCell<Vec<usize>>,
}

fn current_time() -> String {
    glib::DateTime::now_local()
        .and_then(|now| now.format("%H:%M"))
        .map(|text| text.to_string())
        .unwrap_or_default()
}

fn build_clock() -> Label {
    let clock = label(&current_time(), &["clock"]);
    let target = clock.downgrade();
    glib::timeout_add_seconds_local(CLOCK_INTERVAL_SECONDS, move || match target.upgrade() {
        Some(clock) => {
            clock.set_text(&current_time());
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
    clock
}

fn build_hints() -> gtk4::Box {
    let hints = line(theme::SPACE_MEDIUM);
    hints.add_css_class("hint");
    hints.set_halign(Align::End);
    for (key, meaning) in HINTS {
        let hint = line(theme::SPACE_SMALL);
        hint.append(&label(key, &["key"]));
        hint.append(&label(meaning, &["muted", "small"]));
        hints.append(&hint);
    }
    hints
}

fn rail_text(text: &str, classes: &[&str]) -> Label {
    let text = label(text, classes);
    text.set_max_width_chars(1);
    text.set_hexpand(true);
    text
}

fn fill_identity(face: &gtk4::Box, context: &Context) {
    clear(face);
    let profile = context.config.borrow().profile.clone();
    face.append(&artwork::avatar(
        profile.avatar.as_deref(),
        theme::AVATAR_SMALL,
    ));
    let text = column(0);
    text.set_hexpand(true);
    text.set_valign(Align::Center);
    text.append(&rail_text(&context.username(), &[]));
    if !profile.status.is_empty() {
        text.append(&rail_text(&profile.status, &["muted", "small"]));
    }
    face.append(&text);
}

fn build_identity(context: &Rc<Context>, clicked: impl Fn() + 'static) -> Button {
    let face = line(theme::SPACE_MEDIUM);
    fill_identity(&face, context);
    let button = Button::builder().child(&face).build();
    name_control(&button, "Profile");
    button.connect_clicked(move |_| clicked());
    let source = Rc::downgrade(context);
    let shown = RefCell::new(context.config.borrow().profile.clone());
    context.subscribe(move |topic| {
        if let (Topic::Config, Some(context)) = (topic, source.upgrade()) {
            let profile = context.config.borrow().profile.clone();
            if *shown.borrow() != profile {
                shown.replace(profile);
                fill_identity(&face, &context);
            }
        }
    });
    button
}

fn build_connection(context: &Rc<Context>) -> gtk4::Box {
    let layout = line(theme::SPACE_SMALL);
    layout.set_margin_start(theme::SPACE_MEDIUM);
    layout.set_margin_bottom(theme::SPACE_SMALL);
    let fill = |layout: &gtk4::Box, context: &Context| {
        clear(layout);
        let (glyph, text) = connectivity(&context.network.borrow());
        layout.append(&glyph.widget(theme::GLYPH_SMALL));
        layout.append(&rail_text(&text, &["muted", "small"]));
    };
    fill(&layout, context);
    let source = Rc::downgrade(context);
    let target = layout.clone();
    context.subscribe(move |topic| {
        if let (Topic::Network, Some(context)) = (topic, source.upgrade()) {
            fill(&target, &context);
        }
    });
    layout
}

fn build_wordmark() -> gtk4::Box {
    let wordmark = line(theme::SPACE_MEDIUM);
    wordmark.set_margin_start(theme::SPACE_MEDIUM);
    wordmark.set_margin_bottom(theme::SPACE_LARGE);
    wordmark.append(&terrace::mark(theme::GLYPH_LARGE));
    wordmark.append(&label("onerice", &["wordmark"]));
    wordmark
}

fn build_page(page: &Page) -> gtk4::Box {
    let container = column(theme::SPACE_MEDIUM);
    container.set_margin_top(theme::SPACE_LARGE);
    container.set_margin_bottom(theme::SPACE_MEDIUM);
    container.set_margin_start(theme::SPACE_PAGE);
    container.set_margin_end(theme::SPACE_PAGE);
    let header = line(theme::SPACE_MEDIUM);
    let title = label(page.title, &["page-title"]);
    title.set_hexpand(true);
    title.set_margin_start(theme::SPACE_SMALL);
    header.append(&title);
    header.append(&build_clock());
    container.append(&header);
    page.content.set_vexpand(true);
    container.append(&page.content);
    container.append(&build_hints());
    container
}

impl Shell {
    pub(crate) fn new(
        application: &Application,
        context: &Rc<Context>,
        backdrop: &Backdrop,
        pages: Vec<Page>,
        actions: RailActions,
    ) -> Rc<Self> {
        let window = ApplicationWindow::new(application);
        window.set_title(Some("OneRice"));
        window.add_css_class("onerice");
        window.add_css_class("dashboard");
        cover_screen(&window, Layer::Top);

        let rail = column(theme::SPACE_TINY);
        rail.add_css_class("rail");
        rail.set_size_request(theme::RAIL_WIDTH, -1);
        rail.set_hexpand(false);
        rail.append(&build_wordmark());
        let stack = Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        stack.set_transition_duration(theme::PAGE_TRANSITION_MS);
        stack.set_transition_type(StackTransitionType::SlideUpDown);

        let entries: Vec<Entry> = pages
            .into_iter()
            .map(|page| {
                let face = line(theme::SPACE_MEDIUM);
                face.append(&page.glyph.widget(theme::GLYPH_MEDIUM));
                face.append(&label(page.title, &[]));
                let button = Button::builder().child(&face).build();
                name_control(&button, page.title);
                rail.append(&button);
                let container = build_page(&page);
                stack.add_named(&container, Some(page.name));
                Entry {
                    page,
                    container,
                    button,
                    last_focus: WeakRef::new(),
                }
            })
            .collect();

        let layout = line(0);
        layout.append(&rail);
        layout.append(&stack);
        let stage = gtk4::Overlay::new();
        stage.set_child(Some(&backdrop.canvas));
        stage.add_overlay(&layout);
        window.set_child(Some(&stage));

        let shell = Rc::new(Self {
            window,
            stack,
            rail,
            entries,
            current: Cell::new(0),
            history: RefCell::new(Vec::new()),
        });
        shell.fill_rail_end(context, actions);
        for (index, entry) in shell.entries.iter().enumerate() {
            let owner = Rc::downgrade(&shell);
            entry.button.connect_clicked(move |_| {
                if let Some(shell) = owner.upgrade() {
                    shell.open(index);
                }
            });
        }
        if let Some(first) = shell.entries.first() {
            first.button.add_css_class("current");
            first.button.grab_focus();
        }
        shell
    }

    fn fill_rail_end(self: &Rc<Self>, context: &Rc<Context>, actions: RailActions) {
        let spacer = column(0);
        spacer.set_vexpand(true);
        self.rail.append(&spacer);
        self.rail.append(&build_connection(context));
        let owner = Rc::downgrade(self);
        self.rail.append(&build_identity(context, move || {
            if let Some(shell) = owner.upgrade() {
                shell.open_page("profile");
            }
        }));
        let controls = line(0);
        controls.set_homogeneous(true);
        controls.append(&glyph_button(Glyph::Search, "Search", actions.search));
        controls.append(&glyph_button(
            Glyph::Quick,
            "Quick menu",
            actions.quick_menu,
        ));
        controls.append(&glyph_button(
            Glyph::Bell,
            "Notifications",
            actions.notifications,
        ));
        controls.append(&glyph_button(Glyph::Power, "Power", actions.power));
        self.rail.append(&controls);
    }

    pub(crate) fn root(&self) -> Option<Widget> {
        self.window.child()
    }

    pub(crate) fn set_reduced_motion(&self, reduced: bool) {
        self.stack.set_transition_type(if reduced {
            StackTransitionType::None
        } else {
            StackTransitionType::SlideUpDown
        });
    }

    fn focus_page(&self, index: usize) {
        let entry = &self.entries[index];
        let restored = entry.last_focus.upgrade().is_some_and(|widget| {
            widget.is_ancestor(&entry.container) && widget.is_sensitive() && widget.grab_focus()
        });
        if !restored && !navigation::focus_first(&entry.page.content) {
            entry.button.grab_focus();
        }
    }

    fn switch(&self, index: usize) {
        let previous = self.current.get();
        if index == previous {
            return;
        }
        if let Some(focus) =
            navigation::current_focus(self.entries[previous].container.upcast_ref())
        {
            self.entries[previous].last_focus.set(Some(&focus));
        }
        self.entries[previous].button.remove_css_class("current");
        let entry = &self.entries[index];
        entry.button.add_css_class("current");
        self.stack.set_visible_child(&entry.container);
        self.current.set(index);
        self.focus_page(index);
    }

    fn open(&self, index: usize) {
        let previous = self.current.get();
        if index == previous {
            self.focus_page(index);
        } else if self
            .entries
            .get(index)
            .is_some_and(|entry| entry.button.get_visible())
        {
            self.history.borrow_mut().push(previous);
            self.switch(index);
        }
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.page.name == name && entry.button.get_visible())
    }

    pub(crate) fn set_page_available(&self, name: &str, available: bool) {
        if let Some(entry) = self.entries.iter().find(|entry| entry.page.name == name) {
            entry.button.set_visible(available);
        }
    }

    pub fn open_page(&self, name: &str) -> bool {
        let index = self.index_of(name);
        if let Some(index) = index {
            self.open(index);
        }
        index.is_some()
    }

    pub fn open_neighbour(&self, forward: bool) {
        let count = self.entries.len();
        let step = if forward { 1 } else { count - 1 };
        let next = (1..count)
            .map(|distance| (self.current.get() + step * distance) % count)
            .find(|index| self.entries[*index].button.get_visible());
        if let Some(index) = next {
            self.open(index);
        }
    }

    pub fn go_back(&self) -> bool {
        let entry = &self.entries[self.current.get()];
        if (entry.page.go_back)() {
            return true;
        }
        if let Some(index) = self.history.borrow_mut().pop() {
            self.switch(index);
            return true;
        }
        let in_rail = navigation::current_focus(self.rail.upcast_ref()).is_some();
        !in_rail && entry.button.grab_focus()
    }
}
