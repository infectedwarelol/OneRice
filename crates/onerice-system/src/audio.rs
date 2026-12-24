use crate::events::{Backoff, Events, Published};
use crate::process;
use onerice_core::service::{Audio, AudioOutput, Command, Event};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc::UnboundedReceiver;

const DEFAULT_SINK: &str = "@DEFAULT_AUDIO_SINK@";

#[derive(Deserialize)]
struct Object {
    id: u32,
    #[serde(default)]
    info: Option<Info>,
    #[serde(default)]
    props: Option<MetadataProperties>,
    #[serde(default)]
    metadata: Option<Vec<MetadataItem>>,
}

#[derive(Deserialize)]
struct Info {
    #[serde(default)]
    props: Option<NodeProperties>,
    #[serde(default)]
    params: Option<Parameters>,
}

#[derive(Deserialize)]
struct NodeProperties {
    #[serde(rename = "media.class")]
    class: Option<Value>,
    #[serde(rename = "node.name")]
    name: Option<Value>,
    #[serde(rename = "node.description")]
    description: Option<Value>,
}

#[derive(Deserialize)]
struct Parameters {
    #[serde(rename = "Props", default)]
    props: Vec<Value>,
}

#[derive(Deserialize)]
struct MetadataProperties {
    #[serde(rename = "metadata.name")]
    name: Option<Value>,
}

#[derive(Deserialize)]
struct MetadataItem {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    value: Value,
}

#[derive(Default)]
struct Sink {
    name: String,
    description: String,
    volume_percent: u8,
    muted: bool,
}

#[derive(Default)]
pub struct Graph {
    sinks: BTreeMap<u32, Sink>,
    default_name: Option<String>,
}

fn string(value: Option<Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text),
        _ => None,
    }
}

fn percent(volumes: &[Value]) -> Option<u8> {
    let loudest = volumes.iter().filter_map(Value::as_f64).reduce(f64::max)?;
    Some((loudest.max(0.0).cbrt() * 100.0).round().min(255.0) as u8)
}

impl Graph {
    pub fn apply(&mut self, text: &str) -> Result<(), serde_json::Error> {
        for value in serde_json::from_str::<Vec<Value>>(text)? {
            if let Ok(object) = serde_json::from_value::<Object>(value) {
                self.update(object);
            }
        }
        Ok(())
    }

    fn update(&mut self, object: Object) {
        if let Some(items) = object.metadata {
            let name = object.props.and_then(|props| string(props.name));
            if name.as_deref() == Some("default") {
                for item in items {
                    if item.key.as_deref() == Some("default.audio.sink") {
                        self.default_name = item.value["name"].as_str().map(str::to_owned);
                    }
                }
            }
            return;
        }
        let Some(info) = object.info else {
            self.sinks.remove(&object.id);
            return;
        };
        if let Some(props) = info.props
            && string(props.class).as_deref() == Some("Audio/Sink")
        {
            let sink = self.sinks.entry(object.id).or_default();
            sink.name = string(props.name).unwrap_or_default();
            sink.description = string(props.description).unwrap_or_else(|| sink.name.clone());
        }
        let Some(sink) = self.sinks.get_mut(&object.id) else {
            return;
        };
        for props in info.params.into_iter().flat_map(|params| params.props) {
            if let Some(volume) = props["channelVolumes"]
                .as_array()
                .and_then(|volumes| percent(volumes))
            {
                sink.volume_percent = volume;
            }
            if let Some(muted) = props["mute"].as_bool() {
                sink.muted = muted;
            }
        }
    }

    pub fn audio(&self) -> Option<Audio> {
        let active = self
            .sinks
            .iter()
            .find(|(_, sink)| Some(&sink.name) == self.default_name.as_ref())
            .or_else(|| self.sinks.iter().next())?;
        Some(Audio {
            volume_percent: active.1.volume_percent,
            muted: active.1.muted,
            outputs: self
                .sinks
                .iter()
                .map(|(id, sink)| AudioOutput {
                    id: *id,
                    name: sink.description.clone(),
                    active: id == active.0,
                })
                .collect(),
        })
    }
}

fn arguments(command: &Command) -> Option<Vec<String>> {
    let words: Vec<String> = match command {
        Command::SetVolume(percent) => vec![
            "set-volume".to_owned(),
            DEFAULT_SINK.to_owned(),
            format!("{}%", (*percent).min(100)),
        ],
        Command::SetMuted(muted) => vec![
            "set-mute".to_owned(),
            DEFAULT_SINK.to_owned(),
            u8::from(*muted).to_string(),
        ],
        Command::SelectOutput(id) => vec!["set-default".to_owned(), id.to_string()],
        _ => return None,
    };
    Some(words)
}

async fn execute(
    first: Command,
    commands: &mut UnboundedReceiver<Command>,
    published: &Published<Audio>,
    events: &Events,
) {
    let mut batch = vec![first];
    while let Ok(next) = commands.try_recv() {
        if matches!(
            (batch.last(), &next),
            (Some(Command::SetVolume(_)), Command::SetVolume(_))
        ) {
            batch.pop();
        }
        batch.push(next);
    }
    for command in batch {
        if let Some(reason) = published.reason() {
            events.error(reason);
        } else if let Some(arguments) = arguments(&command)
            && let Err(reason) = process::checked("wpctl", arguments).await
        {
            events.error(format!("Could not change the sound: {reason}"));
        }
    }
}

pub async fn run(mut commands: UnboundedReceiver<Command>, events: Events) {
    let mut published = Published::new(events.clone(), Event::Audio);
    let mut backoff = Backoff::new();
    loop {
        let spawned = process::command("pw-dump", ["--monitor", "--no-colors"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        let reason = match spawned {
            Err(error) => process::missing("pw-dump", &error),
            Ok(mut child) => {
                let Some(stdout) = child.stdout.take() else {
                    return;
                };
                let mut lines = BufReader::new(stdout).lines();
                let mut graph = Graph::default();
                let mut document = String::new();
                loop {
                    tokio::select! {
                        line = lines.next_line() => {
                            let Ok(Some(line)) = line else {
                                break;
                            };
                            document.push_str(&line);
                            document.push('\n');
                            if line != "]" {
                                continue;
                            }
                            if graph.apply(&document).is_ok() {
                                backoff.reset();
                                match graph.audio() {
                                    Some(audio) => published.ready(audio),
                                    None => published.unavailable("No sound output found"),
                                }
                            }
                            document = String::new();
                        }
                        command = commands.recv() => {
                            let Some(command) = command else {
                                return;
                            };
                            execute(command, &mut commands, &published, &events).await;
                        }
                    }
                }
                "PipeWire is not running".to_owned()
            }
        };
        published.unavailable(&reason);
        let wait = backoff.wait();
        tokio::pin!(wait);
        loop {
            tokio::select! {
                () = &mut wait => break,
                command = commands.recv() => {
                    if command.is_none() {
                        return;
                    }
                    events.error(&reason);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_follows_changes_and_removals() {
        let mut graph = Graph::default();
        assert_eq!(graph.audio(), None);
        graph
            .apply(
                r#"[
                {"id":0,"type":"PipeWire:Interface:Core","info":{"props":{}}},
                {"id":39,"props":{"metadata.name":"default"},"metadata":[
                    {"subject":0,"key":"default.audio.sink","value":{"name":"usb"}}]},
                {"id":52,"info":{"props":{"media.class":"Audio/Sink","node.name":"hdmi","node.description":"Screen"},
                    "params":{"Props":[{"channelVolumes":[1.0,1.0],"mute":false}]}}},
                {"id":53,"info":{"props":{"media.class":"Audio/Sink","node.name":"usb","node.description":"Headset"},
                    "params":{"Props":[{"channelVolumes":[0.512,0.4],"mute":true},{"params":[]}]}}},
                {"id":60,"info":{"props":{"media.class":"Stream/Output/Audio","node.name":7}}}]"#,
            )
            .unwrap();
        let audio = graph.audio().unwrap();
        assert_eq!((audio.volume_percent, audio.muted), (80, true));
        assert_eq!(audio.outputs.len(), 2);
        assert!(audio.outputs[1].active);
        assert_eq!(audio.outputs[1].name, "Headset");

        graph
            .apply(r#"[{"id":53,"info":null},{"id":"bad"},{"id":39,"props":{"metadata.name":"default"},"metadata":[{"subject":0,"key":"default.audio.sink","value":{"name":"hdmi"}}]}]"#)
            .unwrap();
        let audio = graph.audio().unwrap();
        assert_eq!((audio.volume_percent, audio.muted), (100, false));
        assert_eq!(audio.outputs.len(), 1);
        assert!(graph.apply("[{").is_err());
    }

    #[test]
    fn volume_is_limited() {
        assert_eq!(
            arguments(&Command::SetVolume(250)).unwrap(),
            ["set-volume", DEFAULT_SINK, "100%"]
        );
        assert_eq!(arguments(&Command::ScanWifi), None);
    }
}
