use crate::events::{Backoff, Events};
use crate::{hyprland, process};
use onerice_core::service::{Command, Event, OpenWindow, Preview, SwitchStep};
use serde::Deserialize;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;

const MESSAGE: &str = "custom>>onerice,switch-";
const PREVIEW_HEIGHT: f64 = 320.0;
const LARGEST_PREVIEW: usize = 64 * 1024 * 1024;
const FOCUS_ATTEMPTS: usize = 20;
const FOCUS_INTERVAL: Duration = Duration::from_millis(30);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Client {
    address: String,
    #[serde(default)]
    mapped: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    size: (i32, i32),
    #[serde(default)]
    class: String,
    #[serde(default)]
    initial_class: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "focusHistoryID")]
    focus_history: i64,
    #[serde(default)]
    stable_id: String,
}

#[derive(Default, Deserialize)]
struct Focused {
    #[serde(default)]
    address: String,
}

fn parse_step(line: &str) -> Option<SwitchStep> {
    match line.strip_prefix(MESSAGE)? {
        "next" => Some(SwitchStep::Next),
        "previous" => Some(SwitchStep::Previous),
        "commit" => Some(SwitchStep::Commit),
        "cancel" => Some(SwitchStep::Cancel),
        _ => None,
    }
}

fn is_hexadecimal(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_address(text: &str) -> bool {
    text.strip_prefix("0x").is_some_and(is_hexadecimal)
}

fn recent_clients(reply: &str) -> Vec<Client> {
    let mut clients: Vec<Client> = serde_json::from_str(reply).unwrap_or_default();
    clients.retain(|client| {
        client.mapped
            && !client.hidden
            && client.size.0 > 0
            && client.size.1 > 0
            && is_address(&client.address)
    });
    clients.sort_by_key(|client| match client.focus_history {
        unknown if unknown < 0 => i64::MAX,
        position => position,
    });
    clients
}

fn parse_pixels(address: String, output: &[u8]) -> Option<Preview> {
    let mut rest = output;
    let mut fields = [""; 4];
    for field in &mut fields {
        let end = rest.iter().position(u8::is_ascii_whitespace)?;
        *field = std::str::from_utf8(&rest[..end]).ok()?;
        rest = &rest[end + 1..];
    }
    let [magic, width, height, depth] = fields;
    let (width, height): (usize, usize) = (width.parse().ok()?, height.parse().ok()?);
    let length = width.checked_mul(height)?.checked_mul(3)?;
    let valid = magic == "P6" && depth == "255" && length > 0 && length <= LARGEST_PREVIEW;
    (valid && rest.len() == length).then(|| Preview {
        address,
        width,
        height,
        pixels: rest.to_vec(),
    })
}

async fn capture(address: String, stable_id: String, height: i32, events: Events) {
    let scale = (PREVIEW_HEIGHT / f64::from(height)).min(1.0);
    let scale = format!("{scale:.4}");
    let arguments = ["-T", &stable_id, "-s", &scale, "-t", "ppm", "-"];
    let output = process::command("grim", arguments)
        .kill_on_drop(true)
        .output()
        .await;
    if let Ok(output) = output
        && output.status.success()
        && let Some(preview) = parse_pixels(address, &output.stdout)
    {
        events.send(Event::WindowPreview(preview));
    }
}

async fn focused_address() -> String {
    let reply = hyprland::request("j/activewindow")
        .await
        .unwrap_or_default();
    serde_json::from_str::<Focused>(&reply)
        .unwrap_or_default()
        .address
}

async fn focus(address: String) {
    if !is_address(&address) {
        return;
    }
    let request = format!("dispatch hl.dsp.focus({{ window = \"address:{address}\" }})");
    for _ in 0..FOCUS_ATTEMPTS {
        if hyprland::request(&request).await.is_err() {
            return;
        }
        if focused_address().await == address {
            let _ = hyprland::request("dispatch hl.dsp.window.bring_to_top()").await;
            return;
        }
        tokio::time::sleep(FOCUS_INTERVAL).await;
    }
}

struct Switcher {
    events: Events,
    active: bool,
    captures: JoinSet<()>,
    focusing: JoinSet<()>,
}

impl Switcher {
    async fn step(&mut self, step: SwitchStep) {
        match step {
            SwitchStep::Next | SwitchStep::Previous => {
                if !self.active {
                    self.open().await;
                }
                if self.active {
                    self.events.send(Event::Switch(step));
                }
            }
            SwitchStep::Commit | SwitchStep::Cancel => {
                if self.active {
                    self.finish();
                    self.events.send(Event::Switch(step));
                }
            }
        }
    }

    async fn open(&mut self) {
        self.focusing.abort_all();
        let reply = hyprland::request("j/clients").await.unwrap_or_default();
        let clients = recent_clients(&reply);
        if clients.is_empty() {
            return;
        }
        let focused = focused_address().await;
        self.active = true;
        self.events.send(Event::SwitchOpened {
            focused: clients[0].address == focused,
            windows: clients
                .iter()
                .map(|client| OpenWindow {
                    address: client.address.clone(),
                    class: if client.class.is_empty() {
                        client.initial_class.clone()
                    } else {
                        client.class.clone()
                    },
                    title: client.title.clone(),
                    size: client.size,
                })
                .collect(),
        });
        for client in clients {
            if is_hexadecimal(&client.stable_id) {
                self.captures.spawn(capture(
                    client.address,
                    client.stable_id,
                    client.size.1,
                    self.events.clone(),
                ));
            }
        }
    }

    fn finish(&mut self) {
        self.active = false;
        self.captures.abort_all();
    }

    fn focus(&mut self, address: String) {
        self.finish();
        self.focusing.abort_all();
        self.focusing.spawn(focus(address));
    }
}

pub async fn run(mut commands: UnboundedReceiver<Command>, events: Events) {
    let Some(directory) = hyprland::directory() else {
        return;
    };
    let mut switcher = Switcher {
        events,
        active: false,
        captures: JoinSet::new(),
        focusing: JoinSet::new(),
    };
    let mut backoff = Backoff::new();
    loop {
        if let Ok(stream) = UnixStream::connect(directory.join(".socket2.sock")).await {
            backoff.reset();
            let mut reader = BufReader::new(stream);
            let mut buffer = Vec::new();
            loop {
                tokio::select! {
                    read = reader.read_until(b'\n', &mut buffer) => {
                        if !matches!(read, Ok(length) if length > 0) {
                            break;
                        }
                        let step = parse_step(String::from_utf8_lossy(&buffer).trim_end());
                        buffer.clear();
                        if let Some(step) = step {
                            switcher.step(step).await;
                        }
                    }
                    command = commands.recv() => match command {
                        Some(Command::FocusWindow(address)) => switcher.focus(address),
                        Some(_) => {}
                        None => return,
                    },
                    Some(_) = switcher.captures.join_next() => {}
                    Some(_) = switcher.focusing.join_next() => {}
                }
            }
        }
        switcher.step(SwitchStep::Cancel).await;
        backoff.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_switch_messages_are_steps() {
        assert_eq!(
            parse_step("custom>>onerice,switch-next"),
            Some(SwitchStep::Next)
        );
        assert_eq!(
            parse_step("custom>>onerice,switch-commit"),
            Some(SwitchStep::Commit)
        );
        assert_eq!(parse_step("custom>>onerice,switch-"), None);
        assert_eq!(parse_step("windowtitle>>onerice,switch-next"), None);
    }

    #[test]
    fn windows_are_ordered_by_last_use() {
        let reply = r#"[
            {"address":"0xa","mapped":true,"size":[10,10],"focusHistoryID":2},
            {"address":"0xb","mapped":true,"size":[10,10],"focusHistoryID":-1},
            {"address":"0xc","mapped":true,"size":[10,10],"focusHistoryID":0},
            {"address":"0xd","mapped":true,"hidden":true,"size":[10,10]},
            {"address":"0xe","mapped":false,"size":[10,10]},
            {"address":"0xf\" })","mapped":true,"size":[10,10]}
        ]"#;
        let addresses: Vec<_> = recent_clients(reply)
            .into_iter()
            .map(|client| client.address)
            .collect();
        assert_eq!(addresses, ["0xc", "0xa", "0xb"]);
        assert!(recent_clients("unknown request").is_empty());
    }

    #[test]
    fn captures_are_checked_before_use() {
        let parse = |bytes: &[u8]| parse_pixels("0xa".to_owned(), bytes);
        let preview = parse(b"P6\n2 1\n255\n\n23456").unwrap();
        assert_eq!((preview.width, preview.height), (2, 1));
        assert_eq!(preview.pixels, b"\n23456");
        assert!(parse(b"P6\n2 1\n255\n123").is_none());
        assert!(parse(b"P6\n0 0\n255\n").is_none());
        assert!(parse(b"P5\n1 1\n255\n123").is_none());
        assert!(parse(b"").is_none());
    }
}
