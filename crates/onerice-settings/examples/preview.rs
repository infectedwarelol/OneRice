use gtk4::prelude::*;
use gtk4::{Application, gio, glib};
use onerice_core::config::Config;
use onerice_core::service::{
    AccessPoint, Audio, AudioOutput, Availability, Command, Event, Network, Wifi,
};
use onerice_settings::{Settings, SettingsStyle, Wallpaper};
use onerice_ui::shell::{Page, Shell};
use onerice_ui::theme::Theme;
use std::cell::RefCell;
use std::rc::Rc;

fn main() -> glib::ExitCode {
    let application = Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(|application| {
        let display = gtk4::gdk::Display::default().unwrap();
        let config = Rc::new(RefCell::new(Config::default()));
        let theme = Theme::install(&display, &config.borrow().appearance);
        let style = SettingsStyle::install(&display);
        let (commands, received) = async_channel::unbounded::<Command>();
        let shared = config.clone();
        let settings = Settings::new(
            &config.borrow(),
            vec![Wallpaper {
                name: "terrace".to_owned(),
                title: "Terrace".to_owned(),
            }],
            commands,
            Rc::new(move |change| {
                println!("change {change:?}");
                change.apply(&mut shared.borrow_mut());
                theme.apply(&shared.borrow().appearance);
                style.refresh_colors();
            }),
        );
        let mut audio = Audio {
            volume_percent: 40,
            muted: false,
            outputs: vec![AudioOutput {
                id: 7,
                name: "Example speakers".to_owned(),
                active: true,
            }],
        };
        settings.handle_event(&Event::Audio(Availability::Ready(audio.clone())));
        settings.handle_event(&Event::Network(Availability::Ready(Network {
            online: true,
            connection: Some("Example cable".to_owned()),
            wifi: Availability::Ready(Wifi {
                enabled: true,
                access_points: vec![AccessPoint {
                    ssid: "Example <b>network</b>".to_owned(),
                    strength: 70,
                    secured: true,
                    saved: false,
                    active: false,
                }],
            }),
        })));
        settings.handle_event(&Event::Bluetooth(Availability::Unavailable(
            "no adapter".to_owned(),
        )));
        let page = Page {
            name: "settings",
            title: "Settings",
            content: settings.widget().clone(),
        };
        let shell = Shell::new(application, vec![page], false);
        shell.present();
        glib::spawn_future_local(async move {
            let _shell = shell;
            while let Ok(command) = received.recv().await {
                println!("command {command:?}");
                if let Command::SetVolume(volume) = command {
                    audio.volume_percent = volume;
                    settings.handle_event(&Event::Audio(Availability::Ready(audio.clone())));
                }
            }
        });
    });
    application.run_with_args::<&str>(&[])
}
