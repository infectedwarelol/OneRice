use gtk4::prelude::*;
use gtk4::{Application, gio, glib};
use onerice_core::config::{Config, State};
use onerice_core::focus::{Action, Direction};
use onerice_core::library::{Icon, Kind, LibraryEntry, Source};
use onerice_core::service::{
    AccessPoint, Audio, AudioOutput, Availability, Bluetooth, BluetoothDevice, Command, Event,
    JobState, Network, Notification, NotificationAction, Package, PackageDetails, PackageSource,
    Wifi,
};
use onerice_core::{paths, storage};
use onerice_ui::dashboard::{Dashboard, SettingShortcut, Surface};
use onerice_ui::persistence::Writer;
use std::io::BufRead;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const LIBRARY_SIZE: usize = 300;

fn library() -> Vec<LibraryEntry> {
    let mut entries: Vec<LibraryEntry> = gio::AppInfo::all()
        .into_iter()
        .filter(|application| application.should_show())
        .map(|application| LibraryEntry {
            id: format!("desktop:{}", application.id().unwrap_or_default()),
            name: application.name().to_string(),
            source: Source::Desktop,
            kind: Kind::App,
            icon: match application.icon().and_then(|icon| icon.to_string()) {
                Some(name) if name.starts_with('/') => Icon::File(PathBuf::from(name.as_str())),
                Some(name) => Icon::Named(name.to_string()),
                None => Icon::Missing,
            },
            artwork: None,
            command: Vec::new(),
            working_directory: None,
            terminal: false,
            removable: true,
        })
        .collect();
    let artwork = std::env::var_os("LAB_ARTWORK").map(PathBuf::from);
    let sources = [Source::Steam, Source::Lutris, Source::Heroic];
    let mut number = 1;
    while entries.len() < LIBRARY_SIZE {
        entries.push(LibraryEntry {
            id: format!("steam:{number}"),
            name: format!("Test Game {number:03} <b>&amp;</b>"),
            source: sources[number % sources.len()],
            kind: Kind::Game,
            icon: Icon::Named("applications-games".to_owned()),
            artwork: artwork.clone().filter(|_| number == 1),
            command: Vec::new(),
            working_directory: None,
            terminal: false,
            removable: number.is_multiple_of(2),
        });
        number += 1;
    }
    entries
}

fn ready() -> Vec<Event> {
    let point = |ssid: &str, strength, secured, saved, active| AccessPoint {
        ssid: ssid.to_owned(),
        strength,
        secured,
        saved,
        active,
    };
    let device = |address: &str, name: &str, paired, connected| BluetoothDevice {
        address: address.to_owned(),
        name: name.to_owned(),
        paired,
        connected,
    };
    let output = |id, name: &str, active| AudioOutput {
        id,
        name: name.to_owned(),
        active,
    };
    vec![
        Event::Network(Availability::Ready(Network {
            online: true,
            connection: Some("Test Home".to_owned()),
            wifi: Availability::Ready(Wifi {
                enabled: true,
                access_points: vec![
                    point("Test Home", 88, true, true, true),
                    point("Test <i>Cafe</i>", 61, false, false, false),
                    point("Test Office", 47, true, false, false),
                    point(
                        "Test network with a very long name that wraps",
                        20,
                        true,
                        true,
                        false,
                    ),
                ],
            }),
        })),
        Event::Bluetooth(Availability::Ready(Bluetooth {
            powered: true,
            discovering: false,
            devices: vec![
                device("AA:01", "Test Headphones", true, true),
                device("AA:02", "Test Controller", true, false),
                device("AA:03", "Test Keyboard", false, false),
            ],
        })),
        Event::Audio(Availability::Ready(Audio {
            volume_percent: 45,
            muted: false,
            outputs: vec![
                output(1, "Test Speakers", true),
                output(2, "Test Headphones", false),
            ],
        })),
        Event::Brightness(Availability::Ready(70)),
        Event::NotificationServer(Availability::Ready(())),
    ]
}

fn unavailable() -> Vec<Event> {
    let reason = |text: &str| text.to_owned();
    vec![
        Event::Network(Availability::Unavailable(reason(
            "NetworkManager is not running",
        ))),
        Event::Bluetooth(Availability::Unavailable(reason(
            "No Bluetooth adapter was found",
        ))),
        Event::Audio(Availability::Unavailable(reason("PipeWire is not running"))),
        Event::Brightness(Availability::Unavailable(reason(
            "This screen has no brightness control",
        ))),
        Event::NotificationServer(Availability::Unavailable(reason(
            "Another notification service is already running",
        ))),
    ]
}

fn notification(id: u32, critical: bool) -> Event {
    let action = |key: &str, label: &str| NotificationAction {
        key: key.to_owned(),
        label: label.to_owned(),
    };
    Event::NotificationReceived(Notification {
        id,
        application: "Test Mail".to_owned(),
        icon: String::new(),
        summary: format!("Test message {id} <b>not bold</b>"),
        body: "A longer body that has to wrap over more than one line and still stay inside the toast without pushing it wider.".to_owned(),
        critical,
        timeout_ms: Some(if critical { 0 } else { 4000 }),
        received_at: 1_782_000_000,
        actions: if id.is_multiple_of(2) {
            vec![action("reply", "Reply"), action("later", "Later")]
        } else {
            Vec::new()
        },
    })
}

fn packages(source: PackageSource, prefix: &str) -> Vec<Package> {
    (1..=60)
        .map(|number| Package {
            source,
            id: format!("{prefix}-{number}"),
            name: format!("{prefix}-{number}"),
            version: format!("1.{number}.0-1"),
            summary: format!("Test package {number} with a <summary> that is long enough to be cut at the end of its row when space runs out"),
            installed: number % 5 == 0,
        })
        .collect()
}

fn details(package: Package) -> PackageDetails {
    PackageDetails {
        description: format!(
            "Full description of {}. It explains what the package does in a few plain sentences.",
            package.name
        ),
        homepage: Some("https://example.org/project?a=1&b=2".to_owned()),
        build_script: (package.source == PackageSource::Aur).then(|| {
            (1..=90)
                .map(|number| format!("test_line_{number}=\"$pkgdir\" && echo <{number}>\n"))
                .collect()
        }),
        package,
    }
}

fn answers(command: Command) -> Vec<Event> {
    match command {
        Command::BrowsePackages(PackageSource::Flathub) => vec![Event::BrowseResults {
            source: PackageSource::Flathub,
            packages: Err("Flathub could not be reached".to_owned()),
        }],
        Command::BrowsePackages(source) => vec![Event::BrowseResults {
            source,
            packages: Ok(packages(source, "sample")),
        }],
        Command::SearchPackages { request, query } => [
            PackageSource::Pacman,
            PackageSource::Flathub,
            PackageSource::Aur,
        ]
        .map(|source| Event::SearchResults {
            request,
            source,
            packages: Ok(packages(source, &query)),
        })
        .into(),
        Command::LoadPackage(package) => vec![Event::PackageLoaded {
            source: package.source,
            id: package.id.clone(),
            details: Ok(details(package)),
        }],
        Command::InstallPackage(package) | Command::RemovePackage(package) => vec![
            Event::PackageJob {
                package: package.clone(),
                state: JobState::Running("Test step, nothing is changed".to_owned()),
            },
            Event::PackageJob {
                package,
                state: JobState::Succeeded,
            },
        ],
        Command::DismissNotification(id) => vec![Event::NotificationClosed(id)],
        _ => Vec::new(),
    }
}

fn action(name: &str) -> Option<Action> {
    Some(match name {
        "up" => Action::Move(Direction::Up),
        "down" => Action::Move(Direction::Down),
        "left" => Action::Move(Direction::Left),
        "right" => Action::Move(Direction::Right),
        "activate" => Action::Activate,
        "back" => Action::Back,
        "menu" => Action::Menu,
        "search" => Action::Search,
        "previous" => Action::PreviousPage,
        "next" => Action::NextPage,
        "overlay" => Action::Overlay,
        _ => return None,
    })
}

fn run_line(dashboard: &Rc<Dashboard>, line: &str) {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let events = match word {
        "input" => rest
            .split_whitespace()
            .filter_map(action)
            .map(Event::Input)
            .collect(),
        "library" => vec![Event::Library(library())],
        "ready" => ready(),
        "unavailable" => unavailable(),
        "notify" => vec![notification(rest.parse().unwrap_or(1), false)],
        "critical" => vec![notification(rest.parse().unwrap_or(1), true)],
        "error" => vec![Event::Error(rest.to_owned())],
        "launched" => rest
            .split_whitespace()
            .zip(1..)
            .map(|(id, launched_at)| Event::Launched {
                id: id.to_owned(),
                launched_at,
            })
            .collect(),
        "open" => {
            let started = Instant::now();
            println!("open {rest}={}", dashboard.open_page(rest));
            glib::idle_add_local_full(glib::Priority::LOW, move || {
                println!("first frames settled after {:?}", started.elapsed());
                glib::ControlFlow::Break
            });
            Vec::new()
        }
        "toggle" => {
            if let Some(surface) = Surface::from_name(rest) {
                dashboard.toggle(surface);
            }
            Vec::new()
        }
        "reduced" => {
            dashboard.update_config(|config| config.appearance.reduced_motion = rest == "on");
            Vec::new()
        }
        "accent" => {
            dashboard.update_config(|config| config.appearance.accent = rest.to_owned());
            Vec::new()
        }
        "background" => {
            dashboard.choose_background();
            Vec::new()
        }
        "settings" => {
            dashboard.set_settings_content(
                &gtk4::Button::with_label("Settings slot"),
                vec![SettingShortcut {
                    title: "Accent color".to_owned(),
                    keywords: "theme green".to_owned(),
                    open: Rc::new(|| println!("setting opened")),
                }],
            );
            Vec::new()
        }
        _ => {
            println!("unknown line {line}");
            Vec::new()
        }
    };
    let count = events.len();
    let started = Instant::now();
    for event in events {
        dashboard.handle_event(event);
    }
    if count > 0 {
        println!("{word}: {count} events took {:?}", started.elapsed());
    }
}

fn main() -> glib::ExitCode {
    let application = Application::builder()
        .application_id("io.github.infectedwarelol.OneRice.Lab")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(|application| {
        let config: Config = storage::load(&paths::config_file()).unwrap_or_default();
        let state: State = storage::load(&paths::state_file()).unwrap_or_default();
        let (commands, received) = async_channel::unbounded();
        let dashboard = Dashboard::new(application, config, state, commands);
        let writer = Writer::start(Some(paths::config_file()), Some(paths::state_file()));
        dashboard.connect_save(move |change| writer.save(change));
        dashboard.present();

        let answering = dashboard.clone();
        glib::spawn_future_local(async move {
            while let Ok(command) = received.recv().await {
                println!("command {command:?}");
                for event in answers(command) {
                    glib::timeout_future(Duration::from_millis(400)).await;
                    answering.handle_event(event);
                }
            }
        });

        let (lines, typed) = async_channel::unbounded();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if lines.send_blocking(line).is_err() {
                    break;
                }
            }
        });
        let application = application.clone();
        glib::spawn_future_local(async move {
            while let Ok(line) = typed.recv().await {
                if line == "quit" {
                    break;
                }
                run_line(&dashboard, &line);
            }
            application.quit();
        });
    });
    application.run_with_args::<&str>(&[])
}
