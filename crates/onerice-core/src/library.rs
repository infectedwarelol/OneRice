use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Desktop,
    Steam,
    Lutris,
    Heroic,
    Flatpak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Game,
    App,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    Named(String),
    File(PathBuf),
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryEntry {
    pub id: String,
    pub name: String,
    pub source: Source,
    pub kind: Kind,
    pub icon: Icon,
    pub artwork: Option<PathBuf>,
    pub command: Vec<String>,
    pub working_directory: Option<PathBuf>,
    pub terminal: bool,
    pub removable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentLaunch {
    pub id: String,
    pub launched_at: u64,
}

pub const RECENT_LIMIT: usize = 24;

pub fn record_launch(recents: &mut Vec<RecentLaunch>, id: &str, launched_at: u64) {
    recents.retain(|recent| recent.id != id);
    recents.insert(
        0,
        RecentLaunch {
            id: id.to_owned(),
            launched_at,
        },
    );
    recents.truncate(RECENT_LIMIT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaunch_moves_entry_to_front_without_duplicates() {
        let mut recents = Vec::new();
        record_launch(&mut recents, "a", 1);
        record_launch(&mut recents, "b", 2);
        record_launch(&mut recents, "a", 3);
        let ids: Vec<_> = recents.iter().map(|recent| recent.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(recents[0].launched_at, 3);
    }

    #[test]
    fn recents_are_bounded() {
        let mut recents = Vec::new();
        for index in 0..40 {
            record_launch(&mut recents, &index.to_string(), index);
        }
        assert_eq!(recents.len(), RECENT_LIMIT);
        assert_eq!(recents[0].id, "39");
    }
}
