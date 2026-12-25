use crate::events::Backoff;
use crate::games::Games;
use serde::Deserialize;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::watch;

const NAMESPACE: &str = "onerice";
const REQUEST_LIMIT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
struct ActiveWindow {
    #[serde(default)]
    pid: i32,
    #[serde(default)]
    class: String,
    #[serde(default, rename = "initialClass")]
    initial_class: String,
}

pub fn directory() -> Option<PathBuf> {
    let signature =
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|name| !name.is_empty())?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join("hypr").join(signature))
}

pub async fn request(text: &str) -> io::Result<String> {
    let directory = directory()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Hyprland is not running"))?;
    let exchange = async {
        let mut stream = UnixStream::connect(directory.join(".socket.sock")).await?;
        stream.write_all(text.as_bytes()).await?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).await?;
        Ok(String::from_utf8_lossy(&reply).into_owned())
    };
    tokio::time::timeout(REQUEST_LIMIT, exchange)
        .await
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

fn concerns_focus(line: &str) -> bool {
    let (event, data) = line.split_once(">>").unwrap_or((line, ""));
    match event {
        "activewindow" => true,
        "openlayer" | "closelayer" => data == NAMESPACE,
        _ => false,
    }
}

fn dashboard_visible(layers: &serde_json::Value) -> bool {
    match layers {
        serde_json::Value::Object(values) => {
            values.get("namespace").and_then(|name| name.as_str()) == Some(NAMESPACE)
                || values.values().any(dashboard_visible)
        }
        serde_json::Value::Array(values) => values.iter().any(dashboard_visible),
        _ => false,
    }
}

async fn game_has_focus(games: &Games) -> bool {
    if !games.any_launched() {
        return false;
    }
    let layers = request("j/layers").await.unwrap_or_default();
    if serde_json::from_str(&layers).is_ok_and(|layers| dashboard_visible(&layers)) {
        return false;
    }
    let window = request("j/activewindow").await.unwrap_or_default();
    serde_json::from_str::<ActiveWindow>(&window).is_ok_and(|window| {
        window.pid > 0
            && (games.owns(window.pid, &window.class)
                || games.owns(window.pid, &window.initial_class))
    })
}

pub async fn watch_focus(games: Games, focused: watch::Sender<bool>) {
    let Some(directory) = directory() else {
        return;
    };
    let mut backoff = Backoff::new();
    loop {
        if let Ok(stream) = UnixStream::connect(directory.join(".socket2.sock")).await {
            backoff.reset();
            let mut buffer = Vec::new();
            let mut reader = BufReader::new(stream);
            loop {
                let focus = game_has_focus(&games).await;
                focused.send_if_modified(|current| std::mem::replace(current, focus) != focus);
                let relevant = loop {
                    buffer.clear();
                    match reader.read_until(b'\n', &mut buffer).await {
                        Ok(0) | Err(_) => break false,
                        Ok(_) if concerns_focus(String::from_utf8_lossy(&buffer).trim_end()) => {
                            break true;
                        }
                        Ok(_) => {}
                    }
                };
                if !relevant {
                    break;
                }
            }
        }
        focused.send_if_modified(std::mem::take);
        backoff.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_events_are_recognized() {
        assert!(concerns_focus(
            "activewindow>>steam_app_10,Game, the sequel"
        ));
        assert!(concerns_focus("closelayer>>onerice"));
        assert!(!concerns_focus("openlayer>>waybar"));
        assert!(!concerns_focus("windowtitle>>123"));
        assert!(!concerns_focus(""));
    }

    #[test]
    fn dashboard_layer_is_found_on_any_monitor() {
        let layers = r#"{"DP-1":{"levels":{"0":[],"3":[{"namespace":"onerice","pid":1}]}}}"#;
        assert!(dashboard_visible(&serde_json::from_str(layers).unwrap()));
        let layers = r#"{"DP-1":{"levels":{"3":[{"namespace":"waybar"}]}}}"#;
        assert!(!dashboard_visible(&serde_json::from_str(layers).unwrap()));
    }
}
