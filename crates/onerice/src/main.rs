mod ipc;

use gtk4::prelude::*;
use gtk4::{Application, Orientation, gio, glib};
use ipc::{Request, Server};
use onerice_core::config::Config;
use onerice_core::{paths, storage};
use onerice_ui::shell::{Page, Shell};
use onerice_ui::theme::Theme;
use std::process::ExitCode;

const PAGES: [(&str, &str); 5] = [
    ("home", "Home"),
    ("library", "My Games & Apps"),
    ("store", "Store"),
    ("settings", "Settings"),
    ("profile", "Profile"),
];

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let Some(request) = Request::parse(&words) else {
        eprintln!("usage: onerice [show | toggle dashboard | open <page> | quit]");
        return ExitCode::from(2);
    };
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

fn run(initial: Request, requests: async_channel::Receiver<Request>) -> ExitCode {
    let application = Application::builder()
        .application_id("io.github.infectedwarelol.OneRice")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(move |application| {
        let config: Config = storage::load(&paths::config_file()).unwrap_or_else(|error| {
            eprintln!("onerice: using default configuration: {error}");
            Config::default()
        });
        let Some(display) = gtk4::gdk::Display::default() else {
            application.quit();
            return;
        };
        let theme = Theme::install(&display, &config.appearance);
        let pages = PAGES
            .map(|(name, title)| Page {
                name,
                title,
                content: gtk4::Box::new(Orientation::Vertical, 0).upcast(),
            })
            .into();
        let shell = Shell::new(application, pages, config.appearance.reduced_motion);
        shell.present();
        if let Request::Open(page) = &initial {
            shell.open_page(page);
        }
        let application = application.downgrade();
        let requests = requests.clone();
        glib::spawn_future_local(async move {
            let _theme = theme;
            while let Ok(request) = requests.recv().await {
                match request {
                    Request::Show => shell.present(),
                    Request::Toggle => shell.toggle(),
                    Request::Open(page) => {
                        if !shell.open_page(&page) {
                            eprintln!("onerice: unknown page {page}");
                        }
                    }
                    Request::Quit => {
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
