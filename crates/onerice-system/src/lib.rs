mod audio;
mod backlight;
mod bluetooth;
mod controller;
mod dbus;
mod events;
mod games;
mod hyprland;
mod library;
mod network;
mod notifications;
mod power;
mod process;
mod store;
mod switcher;
#[cfg(test)]
mod testing;
mod text;

use async_channel::{Receiver, Sender};
use events::Events;
use games::Games;
use onerice_core::config::Config;
use onerice_core::service::{Command, Event};
use std::future::Future;
use std::io;
use std::thread;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinSet;

pub struct Services {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
}

struct Routes {
    library: UnboundedSender<Command>,
    network: UnboundedSender<Command>,
    bluetooth: UnboundedSender<Command>,
    audio: UnboundedSender<Command>,
    brightness: UnboundedSender<Command>,
    store: UnboundedSender<Command>,
    notifications: UnboundedSender<Command>,
    switcher: UnboundedSender<Command>,
}

impl Routes {
    fn target(&self, command: &Command) -> Option<&UnboundedSender<Command>> {
        Some(match command {
            Command::RefreshLibrary | Command::Launch(_) | Command::UninstallEntry(_) => {
                &self.library
            }
            Command::SetWifiEnabled(_)
            | Command::ScanWifi
            | Command::ConnectWifi { .. }
            | Command::DisconnectWifi => &self.network,
            Command::SetBluetoothPowered(_)
            | Command::SetBluetoothDiscovery(_)
            | Command::PairBluetooth(_)
            | Command::ConnectBluetooth(_)
            | Command::DisconnectBluetooth(_) => &self.bluetooth,
            Command::SetVolume(_) | Command::SetMuted(_) | Command::SelectOutput(_) => &self.audio,
            Command::SetBrightness(_) => &self.brightness,
            Command::BrowsePackages(_)
            | Command::SearchPackages { .. }
            | Command::LoadPackage(_)
            | Command::InstallPackage(_)
            | Command::RemovePackage(_) => &self.store,
            Command::DismissNotification(_) | Command::InvokeNotification { .. } => {
                &self.notifications
            }
            Command::FocusWindow(_) => &self.switcher,
            Command::Power(_) => return None,
        })
    }
}

fn spawn(
    services: &mut JoinSet<&'static str>,
    name: &'static str,
    service: impl Future<Output = ()> + Send + 'static,
) {
    services.spawn(async move {
        service.await;
        name
    });
}

async fn serve(overlay_button: String, commands: Receiver<Command>, events: Events) {
    let mut services = JoinSet::new();
    let games = Games::default();
    let (focused, game_focused) = watch::channel(false);
    let (library, library_commands) = unbounded_channel();
    let (network, network_commands) = unbounded_channel();
    let (bluetooth, bluetooth_commands) = unbounded_channel();
    let (audio, audio_commands) = unbounded_channel();
    let (brightness, brightness_commands) = unbounded_channel();
    let (store, store_commands) = unbounded_channel();
    let (notifications, notification_commands) = unbounded_channel();
    let (switcher, switcher_commands) = unbounded_channel();
    spawn(
        &mut services,
        "library",
        library::run(
            library_commands,
            store.clone(),
            games.clone(),
            events.clone(),
        ),
    );
    spawn(
        &mut services,
        "network",
        dbus::run(
            network::NetworkService::new(events.clone()),
            network_commands,
            events.clone(),
        ),
    );
    spawn(
        &mut services,
        "bluetooth",
        dbus::run(
            bluetooth::BluetoothService::new(events.clone()),
            bluetooth_commands,
            events.clone(),
        ),
    );
    spawn(
        &mut services,
        "audio",
        audio::run(audio_commands, events.clone()),
    );
    spawn(
        &mut services,
        "brightness",
        backlight::run(brightness_commands, events.clone()),
    );
    spawn(
        &mut services,
        "store",
        store::run(store_commands, events.clone()),
    );
    spawn(
        &mut services,
        "notifications",
        notifications::run(notification_commands, events.clone()),
    );
    spawn(
        &mut services,
        "controller",
        controller::run(overlay_button, game_focused, events.clone()),
    );
    spawn(
        &mut services,
        "focus",
        hyprland::watch_focus(games, focused),
    );
    spawn(
        &mut services,
        "switcher",
        switcher::run(switcher_commands, events.clone()),
    );
    let routes = Routes {
        library,
        network,
        bluetooth,
        audio,
        brightness,
        store,
        notifications,
        switcher,
    };
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Ok(command) = command else {
                    break;
                };
                if let Command::Power(action) = command {
                    tokio::spawn(power::run(power::SystemPower, action, events.clone()));
                } else if let Some(target) = routes.target(&command)
                    && target.send(command).is_err()
                {
                    events.error("This service has stopped");
                }
            }
            () = events.closed() => break,
            Some(finished) = services.join_next() => {
                if let Err(error) = finished && error.is_panic() {
                    events.error("A system service stopped unexpectedly");
                }
            }
        }
    }
    services.shutdown().await;
}

pub fn start(config: &Config) -> io::Result<Services> {
    let (command_sender, command_receiver) = async_channel::unbounded();
    let (event_sender, event_receiver) = async_channel::unbounded();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .thread_keep_alive(Duration::from_secs(1))
        .build()?;
    let overlay_button = config.input.overlay_button.clone();
    thread::Builder::new()
        .name("onerice-system".to_owned())
        .spawn(move || {
            runtime.block_on(serve(
                overlay_button,
                command_receiver,
                Events::new(event_sender),
            ));
            runtime.shutdown_timeout(Duration::from_secs(1));
        })?;
    Ok(Services {
        commands: command_sender,
        events: event_receiver,
    })
}
