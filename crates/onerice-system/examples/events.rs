use onerice_core::config::Config;
use onerice_core::service::{Command, Event, Package, PackageSource};
use std::io::BufRead;

fn source(name: &str) -> Option<PackageSource> {
    match name {
        "pacman" => Some(PackageSource::Pacman),
        "flathub" => Some(PackageSource::Flathub),
        "aur" => Some(PackageSource::Aur),
        _ => None,
    }
}

fn parse(line: &str) -> Option<Command> {
    let (name, value) = line.split_once(' ').unwrap_or((line, ""));
    Some(match name {
        "refresh" => Command::RefreshLibrary,
        "launch" => Command::Launch(value.to_owned()),
        "wifi" => Command::SetWifiEnabled(value.parse().ok()?),
        "connect" => {
            let (ssid, password) = value.split_once(' ').unwrap_or((value, ""));
            Command::ConnectWifi {
                ssid: ssid.to_owned(),
                password: (!password.is_empty())
                    .then(|| onerice_core::service::Secret::new(password)),
            }
        }
        "scan" => Command::ScanWifi,
        "volume" => Command::SetVolume(value.parse().ok()?),
        "mute" => Command::SetMuted(value.parse().ok()?),
        "output" => Command::SelectOutput(value.parse().ok()?),
        "brightness" => Command::SetBrightness(value.parse().ok()?),
        "discover" => Command::SetBluetoothDiscovery(value.parse().ok()?),
        "pair" => Command::PairBluetooth(value.to_owned()),
        "browse" => Command::BrowsePackages(source(value)?),
        "search" => Command::SearchPackages {
            request: 1,
            query: value.to_owned(),
        },
        "load" => {
            let (kind, id) = value.split_once(' ')?;
            Command::LoadPackage(Package {
                source: source(kind)?,
                id: id.to_owned(),
                name: id.to_owned(),
                version: String::new(),
                summary: String::new(),
                installed: false,
            })
        }
        "dismiss" => Command::DismissNotification(value.parse().ok()?),
        "invoke" => {
            let (id, key) = value.split_once(' ')?;
            Command::InvokeNotification {
                id: id.parse().ok()?,
                key: key.to_owned(),
            }
        }
        _ => return None,
    })
}

fn print(event: &Event) {
    match event {
        Event::Library(entries) => {
            println!("Library with {} entries", entries.len());
            for entry in entries {
                println!(
                    "  {} | {} | {:?} | removable {} | terminal {} | {:?}",
                    entry.id,
                    entry.name,
                    entry.kind,
                    entry.removable,
                    entry.terminal,
                    entry.command
                );
            }
        }
        Event::BrowseResults {
            source,
            packages: Ok(packages),
        }
        | Event::SearchResults {
            source,
            packages: Ok(packages),
            ..
        } => {
            println!("{source:?} returned {} packages", packages.len());
            for package in packages.iter().take(5) {
                println!("  {package:?}");
            }
        }
        other => println!("{other:?}"),
    }
}

fn main() -> std::io::Result<()> {
    let services = onerice_system::start(&Config::default())?;
    let commands = services.commands;
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line == "quit" {
                break;
            }
            match parse(&line) {
                Some(command) => {
                    let _ = commands.send_blocking(command);
                }
                None => eprintln!("unknown command {line}"),
            }
        }
    });
    while let Ok(event) = services.events.recv_blocking() {
        print(&event);
    }
    Ok(())
}
