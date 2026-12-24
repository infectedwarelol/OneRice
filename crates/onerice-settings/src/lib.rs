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
window.onerice .settings entry.password:focus-within { outline-color: @accent_focus; }
.settings-information:focus { outline: 3px solid @accent_focus; outline-offset: 2px; }
.settings-information { padding: 12px 18px; background: @surface_rail; }
.settings-prompt { background: @surface_rail; border-left: 4px solid @accent; padding: 8px 20px 20px 20px; }
"#;

struct SettingsStyle {
    provider: CssProvider,
}

impl SettingsStyle {
    fn install(display: &gdk::Display) -> Self {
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

    fn refresh_colors(&self) {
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

pub const SECTIONS: [(&str, &str, &str); 5] = [
    (
        "appearance",
        "Appearance",
        "theme accent color background wallpaper motion",
    ),
    (
        "display",
        "Display",
        "monitor screen resolution refresh rate scale",
    ),
    ("audio", "Audio", "sound volume mute speakers output"),
    (
        "network",
        "Network",
        "wifi wireless bluetooth internet connection",
    ),
    (
        "system",
        "System",
        "about version controller button memory kernel",
    ),
];

pub struct Settings {
    root: gtk4::Box,
    stack: Stack,
    buttons: Vec<Button>,
    style: Option<SettingsStyle>,
    applied: RefCell<Appearance>,
    network: Rc<NetworkSection>,
    audio: gtk4::Box,
    commands: Sender<Command>,
    last_audio: RefCell<Availability<Audio>>,
    last_network: RefCell<Availability<Network>>,
    last_bluetooth: RefCell<Availability<Bluetooth>>,
    appearance: Rc<AppearanceSection>,
    display: Rc<DisplaySection>,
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
        choose_background: Rc<dyn Fn()>,
        commands: Sender<Command>,
        changed: OnChange,
    ) -> Self {
        let appearance = AppearanceSection::new(
            config.appearance.clone(),
            choose_background,
            changed.clone(),
        );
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
        let contents = [
            &appearance.container,
            &display.container,
            &audio,
            &network.container,
            &system.container,
        ];
        let mut buttons = Vec::new();
        for ((name, title, _), content) in SECTIONS.into_iter().zip(contents) {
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
        for (index, (name, _, _)) in SECTIONS.into_iter().enumerate() {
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
            stack,
            buttons,
            style: gdk::Display::default().map(|display| SettingsStyle::install(&display)),
            applied: RefCell::new(config.appearance.clone()),
            network,
            audio,
            commands,
            last_audio: RefCell::new(Availability::Pending),
            last_network: RefCell::new(Availability::Pending),
            last_bluetooth: RefCell::new(Availability::Pending),
            appearance,
            display,
            _system: system,
        }
    }

    pub fn widget(&self) -> &Widget {
        self.root.upcast_ref()
    }

    pub fn show(&self, section: &str) {
        if let Some(index) = SECTIONS.iter().position(|(name, _, _)| *name == section) {
            select(&self.stack, &self.buttons, index, SECTIONS[index].0);
            self.buttons[index].grab_focus();
        }
    }

    pub fn sync(&self, config: &Config) {
        if *self.applied.borrow() == config.appearance {
            return;
        }
        self.applied.replace(config.appearance.clone());
        if let Some(style) = &self.style {
            style.refresh_colors();
        }
        self.appearance.sync(&config.appearance);
    }

    pub fn shutdown(&self) {
        self.display.shutdown();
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
