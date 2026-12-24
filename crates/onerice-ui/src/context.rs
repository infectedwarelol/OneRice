use crate::overlay::Overlay;
use crate::persistence::Change;
use crate::tiles;
use async_channel::{Sender, TrySendError};
use gtk4::prelude::*;
use gtk4::{gio, glib};
use onerice_core::config::{Config, State};
use onerice_core::library::{LibraryEntry, record_launch};
use onerice_core::service::{
    Audio, Availability, Bluetooth, Command, JobState, Network, Notification, Package,
    PackageSource,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const FAVOURED_CONTENT: [&str; 5] = [
    "x-scheme-handler/https",
    "inode/directory",
    "audio/mpeg",
    "video/mp4",
    "x-scheme-handler/mailto",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Topic {
    Library,
    Layout,
    Config,
    Network,
    Bluetooth,
    Audio,
    Brightness,
    DoNotDisturb,
    Notifications,
    Received(Box<Notification>),
    Closed(u32),
    Jobs,
    Notice(String),
    Moving,
}

type Listener = Rc<dyn Fn(&Topic)>;
type Saver = Box<dyn Fn(Change)>;
pub type PackageKey = (PackageSource, String);

pub fn package_key(package: &Package) -> PackageKey {
    (package.source, package.id.clone())
}

pub struct Context {
    pub overlay: Rc<Overlay>,
    pub config: RefCell<Config>,
    pub state: RefCell<State>,
    pub library: RefCell<Rc<Vec<LibraryEntry>>>,
    pub library_loaded: Cell<bool>,
    pub network: RefCell<Availability<Network>>,
    pub bluetooth: RefCell<Availability<Bluetooth>>,
    pub audio: RefCell<Availability<Audio>>,
    pub brightness: RefCell<Availability<u8>>,
    pub notification_server: RefCell<Availability<()>>,
    pub notifications: RefCell<Vec<Notification>>,
    pub jobs: RefCell<HashMap<PackageKey, JobState>>,
    pub moving: RefCell<Option<String>>,
    commands: Sender<Command>,
    listeners: RefCell<Vec<Listener>>,
    saver: RefCell<Option<Saver>>,
}

impl Context {
    pub fn new(
        overlay: Rc<Overlay>,
        config: Config,
        state: State,
        commands: Sender<Command>,
    ) -> Rc<Self> {
        Rc::new(Self {
            overlay,
            config: RefCell::new(config),
            state: RefCell::new(state),
            library: RefCell::default(),
            library_loaded: Cell::new(false),
            network: RefCell::new(Availability::Pending),
            bluetooth: RefCell::new(Availability::Pending),
            audio: RefCell::new(Availability::Pending),
            brightness: RefCell::new(Availability::Pending),
            notification_server: RefCell::new(Availability::Pending),
            notifications: RefCell::default(),
            jobs: RefCell::default(),
            moving: RefCell::default(),
            commands,
            listeners: RefCell::default(),
            saver: RefCell::default(),
        })
    }

    pub fn subscribe(&self, listener: impl Fn(&Topic) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(listener));
    }

    pub fn publish(&self, topic: Topic) {
        let listeners = self.listeners.borrow().clone();
        for listener in listeners {
            listener(&topic);
        }
    }

    pub fn send(&self, command: Command) {
        match self.commands.try_send(command) {
            Ok(()) => {}
            Err(TrySendError::Full(command)) => {
                let commands = self.commands.clone();
                glib::spawn_future_local(async move {
                    if commands.send(command).await.is_err() {
                        eprintln!("onerice: system services have stopped");
                    }
                });
            }
            Err(TrySendError::Closed(_)) => {
                self.publish(Topic::Notice("System services have stopped".to_owned()));
            }
        }
    }

    pub fn set_saver(&self, saver: impl Fn(Change) + 'static) {
        self.saver.replace(Some(Box::new(saver)));
    }

    fn save(&self, change: Change) {
        if let Some(saver) = self.saver.borrow().as_ref() {
            saver(change);
        }
    }

    pub fn update_config(&self, update: impl FnOnce(&mut Config)) {
        let mut config = self.config.borrow().clone();
        update(&mut config);
        if *self.config.borrow() == config {
            return;
        }
        self.config.replace(config.clone());
        self.save(Change::Config(config));
        self.publish(Topic::Config);
    }

    pub fn update_state(&self, topic: Topic, update: impl FnOnce(&mut State)) {
        let mut state = self.state.borrow().clone();
        update(&mut state);
        if *self.state.borrow() == state {
            return;
        }
        self.state.replace(state.clone());
        self.save(Change::State(state));
        self.publish(topic);
    }

    pub fn update_layout(&self, update: impl FnOnce(&mut State)) {
        self.update_state(Topic::Layout, update);
    }

    pub fn entry(&self, id: &str) -> Option<LibraryEntry> {
        self.library
            .borrow()
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
    }

    pub fn is_hidden(&self, id: &str) -> bool {
        self.state.borrow().hidden.iter().any(|hidden| hidden == id)
    }

    pub fn set_library(&self, entries: Vec<LibraryEntry>) {
        self.library.replace(Rc::new(entries));
        self.library_loaded.set(true);
        if tiles::needs_seed(&self.state.borrow()) {
            let preferred: Vec<String> = FAVOURED_CONTENT
                .iter()
                .filter_map(|content| gio::AppInfo::default_for_type(content, false))
                .filter_map(|application| application.id())
                .map(|id| id.trim_end_matches(".desktop").to_owned())
                .collect();
            let library = self.library.borrow().clone();
            self.update_layout(|state| state.tiles = tiles::seed(&library, &preferred));
        }
        self.publish(Topic::Library);
    }

    pub fn record_launch(&self, id: &str, launched_at: u64) {
        self.update_layout(|state| record_launch(&mut state.recents, id, launched_at));
    }

    pub fn launch(&self, id: &str) {
        self.send(Command::Launch(id.to_owned()));
    }

    pub fn toggle_do_not_disturb(&self) {
        self.update_state(Topic::DoNotDisturb, |state| {
            state.do_not_disturb = !state.do_not_disturb;
        });
    }

    pub fn username(&self) -> String {
        self.config
            .borrow()
            .profile
            .username
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| glib::user_name().to_string_lossy().into_owned())
    }
}
