use onerice_core::config::DisplayMode;
use serde::Deserialize;
use std::env;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: f64,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub transform: u8,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub available_modes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh: f64,
}

impl Mode {
    pub fn parse(text: &str) -> Option<Self> {
        let (size, refresh) = text.split_once('@')?;
        let (width, height) = size.split_once('x')?;
        let refresh: f64 = refresh.trim_end_matches("Hz").parse().ok()?;
        let mode = Self {
            width: width.parse().ok()?,
            height: height.parse().ok()?,
            refresh,
        };
        (mode.width > 0 && mode.height > 0 && refresh.is_finite() && refresh > 0.0).then_some(mode)
    }

    pub fn text(self) -> String {
        format!("{}x{}@{:.2}", self.width, self.height, self.refresh)
    }
}

impl Monitor {
    pub fn modes(&self) -> Vec<Mode> {
        let mut modes: Vec<_> = self
            .available_modes
            .iter()
            .filter_map(|mode| Mode::parse(mode))
            .collect();
        modes.sort_by(|left, right| {
            (right.width, right.height)
                .cmp(&(left.width, left.height))
                .then(right.refresh.total_cmp(&left.refresh))
        });
        modes.dedup();
        modes
    }

    pub fn current(&self) -> DisplayMode {
        let mode = Mode {
            width: self.width,
            height: self.height,
            refresh: self.refresh_rate,
        };
        DisplayMode {
            output: self.name.clone(),
            mode: mode.text(),
            scale: self.scale.to_string(),
            x: self.x,
            y: self.y,
            transform: self.transform,
        }
    }

    pub fn matches(&self, wanted: &DisplayMode) -> bool {
        let (Some(mode), Ok(scale)) = (Mode::parse(&wanted.mode), wanted.scale.parse::<f64>())
        else {
            return false;
        };
        self.width == mode.width
            && self.height == mode.height
            && (self.refresh_rate - mode.refresh).abs() < 0.1
            && (self.scale - scale).abs() < 0.01
            && self.transform == wanted.transform
    }
}

fn lua_string(text: &str) -> Option<String> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("\"{escaped}\""))
}

fn monitor_statement(display: &DisplayMode) -> Option<String> {
    let output = lua_string(&display.output)?;
    let mode = Mode::parse(&display.mode)?.text();
    let scale: f64 = display.scale.parse().ok()?;
    if !(0.25..=10.0).contains(&scale) || display.transform > 7 {
        return None;
    }
    Some(format!(
        "hl.monitor({{ output = {output}, mode = \"{mode}\", position = \"{}x{}\", scale = {scale}, transform = {} }})",
        display.x, display.y, display.transform
    ))
}

fn request(command: &str) -> io::Result<String> {
    let (Some(runtime), Some(instance)) = (
        env::var_os("XDG_RUNTIME_DIR"),
        env::var_os("HYPRLAND_INSTANCE_SIGNATURE"),
    ) else {
        return Err(io::Error::other("Hyprland is not running in this session"));
    };
    let path = PathBuf::from(runtime)
        .join("hypr")
        .join(instance)
        .join(".socket.sock");
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(command.as_bytes())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply)
}

pub fn monitors() -> io::Result<Vec<Monitor>> {
    let monitors: Vec<Monitor> =
        serde_json::from_str(&request("j/monitors all")?).map_err(io::Error::other)?;
    Ok(monitors
        .into_iter()
        .filter(|monitor| !monitor.disabled)
        .collect())
}

pub fn version() -> io::Result<String> {
    let reply = request("version")?;
    Ok(reply
        .split_whitespace()
        .nth(1)
        .unwrap_or("Unknown")
        .to_owned())
}

pub fn apply(display: &DisplayMode) -> io::Result<()> {
    let statement = monitor_statement(display)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Display mode is not valid"))?;
    let reply = request(&format!("eval {statement}"))?;
    if reply.trim() == "ok" {
        Ok(())
    } else {
        Err(io::Error::other(reply.trim().to_owned()))
    }
}

pub fn restore(displays: &[DisplayMode]) -> io::Result<()> {
    if displays.is_empty() {
        return Ok(());
    }
    let monitors = monitors()?;
    for display in displays {
        let Some(monitor) = monitors
            .iter()
            .find(|monitor| monitor.name == display.output)
        else {
            continue;
        };
        let supported = Mode::parse(&display.mode).is_some_and(|mode| {
            monitor
                .modes()
                .iter()
                .any(|candidate| candidate.text() == mode.text())
        });
        if supported && !monitor.matches(display) {
            apply(display)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display() -> DisplayMode {
        DisplayMode {
            output: "DP-1".to_owned(),
            mode: "1920x1080@180.00".to_owned(),
            scale: "1.25".to_owned(),
            x: -1920,
            y: 0,
            transform: 1,
        }
    }

    #[test]
    fn builds_monitor_statement() {
        assert_eq!(
            monitor_statement(&display()).unwrap(),
            "hl.monitor({ output = \"DP-1\", mode = \"1920x1080@180.00\", position = \"-1920x0\", scale = 1.25, transform = 1 })"
        );
    }

    #[test]
    fn rejects_or_escapes_hostile_values() {
        let mut hostile = display();
        hostile.output = "a\" }) os.exit() --".to_owned();
        assert!(monitor_statement(&hostile).unwrap().contains("a\\\" })"));
        hostile.output = "a\nb".to_owned();
        assert_eq!(monitor_statement(&hostile), None);
        for scale in ["nan", "0", "1 })"] {
            let mut invalid = display();
            invalid.scale = scale.to_owned();
            assert_eq!(monitor_statement(&invalid), None);
        }
    }

    #[test]
    fn parses_modes() {
        assert_eq!(
            Mode::parse("2560x1440@143.97Hz").map(Mode::text).as_deref(),
            Some("2560x1440@143.97")
        );
        for invalid in ["", "1920x1080", "0x0@60Hz", "1920x1080@nan"] {
            assert_eq!(Mode::parse(invalid), None);
        }
    }
}
