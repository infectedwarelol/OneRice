use crate::rows;
use async_channel::Sender;
use gtk4::prelude::*;
use gtk4::{PasswordEntry, Widget};
use onerice_core::service::{AccessPoint, Availability, Bluetooth, Command, Network, Secret, Wifi};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub struct NetworkSection {
    pub container: gtk4::Box,
    network: gtk4::Box,
    bluetooth: gtk4::Box,
    prompt: gtk4::Box,
    prompt_title: gtk4::Label,
    password: PasswordEntry,
    target: RefCell<Option<String>>,
    commands: Sender<Command>,
    this: Weak<Self>,
}

impl NetworkSection {
    pub fn new(commands: Sender<Command>) -> Rc<Self> {
        let section = Rc::new_cyclic(|this: &Weak<Self>| {
            let prompt = rows::section();
            prompt.add_css_class("settings-prompt");
            prompt.set_visible(false);
            let prompt_title = rows::heading("");
            let password = PasswordEntry::builder().show_peek_icon(true).build();
            password.set_widget_name("wifi-password");
            let submit = this.clone();
            password.connect_activate(move |_| {
                if let Some(section) = submit.upgrade() {
                    section.connect_secured();
                }
            });
            prompt.append(&prompt_title);
            prompt.append(&password);
            let submit = this.clone();
            prompt.append(&rows::row("wifi-connect", "Connect", "", move || {
                if let Some(section) = submit.upgrade() {
                    section.connect_secured();
                }
            }));
            let cancel = this.clone();
            prompt.append(&rows::row("wifi-cancel", "Cancel", "", move || {
                if let Some(section) = cancel.upgrade() {
                    section.close_prompt();
                }
            }));
            let network = rows::section();
            let bluetooth = rows::section();
            let container = rows::section();
            container.append(&prompt);
            container.append(&network);
            container.append(&bluetooth);
            Self {
                container,
                network,
                bluetooth,
                prompt,
                prompt_title,
                password,
                target: RefCell::new(None),
                commands,
                this: this.clone(),
            }
        });
        section.show_network(&Availability::Pending);
        section.show_bluetooth(&Availability::Pending);
        section
    }

    fn sender(&self, command: Command) -> impl Fn() + 'static {
        let commands = self.commands.clone();
        move || {
            let _ = commands.try_send(command.clone());
        }
    }

    pub fn show_network(&self, network: &Availability<Network>) {
        let mut children: Vec<Widget> = vec![rows::heading("Network").upcast()];
        match network {
            Availability::Pending => children.push(rows::note("Reading network state").upcast()),
            Availability::Unavailable(reason) => {
                children.push(rows::note(&format!("Network unavailable: {reason}")).upcast());
            }
            Availability::Ready(network) => {
                children.push(
                    rows::information(
                        network.connection.as_deref().unwrap_or("Not connected"),
                        if network.online { "Online" } else { "Offline" },
                    )
                    .upcast(),
                );
                children.push(rows::heading("Wi-Fi").upcast());
                match &network.wifi {
                    Availability::Pending => {
                        children.push(rows::note("Looking for a Wi-Fi adapter").upcast());
                    }
                    Availability::Unavailable(reason) => {
                        children.push(rows::note(&format!("Wi-Fi unavailable: {reason}")).upcast());
                    }
                    Availability::Ready(wifi) => self.append_wifi(wifi, &mut children),
                }
            }
        }
        rows::refill(&self.network, children);
    }

    fn append_wifi(&self, wifi: &Wifi, children: &mut Vec<Widget>) {
        children.push(
            rows::row(
                "wifi",
                "Wi-Fi",
                if wifi.enabled { "On" } else { "Off" },
                self.sender(Command::SetWifiEnabled(!wifi.enabled)),
            )
            .upcast(),
        );
        if !wifi.enabled {
            return;
        }
        children.push(
            rows::row(
                "scan",
                "Search for networks",
                "",
                self.sender(Command::ScanWifi),
            )
            .upcast(),
        );
        for access_point in &wifi.access_points {
            let state = if access_point.active {
                "Connected, select to disconnect".to_owned()
            } else {
                format!(
                    "{}{}%",
                    if access_point.secured {
                        "Secured, "
                    } else {
                        ""
                    },
                    access_point.strength
                )
            };
            let this = self.this.clone();
            let selected = access_point.clone();
            children.push(
                rows::row(
                    &format!("wifi-{}", access_point.ssid),
                    &access_point.ssid,
                    &state,
                    move || {
                        if let Some(section) = this.upgrade() {
                            section.select(&selected);
                        }
                    },
                )
                .upcast(),
            );
        }
    }

    fn select(&self, access_point: &AccessPoint) {
        if access_point.active {
            let _ = self.commands.try_send(Command::DisconnectWifi);
        } else if access_point.secured && !access_point.saved {
            self.target.replace(Some(access_point.ssid.clone()));
            self.prompt_title
                .set_text(&format!("Password for {}", access_point.ssid));
            self.password.set_text("");
            self.prompt.set_visible(true);
            self.password.grab_focus();
        } else {
            let _ = self.commands.try_send(Command::ConnectWifi {
                ssid: access_point.ssid.clone(),
                password: None,
            });
        }
    }

    fn connect_secured(&self) {
        let password = self.password.text();
        if password.is_empty() {
            self.password.grab_focus();
            return;
        }
        if let Some(ssid) = self.target.take() {
            let _ = self.commands.try_send(Command::ConnectWifi {
                ssid,
                password: Some(Secret::new(password)),
            });
        }
        self.close_prompt();
    }

    fn close_prompt(&self) {
        self.target.take();
        self.password.set_text("");
        self.network.child_focus(gtk4::DirectionType::TabForward);
        self.prompt.set_visible(false);
    }

    pub fn show_bluetooth(&self, bluetooth: &Availability<Bluetooth>) {
        let mut children: Vec<Widget> = vec![rows::heading("Bluetooth").upcast()];
        match bluetooth {
            Availability::Pending => {
                children.push(rows::note("Looking for a Bluetooth adapter").upcast());
            }
            Availability::Unavailable(reason) => {
                children.push(rows::note(&format!("Bluetooth unavailable: {reason}")).upcast());
            }
            Availability::Ready(bluetooth) => {
                children.push(
                    rows::row(
                        "bluetooth",
                        "Bluetooth",
                        if bluetooth.powered { "On" } else { "Off" },
                        self.sender(Command::SetBluetoothPowered(!bluetooth.powered)),
                    )
                    .upcast(),
                );
                if bluetooth.powered {
                    children.push(
                        rows::row(
                            "discover",
                            "Search for devices",
                            if bluetooth.discovering {
                                "Searching, select to stop"
                            } else {
                                ""
                            },
                            self.sender(Command::SetBluetoothDiscovery(!bluetooth.discovering)),
                        )
                        .upcast(),
                    );
                    for device in &bluetooth.devices {
                        let address = device.address.clone();
                        let (state, command) = if device.connected {
                            (
                                "Connected, select to disconnect",
                                Command::DisconnectBluetooth(address),
                            )
                        } else if device.paired {
                            ("Paired", Command::ConnectBluetooth(address))
                        } else {
                            ("Select to pair", Command::PairBluetooth(address))
                        };
                        children.push(
                            rows::row(
                                &format!("device-{}", device.address),
                                &device.name,
                                state,
                                self.sender(command),
                            )
                            .upcast(),
                        );
                    }
                }
            }
        }
        rows::refill(&self.bluetooth, children);
    }
}
