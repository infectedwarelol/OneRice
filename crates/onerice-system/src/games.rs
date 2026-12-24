use onerice_core::library::{Kind, LibraryEntry, Source};
use std::collections::HashSet;
use std::fs;
use std::sync::{Arc, Mutex, PoisonError};

pub const MARKER: &str = "ONERICE_GAME";

#[derive(Clone, Default)]
pub struct Games(Arc<Mutex<HashSet<String>>>);

pub fn marks_process(entry: &LibraryEntry) -> bool {
    entry.kind == Kind::Game && matches!(entry.source, Source::Desktop | Source::Flatpak)
}

fn matches(launched: &HashSet<String>, environment: &[u8], class: &str) -> bool {
    let known =
        |source: &str, id: &str| !id.is_empty() && launched.contains(&format!("{source}:{id}"));
    if class
        .strip_prefix("steam_app_")
        .is_some_and(|id| known("steam", id))
        || known("flatpak", class)
    {
        return true;
    }
    let mut heroic_app = None;
    let mut heroic_runner = None;
    for variable in environment.split(|byte| *byte == 0) {
        let Ok(variable) = std::str::from_utf8(variable) else {
            continue;
        };
        let Some((name, value)) = variable.split_once('=') else {
            continue;
        };
        let owned = match name {
            MARKER => launched.contains(value),
            "SteamAppId" | "SteamGameId" => known("steam", value),
            "LUTRIS_GAME_UUID" => launched.iter().any(|id| id.starts_with("lutris:")),
            "HEROIC_APP_NAME" => {
                heroic_app = Some(value);
                false
            }
            "HEROIC_APP_RUNNER" => {
                heroic_runner = Some(value);
                false
            }
            _ => false,
        };
        if owned {
            return true;
        }
    }
    matches!((heroic_runner, heroic_app), (Some(runner), Some(app)) if known("heroic", &format!("{runner}:{app}")))
}

impl Games {
    pub fn launched(&self, entry: &LibraryEntry) {
        if entry.kind == Kind::Game {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(entry.id.clone());
        }
    }

    pub fn any_launched(&self) -> bool {
        !self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    pub fn owns(&self, pid: i32, class: &str) -> bool {
        let environment = fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
        matches(
            &self.0.lock().unwrap_or_else(PoisonError::into_inner),
            &environment,
            class,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_matched_to_launched_games() {
        let launched = HashSet::from(
            [
                "steam:10",
                "desktop:doom",
                "heroic:gog:12",
                "flatpak:org.example.Game",
            ]
            .map(str::to_owned),
        );
        let owns = |environment: &str, class| matches(&launched, environment.as_bytes(), class);
        assert!(owns("", "steam_app_10"));
        assert!(owns("A=1\0SteamAppId=10\0", "game"));
        assert!(owns("ONERICE_GAME=desktop:doom\0", "doom"));
        assert!(owns("HEROIC_APP_NAME=12\0HEROIC_APP_RUNNER=gog\0", "game"));
        assert!(owns("", "org.example.Game"));
        assert!(!owns("SteamAppId=11\0", "steam_app_11"));
        assert!(!owns("SteamAppId=0\0HOME=/x\0", "steam"));
        assert!(!owns("LUTRIS_GAME_UUID=1\0", "game"));
        assert!(!owns("HEROIC_APP_NAME=12\0", ""));
    }
}
