use crate::{navigation, theme};
use gtk4::glib::{self, WeakRef};
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Button, EventControllerKey, Label, Orientation,
    PropagationPhase, Stack, StackTransitionType, Widget, gdk,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use onerice_core::focus::{Action, Direction};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Page {
    pub name: &'static str,
    pub title: &'static str,
    pub content: Widget,
}

struct Entry {
    page: Page,
    container: gtk4::Box,
    button: Button,
    last_focus: WeakRef<Widget>,
}

pub struct Shell {
    window: ApplicationWindow,
    stack: Stack,
    entries: Vec<Entry>,
    current: Cell<usize>,
    history: RefCell<Vec<usize>>,
}

impl Shell {
    pub fn new(application: &Application, pages: Vec<Page>, reduced_motion: bool) -> Rc<Self> {
        let window = ApplicationWindow::new(application);
        window.set_title(Some("OneRice"));
        window.add_css_class("onerice");
        if reduced_motion {
            window.add_css_class("reduced-motion");
        }
        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("onerice"));
            window.set_layer(Layer::Top);
            window.set_keyboard_mode(KeyboardMode::Exclusive);
            window.set_exclusive_zone(-1);
            for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
                window.set_anchor(edge, true);
            }
        } else {
            window.fullscreen();
        }

        let rail = gtk4::Box::new(Orientation::Vertical, theme::SPACE_SMALL);
        rail.add_css_class("rail");
        rail.set_width_request(theme::RAIL_WIDTH);
        let wordmark = Label::new(Some("onerice"));
        wordmark.add_css_class("wordmark");
        wordmark.set_halign(Align::Start);
        rail.append(&wordmark);

        let stack = Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        stack.set_transition_type(if reduced_motion {
            StackTransitionType::None
        } else {
            StackTransitionType::SlideUpDown
        });
        stack.set_transition_duration(theme::PAGE_TRANSITION_MS);

        let entries: Vec<Entry> = pages
            .into_iter()
            .map(|page| {
                let label = Label::new(Some(page.title));
                label.set_halign(Align::Start);
                let button = Button::builder().child(&label).build();
                rail.append(&button);

                let container = gtk4::Box::new(Orientation::Vertical, theme::SPACE_LARGE);
                container.set_margin_top(theme::SPACE_PAGE);
                container.set_margin_bottom(theme::SPACE_PAGE);
                container.set_margin_start(theme::SPACE_PAGE);
                container.set_margin_end(theme::SPACE_PAGE);
                let title = Label::new(Some(page.title));
                title.add_css_class("page-title");
                title.set_halign(Align::Start);
                container.append(&title);
                page.content.set_vexpand(true);
                container.append(&page.content);
                stack.add_named(&container, Some(page.name));
                Entry {
                    page,
                    container,
                    button,
                    last_focus: WeakRef::new(),
                }
            })
            .collect();

        let layout = gtk4::Box::new(Orientation::Horizontal, 0);
        layout.append(&rail);
        layout.append(&stack);
        window.set_child(Some(&layout));

        let shell = Rc::new(Self {
            window,
            stack,
            entries,
            current: Cell::new(0),
            history: RefCell::new(Vec::new()),
        });
        shell.connect_input();
        if let Some(first) = shell.entries.first() {
            first.button.add_css_class("current");
            first.button.grab_focus();
        }
        shell
    }

    fn connect_input(self: &Rc<Self>) {
        for (index, entry) in self.entries.iter().enumerate() {
            let shell = Rc::downgrade(self);
            entry.button.connect_clicked(move |_| {
                if let Some(shell) = shell.upgrade() {
                    shell.open(index);
                }
            });
        }
        let keys = EventControllerKey::new();
        keys.set_propagation_phase(PropagationPhase::Bubble);
        let shell = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let action = match key {
                gdk::Key::Up => Action::Move(Direction::Up),
                gdk::Key::Down => Action::Move(Direction::Down),
                gdk::Key::Left => Action::Move(Direction::Left),
                gdk::Key::Right => Action::Move(Direction::Right),
                gdk::Key::Escape | gdk::Key::BackSpace => Action::Back,
                gdk::Key::Page_Up => Action::PreviousPage,
                gdk::Key::Page_Down => Action::NextPage,
                gdk::Key::f if modifiers.contains(gdk::ModifierType::CONTROL_MASK) => {
                    Action::Search
                }
                _ => return glib::Propagation::Proceed,
            };
            match shell.upgrade() {
                Some(shell) if shell.handle(action) => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        });
        self.window.add_controller(keys);
    }

    fn switch(&self, index: usize) {
        let previous = self.current.get();
        if index == previous {
            return;
        }
        if let Some(focus) = gtk4::prelude::GtkWindowExt::focus(&self.window)
            && focus.is_ancestor(&self.entries[previous].container)
        {
            self.entries[previous].last_focus.set(Some(&focus));
        }
        self.entries[previous].button.remove_css_class("current");
        let entry = &self.entries[index];
        entry.button.add_css_class("current");
        self.stack.set_visible_child(&entry.container);
        self.current.set(index);
        let restored = entry
            .last_focus
            .upgrade()
            .is_some_and(|widget| widget.is_mapped() && widget.grab_focus());
        if !restored && !navigation::focus_first(&entry.page.content) {
            entry.button.grab_focus();
        }
    }

    fn open(&self, index: usize) {
        let previous = self.current.get();
        if index < self.entries.len() && index != previous {
            self.history.borrow_mut().push(previous);
            self.switch(index);
        }
    }

    pub fn open_page(&self, name: &str) -> bool {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.page.name == name);
        if let Some(index) = index {
            self.open(index);
            self.window.present();
        }
        index.is_some()
    }

    pub fn handle(&self, action: Action) -> bool {
        let count = self.entries.len();
        match action {
            Action::Move(direction) => navigation::move_focus(self.window.upcast_ref(), direction),
            Action::Activate => gtk4::prelude::GtkWindowExt::focus(&self.window)
                .is_some_and(|widget| widget.activate()),
            Action::Back => {
                let previous = self.history.borrow_mut().pop();
                previous.inspect(|index| self.switch(*index)).is_some()
            }
            Action::NextPage if count > 0 => {
                self.open((self.current.get() + 1) % count);
                true
            }
            Action::PreviousPage if count > 0 => {
                self.open((self.current.get() + count - 1) % count);
                true
            }
            _ => false,
        }
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.window.set_visible(false);
        } else {
            self.window.present();
        }
    }

    pub fn present(&self) {
        self.window.present();
    }
}
