use crate::library::RecentLaunch;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TileSize {
    Small,
    Wide,
    Large,
}

impl TileSize {
    pub fn next(self) -> Self {
        match self {
            Self::Small => Self::Wide,
            Self::Wide => Self::Large,
            Self::Large => Self::Small,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedTile {
    pub id: String,
    pub size: TileSize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "value")]
pub enum Background {
    Bundled(String),
    Color(String),
    Image(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub accent: String,
    pub reduced_motion: bool,
    pub background: Background,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            accent: "#3f9b46".to_owned(),
            reduced_motion: false,
            background: Background::Bundled("terrace".to_owned()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub username: Option<String>,
    pub status: String,
    pub avatar: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    pub overlay_button: String,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            overlay_button: "BTN_MODE".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayMode {
    pub output: String,
    pub mode: String,
    pub scale: String,
    pub x: i32,
    pub y: i32,
    pub transform: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub appearance: Appearance,
    pub profile: Profile,
    pub input: Input,
    pub displays: Vec<DisplayMode>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub do_not_disturb: bool,
    pub hidden: Vec<String>,
    pub tiles: Vec<PinnedTile>,
    pub recents: Vec<RecentLaunch>,
}

pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = value.to_be_bytes();
    Some([red, green, blue])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_and_state_round_trip() {
        let config = Config::default();
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);

        let state = State {
            tiles: vec![PinnedTile {
                id: "steam:1".to_owned(),
                size: TileSize::Large,
            }],
            ..State::default()
        };
        let text = toml::to_string_pretty(&state).unwrap();
        assert_eq!(toml::from_str::<State>(&text).unwrap(), state);
    }

    #[test]
    fn partial_config_uses_defaults() {
        let config: Config = toml::from_str("[appearance]\nreduced_motion = true").unwrap();
        assert!(config.appearance.reduced_motion);
        assert_eq!(config.appearance.accent, Appearance::default().accent);
    }

    #[test]
    fn colors_are_validated() {
        assert_eq!(parse_color("#3f9b46"), Some([63, 155, 70]));
        for invalid in ["3f9b46", "#fff", "#+12345", "#ééé"] {
            assert_eq!(parse_color(invalid), None);
        }
    }
}
