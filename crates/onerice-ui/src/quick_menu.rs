use crate::context::{Context, Topic};
use crate::glyph::Glyph;
use crate::overlay::Placement;
use crate::profile_page::connectivity;
use crate::widgets::{
    Row, activity, button, clear, column, glyph_button, label, line, name_control, panel_header,
    paragraph, ready_or_explain, row, scroller, small_glyph,
};
use crate::{navigation, theme};
use gtk4::prelude::*;
use gtk4::{Align, Label, PasswordEntry, Scale, Widget, glib};
use onerice_core::service::{
    AccessPoint, Audio, Availability, Bluetooth, BluetoothDevice, Command, Network, Secret, Wifi,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const QUICK_PANEL: &str = "quick";
const WIFI_PANEL: &str = "wifi";
const BLUETOOTH_PANEL: &str = "bluetooth";
const OUTPUT_PANEL: &str = "output";
const PASSWORD_PANEL: &str = "password";
const SEND_INTERVAL: Duration = Duration::from_millis(60);
const SETTLE_TIME: Duration = Duration::from_millis(500);
const BUSY_LIMIT: Duration = Duration::from_secs(45);
const SHORTEST_PASSWORD: usize = 8;

type Refresh = fn(&Rc<QuickMenu>);

struct Slider {
    title: &'static str,
    layout: gtk4::Box,
    controls: gtk4::Box,
    explanation: gtk4::Box,
    value: Label,
    scale: Scale,
    updating: Cell<bool>,
    changed_at: Cell<Option<Instant>>,
    scheduled: Cell<bool>,
}

impl Slider {
    fn new(title: &'static str, lowest: f64, apply: impl Fn(u8) + 'static) -> Rc<Self> {
        let scale = Scale::with_range(gtk4::Orientation::Horizontal, lowest, 100.0, 1.0);
        scale.set_draw_value(false);
        scale.set_hexpand(true);
        scale.set_widget_name(title);
        name_control(&scale, title);
        let value = label("", &["muted"]);
        let heading = line(theme::SPACE_MEDIUM);
        let name = label(title, &[]);
        name.set_hexpand(true);
        heading.append(&name);
        heading.append(&value);
        let controls = line(theme::SPACE_MEDIUM);
        controls.append(&scale);
        let explanation = column(0);
        let layout = column(theme::SPACE_SMALL);
        layout.append(&heading);
        layout.append(&controls);
        layout.append(&explanation);
        let slider = Rc::new(Self {
            title,
            layout,
            controls,
            explanation,
            value,
            scale: scale.clone(),
            updating: Cell::new(false),
            changed_at: Cell::new(None),
            scheduled: Cell::new(false),
        });
        let owner = Rc::downgrade(&slider);
        let apply = Rc::new(apply);
        scale.connect_value_changed(move |scale| {
            let Some(slider) = owner.upgrade() else {
                return;
            };
            slider.value.set_text(&format!("{:.0}%", scale.value()));
            if slider.updating.get() {
                return;
            }
            slider.changed_at.set(Some(Instant::now()));
            if slider.scheduled.replace(true) {
                return;
            }
            let apply = apply.clone();
            glib::timeout_add_local_once(SEND_INTERVAL, move || {
                slider.scheduled.set(false);
                apply(slider.scale.value().round().clamp(0.0, 100.0) as u8);
            });
        });
        slider
    }

    fn show(&self, level: &Availability<u8>, glyph: Glyph) -> bool {
        clear(&self.explanation);
        let pending = format!("Reading {}", self.title.to_lowercase());
        let level = ready_or_explain(&self.explanation, level, &pending, glyph);
        self.controls.set_visible(level.is_some());
        self.value.set_visible(level.is_some());
        let Some(level) = level else {
            return true;
        };
        let settled = self
            .changed_at
            .get()
            .is_none_or(|changed| changed.elapsed() >= SETTLE_TIME);
        if settled {
            self.updating.set(true);
            self.scale.set_value(f64::from(*level));
            self.value.set_text(&format!("{level}%"));
            self.updating.set(false);
        }
        settled
    }
}

pub struct QuickMenu {
    context: Rc<Context>,
    main: gtk4::Box,
    rows: gtk4::Box,
    volume: Rc<Slider>,
    mute: gtk4::Box,
    brightness: Rc<Slider>,
    wifi: gtk4::Box,
    bluetooth: gtk4::Box,
    outputs: gtk4::Box,
    wifi_panel: gtk4::Box,
    bluetooth_panel: gtk4::Box,
    output_panel: gtk4::Box,
    busy: RefCell<Option<String>>,
    busy_ticket: Cell<u64>,
    open_notifications: Box<dyn Fn()>,
}

fn side_panel(title: &str, content: &gtk4::Box) -> gtk4::Box {
    for set_margin in [
        gtk4::Box::set_margin_start as fn(&gtk4::Box, i32),
        gtk4::Box::set_margin_end,
        gtk4::Box::set_margin_top,
        gtk4::Box::set_margin_bottom,
    ] {
        set_margin(content, theme::SPACE_SMALL);
    }
    content.set_margin_end(theme::SPACE_MEDIUM);
    let panel = column(theme::SPACE_MEDIUM);
    panel.set_size_request(theme::SIDE_PANEL_WIDTH, -1);
    panel.append(&panel_header(title));
    panel.append(&scroller(content));
    panel
}

fn state_text(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

fn toggle_row(title: &str, on: bool, clicked: impl Fn() + 'static) -> gtk4::Button {
    let state = label(state_text(on), &[if on { "key" } else { "muted" }]);
    state.set_valign(Align::Center);
    row(
        title,
        Row {
            glyph: None,
            title,
            subtitle: None,
            trailing: Some(state.upcast()),
        },
        clicked,
    )
}

fn wifi_summary(network: &Availability<Network>) -> String {
    match network {
        Availability::Ready(Network {
            wifi: Availability::Unavailable(reason),
            connection: None,
            ..
        }) => reason.clone(),
        _ => connectivity(network).1,
    }
}

fn bluetooth_summary(bluetooth: &Availability<Bluetooth>) -> String {
    match bluetooth {
        Availability::Pending => "Checking".to_owned(),
        Availability::Unavailable(reason) => reason.clone(),
        Availability::Ready(bluetooth) if !bluetooth.powered => "Off".to_owned(),
        Availability::Ready(bluetooth) => {
            let connected: Vec<&str> = bluetooth
                .devices
                .iter()
                .filter(|device| device.connected)
                .map(|device| device.name.as_str())
                .collect();
            if connected.is_empty() {
                "On, nothing connected".to_owned()
            } else {
                connected.join(", ")
            }
        }
    }
}

fn output_summary(audio: &Availability<Audio>) -> String {
    match audio {
        Availability::Pending => "Checking".to_owned(),
        Availability::Unavailable(reason) => reason.clone(),
        Availability::Ready(audio) => audio
            .outputs
            .iter()
            .find(|output| output.active)
            .map_or_else(
                || "No output selected".to_owned(),
                |output| output.name.clone(),
            ),
    }
}

fn access_point_summary(point: &AccessPoint) -> String {
    let state = match (point.active, point.saved, point.secured) {
        (true, _, _) => "Connected, select to disconnect",
        (_, true, _) => "Saved",
        (_, _, true) => "Needs a password",
        _ => "Open network",
    };
    format!("{state}, signal {}%", point.strength.min(100))
}

fn device_change(device: &BluetoothDevice) -> (&'static str, Command) {
    let address = device.address.clone();
    if device.connected {
        (
            "Connected, select to disconnect",
            Command::DisconnectBluetooth(address),
        )
    } else if device.paired {
        ("Paired", Command::ConnectBluetooth(address))
    } else {
        ("Select to pair", Command::PairBluetooth(address))
    }
}

impl QuickMenu {
    pub fn new(context: &Rc<Context>, open_notifications: impl Fn() + 'static) -> Rc<Self> {
        let commands = context.clone();
        let volume = Slider::new("Volume", 0.0, move |level| {
            commands.send(Command::SetVolume(level));
        });
        let commands = context.clone();
        let brightness = Slider::new("Brightness", 1.0, move |level| {
            commands.send(Command::SetBrightness(level));
        });
        let mute = column(0);
        volume.controls.prepend(&mute);
        let rows = column(theme::SPACE_SMALL);
        let content = column(theme::SPACE_LARGE);
        content.append(&volume.layout);
        content.append(&brightness.layout);
        content.append(&rows);
        let wifi = column(theme::SPACE_SMALL);
        let bluetooth = column(theme::SPACE_SMALL);
        let outputs = column(theme::SPACE_SMALL);
        let menu = Rc::new(Self {
            context: context.clone(),
            main: side_panel("Quick menu", &content),
            rows,
            volume,
            mute,
            brightness,
            wifi_panel: side_panel("Wi-Fi", &wifi),
            bluetooth_panel: side_panel("Bluetooth", &bluetooth),
            output_panel: side_panel("Sound output", &outputs),
            wifi,
            bluetooth,
            outputs,
            busy: RefCell::default(),
            busy_ticket: Cell::new(0),
            open_notifications: Box::new(open_notifications),
        });
        menu.connect();
        for refresh in [
            Self::refresh_rows as Refresh,
            Self::refresh_audio,
            Self::refresh_brightness,
            Self::refresh_wifi,
            Self::refresh_bluetooth,
        ] {
            refresh(&menu);
        }
        menu
    }

    fn connect(self: &Rc<Self>) {
        let owner = Rc::downgrade(self);
        self.context.subscribe(move |topic| {
            let Some(menu) = owner.upgrade() else {
                return;
            };
            match topic {
                Topic::Network => {
                    menu.settle_wifi();
                    menu.refresh_wifi();
                    menu.refresh_rows();
                }
                Topic::Bluetooth => {
                    menu.settle_bluetooth();
                    menu.refresh_bluetooth();
                    menu.refresh_rows();
                }
                Topic::Audio => {
                    menu.refresh_audio();
                    menu.refresh_rows();
                }
                Topic::Brightness => menu.refresh_brightness(),
                Topic::DoNotDisturb | Topic::Notifications => menu.refresh_rows(),
                Topic::Notice(_) => menu.set_busy(None),
                _ => {}
            }
        });
        let owner = Rc::downgrade(self);
        self.wifi_panel.connect_map(move |_| {
            if let Some(menu) = owner.upgrade()
                && menu.read_wifi(|wifi| wifi.enabled) == Some(true)
            {
                menu.context.send(Command::ScanWifi);
            }
        });
        let owner = Rc::downgrade(self);
        self.bluetooth_panel.connect_map(move |_| {
            if let Some(menu) = owner.upgrade()
                && menu.read_bluetooth(|bluetooth| bluetooth.powered && !bluetooth.discovering)
                    == Some(true)
            {
                menu.context.send(Command::SetBluetoothDiscovery(true));
            }
        });
        let owner = Rc::downgrade(self);
        self.bluetooth_panel.connect_unmap(move |_| {
            if let Some(menu) = owner.upgrade()
                && menu.read_bluetooth(|bluetooth| bluetooth.powered) == Some(true)
            {
                menu.context.send(Command::SetBluetoothDiscovery(false));
            }
        });
    }

    fn read_wifi<T>(&self, read: impl FnOnce(&Wifi) -> T) -> Option<T> {
        match &*self.context.network.borrow() {
            Availability::Ready(Network {
                wifi: Availability::Ready(wifi),
                ..
            }) => Some(read(wifi)),
            _ => None,
        }
    }

    fn read_bluetooth<T>(&self, read: impl FnOnce(&Bluetooth) -> T) -> Option<T> {
        match &*self.context.bluetooth.borrow() {
            Availability::Ready(bluetooth) => Some(read(bluetooth)),
            _ => None,
        }
    }

    pub fn open(&self) {
        self.context
            .overlay
            .open(QUICK_PANEL, &self.main, Placement::Side);
    }

    pub fn open_wifi(&self) {
        self.context
            .overlay
            .open(WIFI_PANEL, &self.wifi_panel, Placement::Side);
    }

    pub fn open_bluetooth(&self) {
        self.context
            .overlay
            .open(BLUETOOTH_PANEL, &self.bluetooth_panel, Placement::Side);
    }

    pub fn open_outputs(&self) {
        self.context
            .overlay
            .open(OUTPUT_PANEL, &self.output_panel, Placement::Side);
    }

    fn set_busy(self: &Rc<Self>, key: Option<String>) {
        if *self.busy.borrow() == key {
            return;
        }
        let ticket = self.busy_ticket.get() + 1;
        self.busy_ticket.set(ticket);
        let waiting = key.is_some();
        self.busy.replace(key);
        self.refresh_wifi();
        self.refresh_bluetooth();
        if waiting {
            let owner = Rc::downgrade(self);
            glib::timeout_add_local_once(BUSY_LIMIT, move || {
                if let Some(menu) = owner.upgrade()
                    && menu.busy_ticket.get() == ticket
                {
                    menu.set_busy(None);
                }
            });
        }
    }

    fn is_busy(&self, key: &str) -> bool {
        self.busy.borrow().as_deref() == Some(key)
    }

    fn settle_wifi(self: &Rc<Self>) {
        let connected = self.read_wifi(|wifi| {
            wifi.access_points
                .iter()
                .any(|point| point.active && self.is_busy(&point.ssid))
        });
        if connected == Some(true) {
            self.set_busy(None);
        }
    }

    fn settle_bluetooth(self: &Rc<Self>) {
        let connected = self.read_bluetooth(|bluetooth| {
            bluetooth
                .devices
                .iter()
                .any(|device| device.connected && self.is_busy(&device.address))
        });
        if connected == Some(true) {
            self.set_busy(None);
        }
    }

    fn navigation_row(
        self: &Rc<Self>,
        glyph: Glyph,
        title: &str,
        summary: &str,
        open: impl Fn(&Self) + 'static,
    ) -> gtk4::Button {
        let owner = Rc::downgrade(self);
        row(
            title,
            Row {
                glyph: Some(glyph),
                title,
                subtitle: Some(summary),
                trailing: Some(small_glyph(Glyph::Forward)),
            },
            move || {
                if let Some(menu) = owner.upgrade() {
                    open(&menu);
                }
            },
        )
    }

    fn refresh_rows(self: &Rc<Self>) {
        navigation::rebuild_keeping_focus(&self.rows, || {
            clear(&self.rows);
            let (network_glyph, _) = connectivity(&self.context.network.borrow());
            let wifi = wifi_summary(&self.context.network.borrow());
            let bluetooth = bluetooth_summary(&self.context.bluetooth.borrow());
            let output = output_summary(&self.context.audio.borrow());
            let notifications = match self.context.notifications.borrow().len() {
                0 => "None".to_owned(),
                count => format!("{count} waiting"),
            };
            let quiet = self.context.state.borrow().do_not_disturb;
            self.rows
                .append(&self.navigation_row(network_glyph, "Wi-Fi", &wifi, Self::open_wifi));
            self.rows.append(&self.navigation_row(
                Glyph::Bluetooth,
                "Bluetooth",
                &bluetooth,
                Self::open_bluetooth,
            ));
            self.rows.append(&self.navigation_row(
                Glyph::Output,
                "Sound output",
                &output,
                Self::open_outputs,
            ));
            self.rows.append(&self.navigation_row(
                Glyph::Bell,
                "Notifications",
                &notifications,
                |menu| (menu.open_notifications)(),
            ));
            let context = self.context.clone();
            self.rows
                .append(&toggle_row("Do not disturb", quiet, move || {
                    context.toggle_do_not_disturb();
                }));
            self.rows.append(&self.navigation_row(
                Glyph::Power,
                "Power",
                "Sleep, restart, shut down or log out",
                |menu| crate::power_panel::open(&menu.context),
            ));
        });
    }

    fn refresh_audio(self: &Rc<Self>) {
        let audio = self.context.audio.borrow().clone();
        let level = match &audio {
            Availability::Ready(audio) => Availability::Ready(audio.volume_percent.min(100)),
            Availability::Pending => Availability::Pending,
            Availability::Unavailable(reason) => Availability::Unavailable(reason.clone()),
        };
        if !self.volume.show(&level, Glyph::Muted) {
            let owner = Rc::downgrade(self);
            glib::timeout_add_local_once(SETTLE_TIME, move || {
                if let Some(menu) = owner.upgrade() {
                    menu.refresh_audio();
                }
            });
        }
        let muted = matches!(&audio, Availability::Ready(audio) if audio.muted);
        navigation::rebuild_keeping_focus(&self.mute, || {
            clear(&self.mute);
            let context = self.context.clone();
            let (glyph, name) = if muted {
                (Glyph::Muted, "Unmute")
            } else {
                (Glyph::Volume, "Mute")
            };
            let toggle = glyph_button(glyph, name, move || {
                context.send(Command::SetMuted(!muted));
            });
            self.mute.append(&toggle);
        });
        navigation::rebuild_keeping_focus(&self.outputs, || {
            clear(&self.outputs);
            let Some(audio) =
                ready_or_explain(&self.outputs, &audio, "Looking for outputs", Glyph::Muted)
            else {
                return;
            };
            if audio.outputs.is_empty() {
                self.outputs
                    .append(&label("No sound output was found.", &["muted"]));
            }
            for output in &audio.outputs {
                let context = self.context.clone();
                let id = output.id;
                self.outputs.append(&row(
                    &format!("output:{id}"),
                    Row {
                        glyph: Some(Glyph::Output),
                        title: &output.name,
                        subtitle: None,
                        trailing: output.active.then(|| small_glyph(Glyph::Check)),
                    },
                    move || context.send(Command::SelectOutput(id)),
                ));
            }
        });
    }

    fn refresh_brightness(self: &Rc<Self>) {
        let level = self.context.brightness.borrow().clone();
        if !self.brightness.show(&level, Glyph::Brightness) {
            let owner = Rc::downgrade(self);
            glib::timeout_add_local_once(SETTLE_TIME, move || {
                if let Some(menu) = owner.upgrade() {
                    menu.refresh_brightness();
                }
            });
        }
    }

    fn refresh_wifi(self: &Rc<Self>) {
        let network = self.context.network.borrow().clone();
        navigation::rebuild_keeping_focus(&self.wifi, || {
            clear(&self.wifi);
            let pending = "Looking for networks";
            let Some(network) = ready_or_explain(&self.wifi, &network, pending, Glyph::WifiOff)
            else {
                return;
            };
            let Some(wifi) = ready_or_explain(&self.wifi, &network.wifi, pending, Glyph::WifiOff)
            else {
                return;
            };
            let context = self.context.clone();
            let enabled = wifi.enabled;
            self.wifi.append(&toggle_row("Wi-Fi", enabled, move || {
                context.send(Command::SetWifiEnabled(!enabled));
            }));
            if !enabled {
                return;
            }
            let context = self.context.clone();
            self.wifi.append(&row(
                "scan",
                Row {
                    glyph: None,
                    title: "Search again",
                    subtitle: None,
                    trailing: Some(small_glyph(Glyph::Search)),
                },
                move || context.send(Command::ScanWifi),
            ));
            if wifi.access_points.is_empty() {
                self.wifi
                    .append(&label("No networks are in range.", &["muted"]));
            }
            for point in &wifi.access_points {
                self.wifi.append(&self.access_point_row(point));
            }
        });
    }

    fn access_point_row(self: &Rc<Self>, point: &AccessPoint) -> gtk4::Button {
        let busy = self.is_busy(&point.ssid);
        let summary = if busy {
            "Connecting".to_owned()
        } else {
            access_point_summary(point)
        };
        let trailing: Option<Widget> = if busy {
            Some(activity().upcast())
        } else if point.active {
            Some(small_glyph(Glyph::Check))
        } else {
            point.secured.then(|| small_glyph(Glyph::Lock))
        };
        let owner = Rc::downgrade(self);
        let selected = point.clone();
        row(
            &format!("network:{}", point.ssid),
            Row {
                glyph: None,
                title: &point.ssid,
                subtitle: Some(&summary),
                trailing,
            },
            move || {
                let Some(menu) = owner.upgrade() else {
                    return;
                };
                if selected.active {
                    menu.context.send(Command::DisconnectWifi);
                } else if selected.secured && !selected.saved {
                    menu.ask_password(&selected.ssid);
                } else {
                    menu.connect_wifi(&selected.ssid, None);
                }
            },
        )
    }

    fn connect_wifi(self: &Rc<Self>, ssid: &str, password: Option<String>) {
        self.set_busy(Some(ssid.to_owned()));
        self.context.send(Command::ConnectWifi {
            ssid: ssid.to_owned(),
            password: password.map(Secret::new),
        });
    }

    fn ask_password(self: &Rc<Self>, ssid: &str) {
        let panel = column(theme::SPACE_MEDIUM);
        panel.set_size_request(theme::DIALOG_WIDTH, -1);
        panel.append(&panel_header("Wi-Fi password"));
        panel.append(&paragraph(&format!("For {ssid}"), &["muted"]));
        let entry = PasswordEntry::builder().show_peek_icon(false).build();
        name_control(&entry, "Password");
        panel.append(&entry);
        let hint = paragraph("At least 8 characters.", &["muted", "small"]);
        panel.append(&hint);

        let owner = Rc::downgrade(self);
        let network = ssid.to_owned();
        let password = entry.clone();
        let submit = Rc::new(move || {
            let text = password.text().to_string();
            if text.chars().count() < SHORTEST_PASSWORD {
                hint.add_css_class("danger-text");
                password.grab_focus();
                password.set_position(-1);
                return;
            }
            if let Some(menu) = owner.upgrade() {
                menu.context.overlay.close(PASSWORD_PANEL);
                menu.connect_wifi(&network, Some(text));
            }
        });
        let entered = submit.clone();
        entry.connect_activate(move |_| entered());
        let actions = line(theme::SPACE_MEDIUM);
        actions.set_halign(Align::End);
        let shown = entry.clone();
        actions.append(&button("Show password", &[], move || {
            if let Some(text) = shown.delegate().and_downcast::<gtk4::Text>() {
                text.set_visibility(!text.property::<bool>("visibility"));
            }
        }));
        let overlay = Rc::downgrade(&self.context.overlay);
        actions.append(&button("Cancel", &[], move || {
            if let Some(overlay) = overlay.upgrade() {
                overlay.close(PASSWORD_PANEL);
            }
        }));
        actions.append(&button("Connect", &["primary"], move || submit()));
        panel.append(&actions);
        self.context
            .overlay
            .open(PASSWORD_PANEL, &panel, Placement::Center);
    }

    fn refresh_bluetooth(self: &Rc<Self>) {
        let bluetooth = self.context.bluetooth.borrow().clone();
        navigation::rebuild_keeping_focus(&self.bluetooth, || {
            clear(&self.bluetooth);
            let Some(bluetooth) = ready_or_explain(
                &self.bluetooth,
                &bluetooth,
                "Looking for Bluetooth",
                Glyph::Bluetooth,
            ) else {
                return;
            };
            let context = self.context.clone();
            let powered = bluetooth.powered;
            self.bluetooth
                .append(&toggle_row("Bluetooth", powered, move || {
                    context.send(Command::SetBluetoothPowered(!powered));
                }));
            if !powered {
                return;
            }
            let context = self.context.clone();
            let discovering = bluetooth.discovering;
            self.bluetooth
                .append(&toggle_row("Search for devices", discovering, move || {
                    context.send(Command::SetBluetoothDiscovery(!discovering));
                }));
            if bluetooth.devices.is_empty() {
                self.bluetooth
                    .append(&label("No devices were found yet.", &["muted"]));
            }
            for device in &bluetooth.devices {
                self.bluetooth.append(&self.device_row(device));
            }
        });
    }

    fn device_row(self: &Rc<Self>, device: &BluetoothDevice) -> gtk4::Button {
        let (summary, command) = device_change(device);
        let busy = self.is_busy(&device.address);
        let trailing: Option<Widget> = if busy {
            Some(activity().upcast())
        } else {
            device.connected.then(|| small_glyph(Glyph::Check))
        };
        let owner = Rc::downgrade(self);
        let address = device.address.clone();
        let connected = device.connected;
        row(
            &format!("device:{address}"),
            Row {
                glyph: None,
                title: if device.name.is_empty() {
                    &device.address
                } else {
                    &device.name
                },
                subtitle: Some(if busy { "Connecting" } else { summary }),
                trailing,
            },
            move || {
                if let Some(menu) = owner.upgrade() {
                    if !connected {
                        menu.set_busy(Some(address.clone()));
                    }
                    menu.context.send(command.clone());
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_explain_missing_services() {
        assert_eq!(
            bluetooth_summary(&Availability::Unavailable("No adapter".to_owned())),
            "No adapter"
        );
        let network = Availability::Ready(Network {
            online: false,
            connection: None,
            wifi: Availability::Unavailable("No Wi-Fi card".to_owned()),
        });
        assert_eq!(wifi_summary(&network), "No Wi-Fi card");
    }

    #[test]
    fn devices_offer_the_right_change() {
        let device = |paired, connected| BluetoothDevice {
            address: "AA".to_owned(),
            name: "Pad".to_owned(),
            paired,
            connected,
        };
        let command = |paired, connected| device_change(&device(paired, connected)).1;
        assert_eq!(
            command(false, false),
            Command::PairBluetooth("AA".to_owned())
        );
        assert_eq!(
            command(true, false),
            Command::ConnectBluetooth("AA".to_owned())
        );
        assert_eq!(
            command(true, true),
            Command::DisconnectBluetooth("AA".to_owned())
        );
    }
}
