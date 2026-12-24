mod mapping;

use crate::events::{Backoff, Events};
use evdev::{Device, EventStream, KeyCode};
use futures_util::StreamExt;
use inotify::{Inotify, WatchMask};
use mapping::{Mapper, Range};
use onerice_core::service::Event;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;
use tokio::sync::watch;
use tokio::task::JoinSet;

const DIRECTORY: &str = "/dev/input";
const SONY: u16 = 0x054c;
const NINTENDO: u16 = 0x057e;
const STEAM_VIRTUAL_PAD: (u16, u16) = (0x28de, 0x11ff);

fn overlay_button(name: &str, events: &Events) -> KeyCode {
    KeyCode::from_str(name).unwrap_or_else(|_| {
        events.error(format!(
            "Unknown overlay button {name}, using the guide button"
        ));
        KeyCode::BTN_MODE
    })
}

fn is_gamepad(device: &Device) -> bool {
    let id = device.input_id();
    (id.vendor(), id.product()) != STEAM_VIRTUAL_PAD
        && device
            .supported_keys()
            .is_some_and(|keys| keys.contains(KeyCode::BTN_SOUTH))
}

fn mapper(device: &Device, overlay: KeyCode) -> Mapper {
    let ranges = device
        .get_absinfo()
        .into_iter()
        .flatten()
        .map(|(code, info)| {
            let range = Range {
                minimum: info.minimum(),
                maximum: info.maximum(),
            };
            (code.0, range)
        })
        .collect::<HashMap<_, _>>();
    let search = if matches!(device.input_id().vendor(), SONY | NINTENDO) {
        KeyCode::BTN_NORTH
    } else {
        KeyCode::BTN_WEST
    };
    Mapper::new(overlay, search, ranges)
}

async fn next_deadline(mapper: &Mapper) {
    match mapper.deadline() {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => std::future::pending().await,
    }
}

async fn read(
    mut stream: EventStream,
    mut mapper: Mapper,
    mut game_focused: watch::Receiver<bool>,
    events: Events,
) {
    mapper.suppress(*game_focused.borrow_and_update());
    let mut focus_known = true;
    loop {
        let action = tokio::select! {
            biased;
            changed = game_focused.changed(), if focus_known => {
                focus_known = changed.is_ok();
                let suppressed = focus_known && *game_focused.borrow_and_update();
                mapper.suppress(suppressed);
                None
            }
            event = stream.next_event() => match event {
                Ok(event) => mapper.handle(event, Instant::now()),
                Err(_) => return,
            },
            () = next_deadline(&mapper) => mapper.repeat(Instant::now()),
        };
        if let Some(action) = action {
            events.send(Event::Input(action));
        }
    }
}

struct Hub {
    overlay: KeyCode,
    game_focused: watch::Receiver<bool>,
    events: Events,
    active: HashSet<PathBuf>,
    readers: JoinSet<(PathBuf, String)>,
}

impl Hub {
    fn open(&mut self, path: PathBuf) {
        let is_event_device = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("event"));
        if !is_event_device || self.active.contains(&path) {
            return;
        }
        let Ok(device) = Device::open(&path) else {
            return;
        };
        if !is_gamepad(&device) {
            return;
        }
        let name = device.name().unwrap_or("Controller").trim().to_owned();
        let mapper = mapper(&device, self.overlay);
        let Ok(stream) = device.into_event_stream() else {
            return;
        };
        self.active.insert(path.clone());
        self.events.send(Event::ControllerConnected(name.clone()));
        let reader = read(
            stream,
            mapper,
            self.game_focused.clone(),
            self.events.clone(),
        );
        self.readers.spawn(async move {
            reader.await;
            (path, name)
        });
    }

    fn scan(&mut self) {
        for entry in fs::read_dir(DIRECTORY).into_iter().flatten().flatten() {
            self.open(entry.path());
        }
    }
}

pub async fn run(overlay: String, game_focused: watch::Receiver<bool>, events: Events) {
    let mut hub = Hub {
        overlay: overlay_button(&overlay, &events),
        game_focused,
        events: events.clone(),
        active: HashSet::new(),
        readers: JoinSet::new(),
    };
    let mut backoff = Backoff::new();
    loop {
        let stream = Inotify::init().and_then(|inotify| {
            inotify
                .watches()
                .add(DIRECTORY, WatchMask::CREATE | WatchMask::ATTRIB)?;
            inotify.into_event_stream(vec![0u8; 4096])
        });
        hub.scan();
        if let Ok(mut changes) = stream {
            backoff.reset();
            loop {
                tokio::select! {
                    change = changes.next() => match change {
                        Some(Ok(change)) => match change.name {
                            Some(name) => hub.open(Path::new(DIRECTORY).join(name)),
                            None => hub.scan(),
                        },
                        _ => break,
                    },
                    Some(finished) = hub.readers.join_next() => {
                        if let Ok((path, name)) = finished {
                            hub.active.remove(&path);
                            events.send(Event::ControllerDisconnected(name));
                        }
                    }
                }
            }
        }
        backoff.wait().await;
    }
}
