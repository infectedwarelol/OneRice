mod ipc;

use gtk4::prelude::*;
use gtk4::{Application, gio, glib};
use ipc::{Request, Server};
use onerice_core::{paths, storage};
use onerice_ui::dashboard::{Dashboard, Surface};
use onerice_ui::persistence::Writer;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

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

fn run(initial: Request, requests: async_channel::Receiver<Request>) -> ExitCode {
    let application = Application::builder()
        .application_id("io.github.infectedwarelol.OneRice")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(move |application| {
        let (config, config_file) =
            usable(paths::config_file(), storage::load(&paths::config_file()));
        let (state, state_file) = usable(paths::state_file(), storage::load(&paths::state_file()));
        let (commands, _pending) = async_channel::unbounded();
        let dashboard = Dashboard::new(application, config, state, commands);
        let writer = Writer::start(config_file, state_file);
        dashboard.connect_save(move |change| writer.save(change));
        dashboard.present();
        if let Request::Open(page) = &initial {
            dashboard.open_page(page);
        }
        let application = application.downgrade();
        let requests = requests.clone();
        glib::spawn_future_local(async move {
            while let Ok(request) = requests.recv().await {
                match request {
                    Request::Show => dashboard.present(),
                    Request::Toggle => dashboard.toggle(Surface::Dashboard),
                    Request::Open(page) => {
                        if !dashboard.open_page(&page) {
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
