mod appearance;
mod audio;
mod display;
pub mod hyprland;
mod network;
mod rows;
mod system;

use appearance::AppearanceSection;
use async_channel::Sender;
use display::DisplaySection;
use gtk4::prelude::*;
use gtk4::{
    Button, CssProvider, Label, Orientation, PolicyType, ScrolledWindow, Stack, Widget, gdk,
};
use network::NetworkSection;
use onerice_core::config::{Appearance, Config, DisplayMode};
use onerice_core::service::{Audio, Availability, Bluetooth, Command, Event, Network};
use std::cell::RefCell;
use std::rc::Rc;
use system::SystemSection;

const STYLE: &str = r#"
.settings scrollbar slider { min-width: 6px; min-height: 48px; margin: 0; border: none; background: @surface_hover; }
.settings-heading { font-size: 22px; font-weight: 300; margin-top: 20px; margin-bottom: 4px; }
window.onerice .settings-category { background: transparent; padding: 14px 18px; }
window.onerice .settings-category.current { background: @surface_raised; border-left: 4px solid @accent; padding-left: 14px; }
window.onerice .settings-row { padding: 16px 18px; }
window.onerice .settings-choice { padding: 14px 12px; border-bottom: 4px solid transparent; }
window.onerice .settings-choice.selected { border-bottom-color: @accent; background: @surface_hover; }
window.onerice .settings label:disabled { color: @text_muted; }
window.onerice .settings entry.password { background: @surface_raised; color: @text_primary; caret-color: @text_primary; border: none; padding: 12px 18px; outline: 3px solid transparent; outline-offset: 2px; }
window.onerice .settings entry.password image { color: @text_primary; }
window.onerice .settings entry.password:focus-within { outline-color: @accent; }
.settings-information:focus { outline: 3px solid @accent; outline-offset: 2px; }
.settings-information { padding: 12px 18px; background: @surface_rail; }
.settings-prompt { background: @surface_rail; border-left: 4px solid @accent; padding: 8px 20px 20px 20px; }
"#;

pub struct SettingsStyle {
    provider: CssProvider,
}

impl SettingsStyle {
    pub fn install(display: &gdk::Display) -> Self {
        let provider = CssProvider::new();
        gtk4::style_context_add_provider_for_display(
            display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
        let style = Self { provider };
        style.refresh_colors();
        style
    }

    pub fn refresh_colors(&self) {
        self.provider.load_from_string(STYLE);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Appearance(Appearance),
    Displays(Vec<DisplayMode>),
    OverlayButton(String),
}

impl Change {
    pub fn apply(self, config: &mut Config) {
        match self {
            Self::Appearance(appearance) => config.appearance = appearance,
            Self::Displays(displays) => config.displays = displays,
            Self::OverlayButton(button) => config.input.overlay_button = button,
        }
    }
}

pub type OnChange = Rc<dyn Fn(Change)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallpaper {
    pub name: String,
    pub title: String,
}

pub struct Settings {
    root: gtk4::Box,
    network: Rc<NetworkSection>,
    audio: gtk4::Box,
    commands: Sender<Command>,
    last_audio: RefCell<Availability<Audio>>,
    last_network: RefCell<Availability<Network>>,
    last_bluetooth: RefCell<Availability<Bluetooth>>,
    _appearance: Rc<AppearanceSection>,
    _display: Rc<DisplaySection>,
    _system: Rc<SystemSection>,
}

fn select(stack: &Stack, buttons: &[Button], index: usize, name: &str) {
    stack.set_visible_child_name(name);
    for (position, button) in buttons.iter().enumerate() {
        if position == index {
            button.add_css_class("current");
        } else {
            button.remove_css_class("current");
        }
    }
}

impl Settings {
    pub fn new(
        config: &Config,
        wallpapers: Vec<Wallpaper>,
        commands: Sender<Command>,
        changed: OnChange,
    ) -> Self {
        let appearance =
            AppearanceSection::new(config.appearance.clone(), wallpapers, changed.clone());
        let display = DisplaySection::new(config.displays.clone(), changed.clone());
        let system = SystemSection::new(config.input.overlay_button.clone(), changed);
        let network = NetworkSection::new(commands.clone());
        let audio = rows::section();
        audio::render(&audio, &Availability::Pending, &commands);

        let categories = gtk4::Box::new(Orientation::Vertical, 8);
        categories.set_width_request(220);
        let stack = Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        let sections = [
            ("appearance", "Appearance", &appearance.container),
            ("display", "Display", &display.container),
            ("audio", "Audio", &audio),
            ("network", "Network", &network.container),
            ("system", "System", &system.container),
        ];
        let mut buttons = Vec::new();
        for (name, title, content) in sections {
            content.set_margin_start(8);
            content.set_margin_end(24);
            content.set_margin_bottom(24);
            let scroller = ScrolledWindow::builder()
                .hscrollbar_policy(PolicyType::Never)
                .focusable(false)
                .child(content)
                .build();
            stack.add_named(&scroller, Some(name));
            let label = Label::new(Some(title));
            label.set_xalign(0.0);
            let button = Button::builder().child(&label).build();
            button.add_css_class("settings-category");
            categories.append(&button);
            buttons.push(button);
        }
        for (index, (name, _, _)) in sections.into_iter().enumerate() {
            let stack = stack.clone();
            let targets: Vec<_> = buttons.iter().map(Button::downgrade).collect();
            buttons[index].connect_clicked(move |_| {
                let buttons: Vec<_> = targets
                    .iter()
                    .filter_map(|target| target.upgrade())
                    .collect();
                select(&stack, &buttons, index, name);
            });
        }
        select(&stack, &buttons, 0, "appearance");
        let root = gtk4::Box::new(Orientation::Horizontal, 32);
        root.add_css_class("settings");
        root.append(&categories);
        root.append(&stack);
        Self {
            root,
            network,
            audio,
            commands,
            last_audio: RefCell::new(Availability::Pending),
            last_network: RefCell::new(Availability::Pending),
            last_bluetooth: RefCell::new(Availability::Pending),
            _appearance: appearance,
            _display: display,
            _system: system,
        }
    }

    pub fn widget(&self) -> &Widget {
        self.root.upcast_ref()
    }

    pub fn handle_event(&self, event: &Event) {
        match event {
            Event::Audio(audio) if *self.last_audio.borrow() != *audio => {
                self.last_audio.replace(audio.clone());
                audio::render(&self.audio, audio, &self.commands);
            }
            Event::Network(network) if *self.last_network.borrow() != *network => {
                self.last_network.replace(network.clone());
                self.network.show_network(network);
            }
            Event::Bluetooth(bluetooth) if *self.last_bluetooth.borrow() != *bluetooth => {
                self.last_bluetooth.replace(bluetooth.clone());
                self.network.show_bluetooth(bluetooth);
            }
            _ => {}
        }
    }
}
