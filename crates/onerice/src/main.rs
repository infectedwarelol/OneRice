mod ipc;

use gtk4::prelude::*;
use gtk4::{Application, gio, glib};
use ipc::{Request, Server};
use onerice_core::config::{Config, DisplayMode};
use onerice_core::service::Command;
use onerice_core::{paths, storage};
use onerice_settings::{SECTIONS, Settings, hyprland};
use onerice_ui::dashboard::{Dashboard, SettingShortcut, Surface};
use onerice_ui::persistence::Writer;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

fn prefer_light_renderer() {
    if std::env::var_os("GSK_RENDERER").is_none() {
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }
}

fn main() -> ExitCode {
    prefer_light_renderer();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let Some(request) = Request::parse(&words) else {
        eprintln!("usage: onerice [show | toggle <surface> | open <page> | quit]");
        return ExitCode::from(2);
    };
    if let Request::Toggle(surface) = &request
        && Surface::from_name(surface).is_none()
    {
        eprintln!("onerice: unknown surface {surface}");
        return ExitCode::from(2);
    }
    let Some(socket) = paths::socket_file() else {
        eprintln!("onerice: XDG_RUNTIME_DIR is not set");
        return ExitCode::FAILURE;
    };
    if ipc::send(&socket, &request).is_ok() {
        return ExitCode::SUCCESS;
    }
    if request == Request::Quit {
        eprintln!("onerice: not running");
        return ExitCode::FAILURE;
    }
    let (sender, receiver) = async_channel::unbounded();
    let _server = match Server::start(socket, sender) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("onerice: cannot open control socket: {error}");
            return ExitCode::FAILURE;
        }
    };
    run(request, receiver)
}

fn usable<T: Default>(path: PathBuf, loaded: io::Result<T>) -> (T, Option<PathBuf>) {
    match loaded {
        Ok(value) => (value, Some(path)),
        Err(error) => {
            eprintln!(
                "onerice: {} is not readable, changes will not be saved: {error}",
                path.display()
            );
            (T::default(), None)
        }
    }
}

fn attach_settings(
    dashboard: &Rc<Dashboard>,
    commands: async_channel::Sender<Command>,
) -> Rc<Settings> {
    let config = dashboard.config();
    let owner = Rc::downgrade(dashboard);
    let choose_background = move || {
        if let Some(dashboard) = owner.upgrade() {
            dashboard.choose_background();
        }
    };
    let owner = Rc::downgrade(dashboard);
    let changed = move |change: onerice_settings::Change| {
        if let Some(dashboard) = owner.upgrade() {
            dashboard.update_config(|config| change.apply(config));
        }
    };
    let settings = Rc::new(Settings::new(
        &config,
        Rc::new(choose_background),
        commands,
        Rc::new(changed),
    ));
    let shortcuts = SECTIONS
        .iter()
        .map(|(name, title, keywords)| {
            let settings = Rc::downgrade(&settings);
            SettingShortcut {
                title: (*title).to_owned(),
                keywords: (*keywords).to_owned(),
                open: Rc::new(move || {
                    if let Some(settings) = settings.upgrade() {
                        settings.show(name);
                    }
                }),
            }
        })
        .collect();
    dashboard.set_settings_content(settings.widget(), shortcuts);
    let target = Rc::downgrade(&settings);
    dashboard.connect_config_changed(move |config| {
        if let Some(settings) = target.upgrade() {
            settings.sync(config);
        }
    });
    settings
}

fn restore_displays(displays: Vec<DisplayMode>) {
    if displays.is_empty() {
        return;
    }
    gio::spawn_blocking(move || {
        if let Err(error) = hyprland::restore(&displays) {
            eprintln!("onerice: could not restore displays: {error}");
        }
    });
}

fn run(initial: Request, requests: async_channel::Receiver<Request>) -> ExitCode {
    let application = Application::builder()
        .application_id("io.github.infectedwarelol.OneRice")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(move |application| {
        let (config, config_file) = usable(
            paths::config_file(),
            storage::load::<Config>(&paths::config_file()),
        );
        let (state, state_file) = usable(paths::state_file(), storage::load(&paths::state_file()));
        let services = onerice_system::start(&config);
        let (commands, events) = match services {
            Ok(services) => (services.commands, Some(services.events)),
            Err(error) => {
                eprintln!("onerice: system services could not start: {error}");
                (async_channel::unbounded().0, None)
            }
        };
        restore_displays(config.displays.clone());
        let dashboard = Dashboard::new(application, config, state, commands.clone());
        let writer = Writer::start(config_file, state_file);
        dashboard.connect_save(move |change| writer.save(change));
        let settings = attach_settings(&dashboard, commands);
        dashboard.present();
        if let Request::Open(page) = &initial {
            dashboard.open_page(page);
        }
        if let Some(events) = events {
            let (dashboard, settings) = (Rc::downgrade(&dashboard), Rc::downgrade(&settings));
            glib::spawn_future_local(async move {
                while let Ok(event) = events.recv().await {
                    let (Some(dashboard), Some(settings)) =
                        (dashboard.upgrade(), settings.upgrade())
                    else {
                        break;
                    };
                    settings.handle_event(&event);
                    dashboard.handle_event(event);
                }
            });
        }
        let application = application.downgrade();
        let requests = requests.clone();
        glib::spawn_future_local(async move {
            while let Ok(request) = requests.recv().await {
                match request {
                    Request::Show => dashboard.present(),
                    Request::Toggle(name) => match Surface::from_name(&name) {
                        Some(surface) => dashboard.toggle(surface),
                        None => eprintln!("onerice: unknown surface {name}"),
                    },
                    Request::Open(page) => {
                        if !dashboard.open_page(&page) {
                            eprintln!("onerice: unknown page {page}");
                        }
                    }
                    Request::Quit => {
                        settings.shutdown();
                        if let Some(application) = application.upgrade() {
                            application.quit();
                        }
                        break;
                    }
                }
            }
        });
    });
    if application.run_with_args::<&str>(&[]) == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
