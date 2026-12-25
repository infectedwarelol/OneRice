use crate::backdrop::Backdrop;
use crate::context::{Context, Topic, package_key};
use crate::glyph::Glyph;
use crate::keyboard;
use crate::notifications::{self, NOTIFICATIONS_PANEL, NotificationsPanel, Toasts};
use crate::overlay::Overlay;
use crate::persistence::Change;
use crate::picker::BackgroundPicker;
use crate::power_panel::{self, POWER_PANEL};
use crate::quick_menu::{QUICK_PANEL, QuickMenu};
use crate::search_panel::{SEARCH_PANEL, SearchPanel, Shortcut};
use crate::shell::{Page, RailActions, Shell};
use crate::store_page::StorePage;
use crate::switcher::Switcher;
use crate::theme::Theme;
use crate::{entry_menu, home, input, library_page, navigation, profile_page};
use async_channel::Sender;
use gtk4::prelude::*;
use gtk4::{Application, Widget};
use onerice_core::config::{Appearance, Config, State};
use onerice_core::focus::Action;
use onerice_core::service::{Command, Event};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Dashboard,
    QuickMenu,
    Notifications,
    Search,
    Power,
}

impl Surface {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "dashboard" => Some(Self::Dashboard),
            "quick-menu" => Some(Self::QuickMenu),
            "notifications" => Some(Self::Notifications),
            "search" => Some(Self::Search),
            "power" => Some(Self::Power),
            _ => None,
        }
    }
}

pub struct SettingShortcut {
    pub title: String,
    pub keywords: String,
    pub open: Rc<dyn Fn()>,
}

pub struct Dashboard {
    context: Rc<Context>,
    shell: Rc<Shell>,
    theme: Option<Theme>,
    applied: RefCell<Option<Appearance>>,
    backdrop: Rc<Backdrop>,
    store: Rc<StorePage>,
    search: Rc<SearchPanel>,
    quick_menu: Rc<QuickMenu>,
    notifications: Rc<NotificationsPanel>,
    background: BackgroundPicker,
    settings: gtk4::Box,
    switcher: Rc<Switcher>,
    _toasts: Rc<Toasts>,
}

fn upgraded(owner: &Weak<Dashboard>, run: impl Fn(&Rc<Dashboard>) + 'static) -> Box<dyn Fn()> {
    let owner = owner.clone();
    Box::new(move || {
        if let Some(dashboard) = owner.upgrade() {
            run(&dashboard);
        }
    })
}

fn plain_page(name: &'static str, title: &'static str, glyph: Glyph, content: Widget) -> Page {
    Page {
        name,
        title,
        glyph,
        content,
        go_back: Box::new(|| false),
    }
}

impl Dashboard {
    pub fn new(
        application: &Application,
        config: Config,
        state: State,
        commands: Sender<Command>,
    ) -> Rc<Self> {
        let overlay = Overlay::new(application);
        let context = Context::new(overlay, config, state, commands);
        let dashboard = Rc::new_cyclic(|owner: &Weak<Self>| {
            let theme = gtk4::gdk::Display::default()
                .map(|display| Theme::install(&display, &context.config.borrow().appearance));
            let backdrop = Backdrop::new();
            let store = StorePage::new(&context);
            let notifications = NotificationsPanel::new(&context);
            let quick_menu = QuickMenu::new(
                &context,
                upgraded(owner, |owner| owner.notifications.open()),
            );
            let settings = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            let store_back = Rc::downgrade(&store);
            let pages = vec![
                plain_page("home", "Home", Glyph::Home, home::build(&context)),
                plain_page(
                    "library",
                    "My Games & Apps",
                    Glyph::Library,
                    library_page::build(&context),
                ),
                Page {
                    go_back: Box::new(move || {
                        store_back.upgrade().is_some_and(|store| store.go_back())
                    }),
                    ..plain_page("store", "Store", Glyph::Store, store.widget.clone())
                },
                plain_page(
                    "settings",
                    "Settings",
                    Glyph::Settings,
                    settings.clone().upcast(),
                ),
                plain_page(
                    "profile",
                    "Profile",
                    Glyph::Profile,
                    profile_page::build(
                        &context,
                        upgraded(owner, |owner| owner.choose_background()),
                    ),
                ),
            ];
            let actions = RailActions {
                search: upgraded(owner, |owner| owner.search.open()),
                quick_menu: upgraded(owner, |owner| owner.quick_menu.open()),
                notifications: upgraded(owner, |owner| owner.notifications.open()),
                power: upgraded(owner, |owner| power_panel::open(&owner.context)),
            };
            let shell = Shell::new(application, &context, &backdrop, pages, actions);
            shell.set_page_available("settings", false);
            let search = SearchPanel::new(&context);
            search.add_shortcuts(Self::page_shortcuts(owner));
            search.add_shortcuts(Self::panel_shortcuts(owner));
            Self {
                shell,
                theme,
                applied: RefCell::default(),
                backdrop,
                store,
                search,
                quick_menu,
                notifications,
                background: BackgroundPicker::new(&context),
                settings,
                switcher: Switcher::new(
                    application,
                    &context,
                    upgraded(owner, |owner| owner.hide()),
                ),
                _toasts: Toasts::new(application, &context),
                context,
            }
        });
        dashboard.connect();
        dashboard.apply_appearance();
        dashboard
    }

    fn page_shortcuts(owner: &Weak<Self>) -> Vec<Shortcut> {
        [
            ("home", "Home", "start tiles pinned recent"),
            ("library", "My Games & Apps", "library installed programs"),
            ("store", "Store", "install packages pacman flathub aur"),
            ("profile", "Profile", "avatar picture name status account"),
        ]
        .into_iter()
        .map(|(name, title, keywords)| Shortcut {
            title: title.to_owned(),
            keywords: keywords.to_owned(),
            kind: "Page",
            open: Rc::from(upgraded(owner, move |owner| {
                owner.open_page(name);
            })),
        })
        .collect()
    }

    fn panel_shortcuts(owner: &Weak<Self>) -> Vec<Shortcut> {
        type Open = fn(&Rc<Dashboard>);
        let panels: [(&str, &str, Open); 9] = [
            ("Background", "wallpaper color image appearance", |owner| {
                owner.choose_background();
            }),
            ("Wi-Fi", "network internet wireless", |owner| {
                owner.quick_menu.open_wifi();
            }),
            ("Bluetooth", "devices pair headphones", |owner| {
                owner.quick_menu.open_bluetooth();
            }),
            (
                "Sound output",
                "audio speakers headphones device",
                |owner| {
                    owner.quick_menu.open_outputs();
                },
            ),
            ("Volume", "sound mute audio", |owner| {
                owner.quick_menu.open()
            }),
            ("Brightness", "screen display", |owner| {
                owner.quick_menu.open();
            }),
            ("Do not disturb", "notifications quiet silence", |owner| {
                owner.notifications.open();
            }),
            ("Notifications", "messages history", |owner| {
                owner.notifications.open();
            }),
            ("Power", "shutdown restart reboot sleep logout", |owner| {
                power_panel::open(&owner.context);
            }),
        ];
        panels
            .into_iter()
            .map(|(title, keywords, open)| Shortcut {
                title: title.to_owned(),
                keywords: keywords.to_owned(),
                kind: "Setting",
                open: Rc::from(upgraded(owner, open)),
            })
            .collect()
    }

    fn connect(self: &Rc<Self>) {
        let shell = self.shell.clone();
        self.connect_keys(&self.shell.window, move || shell.root());
        let overlay = self.context.overlay.clone();
        self.connect_keys(&self.context.overlay.window, move || overlay.top());
        let owner = Rc::downgrade(self);
        self.context.subscribe(move |topic| {
            let Some(dashboard) = owner.upgrade() else {
                return;
            };
            match topic {
                Topic::Config => dashboard.apply_appearance(),
                Topic::Moving => {
                    dashboard.context.overlay.close_all();
                    dashboard.open_page("home");
                    dashboard.focus_moving_tile();
                }
                _ => {}
            }
        });
    }

    fn connect_keys(
        self: &Rc<Self>,
        window: &gtk4::ApplicationWindow,
        root: impl Fn() -> Option<Widget> + 'static,
    ) {
        let handler = Rc::downgrade(self);
        let mover = Rc::downgrade(self);
        input::connect(
            window,
            root,
            move || mover.upgrade().is_some_and(|owner| owner.is_moving()),
            move |action| {
                handler
                    .upgrade()
                    .is_some_and(|dashboard| dashboard.handle_action(action))
            },
        );
    }

    fn focus_moving_tile(&self) {
        let name = self
            .context
            .moving
            .borrow()
            .as_ref()
            .map(|id| format!("tile:{id}"));
        if let (Some(name), Some(root)) = (name, self.shell.root()) {
            navigation::focus_named(&root, &name);
        }
    }

    fn is_moving(&self) -> bool {
        self.context.moving.borrow().is_some() && !self.context.overlay.is_open()
    }

    fn apply_appearance(&self) {
        let appearance = self.context.config.borrow().appearance.clone();
        let previous = self.applied.replace(Some(appearance.clone()));
        if previous.as_ref() == Some(&appearance) {
            return;
        }
        if let Some(theme) = &self.theme {
            theme.apply(&appearance);
        }
        if let Some(settings) = gtk4::Settings::default() {
            if appearance.reduced_motion {
                settings.set_gtk_enable_animations(false);
            } else {
                settings.reset_property("gtk-enable-animations");
            }
        }
        self.shell.set_reduced_motion(appearance.reduced_motion);
        let context = Rc::downgrade(&self.context);
        self.backdrop.show(&appearance.background, move |reason| {
            if let Some(context) = context.upgrade() {
                context.publish(Topic::Notice(reason));
            }
        });
    }

    pub fn connect_save(&self, save: impl Fn(Change) + 'static) {
        self.context.set_saver(save);
    }

    pub fn config(&self) -> Config {
        self.context.config.borrow().clone()
    }

    pub fn state(&self) -> State {
        self.context.state.borrow().clone()
    }

    pub fn update_config(&self, update: impl FnOnce(&mut Config)) {
        self.context.update_config(update);
    }

    pub fn connect_config_changed(&self, changed: impl Fn(&Config) + 'static) {
        let context = Rc::downgrade(&self.context);
        self.context.subscribe(move |topic| {
            if let (Topic::Config, Some(context)) = (topic, context.upgrade()) {
                let config = context.config.borrow().clone();
                changed(&config);
            }
        });
    }

    pub fn set_settings_content(
        self: &Rc<Self>,
        content: &impl IsA<Widget>,
        shortcuts: Vec<SettingShortcut>,
    ) {
        crate::widgets::clear(&self.settings);
        content.set_vexpand(true);
        self.settings.append(content);
        self.shell.set_page_available("settings", true);
        let owner = Rc::downgrade(self);
        self.search.add_shortcuts([Shortcut {
            title: "Settings".to_owned(),
            keywords: "preferences options configuration".to_owned(),
            kind: "Page",
            open: Rc::from(upgraded(&owner, |owner| {
                owner.open_page("settings");
            })),
        }]);
        self.search
            .add_shortcuts(shortcuts.into_iter().map(|shortcut| {
                let owner = owner.clone();
                let open = shortcut.open;
                Shortcut {
                    title: shortcut.title,
                    keywords: shortcut.keywords,
                    kind: "Setting",
                    open: Rc::new(move || {
                        if let Some(dashboard) = owner.upgrade() {
                            dashboard.open_page("settings");
                        }
                        open();
                    }),
                }
            }));
    }

    pub fn choose_background(&self) {
        self.background.open();
    }

    pub fn present(&self) {
        self.shell.window.present();
        if let Some(root) = self.shell.root()
            && navigation::current_focus(&root).is_none()
        {
            navigation::focus_first(&root);
        }
    }

    pub fn hide(&self) {
        home::finish_move(&self.context);
        self.context.overlay.close_all();
        self.shell.window.set_visible(false);
    }

    pub fn open_page(&self, name: &str) -> bool {
        let opened = self.shell.open_page(name);
        if opened {
            self.context.overlay.close_all();
            self.present();
        } else if let Some(surface) =
            Surface::from_name(name).filter(|surface| *surface != Surface::Dashboard)
        {
            self.open_surface(surface);
            return true;
        }
        opened
    }

    fn open_surface(&self, surface: Surface) {
        match surface {
            Surface::Dashboard => self.present(),
            Surface::QuickMenu => self.quick_menu.open(),
            Surface::Notifications => self.notifications.open(),
            Surface::Search => self.search.open(),
            Surface::Power => power_panel::open(&self.context),
        }
    }

    pub fn toggle(&self, surface: Surface) {
        let panel = match surface {
            Surface::Dashboard => {
                if self.shell.window.is_visible() {
                    self.hide();
                } else {
                    self.present();
                }
                return;
            }
            Surface::QuickMenu => QUICK_PANEL,
            Surface::Notifications => NOTIFICATIONS_PANEL,
            Surface::Search => SEARCH_PANEL,
            Surface::Power => POWER_PANEL,
        };
        if self.context.overlay.contains(panel) {
            self.context.overlay.close(panel);
        } else {
            self.open_surface(surface);
        }
    }

    pub fn handle_action(&self, action: Action) -> bool {
        if action == Action::Overlay {
            home::finish_move(&self.context);
            self.toggle(Surface::QuickMenu);
            return true;
        }
        if let Some(panel) = self.context.overlay.top() {
            return self.handle_panel_action(&panel, action);
        }
        if !self.shell.window.is_visible() {
            return false;
        }
        if self.is_moving() {
            match action {
                Action::Move(direction) => home::move_tile(&self.context, direction),
                _ => {
                    home::finish_move(&self.context);
                }
            }
            return true;
        }
        let Some(root) = self.shell.root() else {
            return false;
        };
        match action {
            Action::Move(direction) => navigation::move_focus(&root, direction),
            Action::Activate => self.activate(&root),
            Action::Menu => entry_menu::open_for_focus(&self.context, &root),
            Action::Search => {
                self.search.open();
                true
            }
            Action::NextPage | Action::PreviousPage => {
                self.shell.open_neighbour(action == Action::NextPage);
                true
            }
            Action::Back => {
                if !self.shell.go_back() {
                    self.hide();
                }
                true
            }
            Action::Overlay => false,
        }
    }

    fn activate(&self, root: &Widget) -> bool {
        match navigation::current_focus(root).and_downcast::<gtk4::Text>() {
            Some(text) => {
                keyboard::open(&self.context, &text);
                true
            }
            None => navigation::activate(root),
        }
    }

    fn handle_panel_action(&self, panel: &Widget, action: Action) -> bool {
        match action {
            Action::Move(direction) => navigation::move_focus(panel, direction),
            Action::Activate => self.activate(panel),
            Action::Back => self.context.overlay.close_top(),
            Action::Menu => entry_menu::open_for_focus(&self.context, panel),
            Action::Search => {
                self.toggle(Surface::Search);
                true
            }
            Action::NextPage | Action::PreviousPage => {
                navigation::cycle_focus(panel, action == Action::PreviousPage)
            }
            Action::Overlay => false,
        }
    }

    pub fn handle_event(&self, event: Event) {
        let context = &self.context;
        match event {
            Event::Library(entries) => context.set_library(entries),
            Event::Launched { id, launched_at } => {
                context.record_launch(&id, launched_at);
                self.hide();
            }
            Event::Network(network) => {
                context.network.replace(network);
                context.publish(Topic::Network);
            }
            Event::Bluetooth(bluetooth) => {
                context.bluetooth.replace(bluetooth);
                context.publish(Topic::Bluetooth);
            }
            Event::Audio(audio) => {
                context.audio.replace(audio);
                context.publish(Topic::Audio);
            }
            Event::Brightness(brightness) => {
                context.brightness.replace(brightness);
                context.publish(Topic::Brightness);
            }
            Event::BrowseResults { source, packages } => {
                self.store.browse_results(source, packages);
            }
            Event::SearchResults {
                request,
                source,
                packages,
            } => self.store.search_results(request, source, packages),
            Event::PackageLoaded {
                source,
                id,
                details,
            } => self.store.package_loaded(source, &id, details),
            Event::PackageJob { package, state } => {
                context
                    .jobs
                    .borrow_mut()
                    .insert(package_key(&package), state);
                context.publish(Topic::Jobs);
            }
            Event::NotificationServer(server) => {
                context.notification_server.replace(server);
                context.publish(Topic::Notifications);
            }
            Event::NotificationReceived(notification) => {
                notifications::remember(
                    &mut context.notifications.borrow_mut(),
                    notification.clone(),
                );
                context.publish(Topic::Notifications);
                context.publish(Topic::Received(Box::new(notification)));
            }
            Event::NotificationClosed(id) => notifications::forget(context, id),
            Event::ControllerConnected(name) => {
                context.publish(Topic::Notice(format!("{name} connected")));
            }
            Event::ControllerDisconnected(name) => {
                context.publish(Topic::Notice(format!("{name} disconnected")));
            }
            Event::SwitchOpened { windows, focused } => {
                let visible = self.shell.window.is_visible() || context.overlay.is_open();
                self.switcher.open(&windows, focused && !visible);
            }
            Event::Switch(step) => self.switcher.step(step),
            Event::WindowPreview(preview) => self.switcher.show_preview(preview),
            Event::Input(action) => {
                self.handle_action(action);
            }
            Event::Error(reason) => context.publish(Topic::Notice(reason)),
        }
    }
}
