use crate::rows::{self, Choice};
use async_channel::Sender;
use gtk4::prelude::*;
use onerice_core::service::{Audio, Availability, Command};

const VOLUME_STEP: u8 = 5;

pub fn render(container: &gtk4::Box, audio: &Availability<Audio>, commands: &Sender<Command>) {
    let audio = match audio {
        Availability::Pending => {
            rows::refill(
                container,
                vec![rows::note("Reading audio devices").upcast()],
            );
            return;
        }
        Availability::Unavailable(reason) => {
            rows::refill(
                container,
                vec![rows::note(&format!("Audio unavailable: {reason}")).upcast()],
            );
            return;
        }
        Availability::Ready(audio) => audio,
    };
    let send = |command: Command| {
        let commands = commands.clone();
        move || {
            let _ = commands.try_send(command.clone());
        }
    };
    let volume = audio.volume_percent;
    let outputs = audio
        .outputs
        .iter()
        .map(|output| Choice {
            key: output.id.to_string(),
            label: output.name.clone(),
            selected: output.active,
        })
        .collect::<Vec<_>>();
    let output_widget = if outputs.is_empty() {
        rows::note("No output devices found").upcast()
    } else {
        let commands = commands.clone();
        rows::choices("output", outputs, move |id| {
            if let Ok(id) = id.parse() {
                let _ = commands.try_send(Command::SelectOutput(id));
            }
        })
        .upcast()
    };
    rows::refill(
        container,
        vec![
            rows::heading(&format!("Volume {volume}%")).upcast(),
            rows::row(
                "volume-up",
                "Louder",
                "+5%",
                send(Command::SetVolume(
                    volume.saturating_add(VOLUME_STEP).min(100),
                )),
            )
            .upcast(),
            rows::row(
                "volume-down",
                "Quieter",
                "−5%",
                send(Command::SetVolume(volume.saturating_sub(VOLUME_STEP))),
            )
            .upcast(),
            rows::row(
                "mute",
                "Mute",
                if audio.muted { "On" } else { "Off" },
                send(Command::SetMuted(!audio.muted)),
            )
            .upcast(),
            rows::heading("Output device").upcast(),
            output_widget,
        ],
    );
}
