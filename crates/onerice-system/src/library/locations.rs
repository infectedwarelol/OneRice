use super::desktop::{self, Environment};
use super::{heroic, lutris, steam};
use std::env;
use std::path::PathBuf;

const STEAM_FLATPAK: &str = "com.valvesoftware.Steam";
const LUTRIS_FLATPAK: &str = "net.lutris.Lutris";
const HEROIC_FLATPAK: &str = "com.heroicgameslauncher.hgl";

pub struct Locations {
    pub applications: Vec<PathBuf>,
    pub steam: Vec<steam::Installation>,
    pub lutris: Vec<lutris::Installation>,
    pub heroic: Vec<heroic::Installation>,
    pub environment: Environment,
}

fn list(name: &str, separator: char) -> Vec<String> {
    env::var(name)
        .unwrap_or_default()
        .split(separator)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

fn base(name: &str, fallback: PathBuf) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(fallback)
}

fn locales() -> Vec<String> {
    let language = env::var("LANGUAGE").unwrap_or_default();
    let message_locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    let main = desktop::locale_candidates(&message_locale);
    if main.is_empty() {
        return main;
    }
    let mut candidates: Vec<String> = language
        .split(':')
        .flat_map(desktop::locale_candidates)
        .collect();
    candidates.extend(main);
    candidates
}

impl Locations {
    pub fn detect() -> Self {
        let home = env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let data = base("XDG_DATA_HOME", home.join(".local/share"));
        let config = base("XDG_CONFIG_HOME", home.join(".config"));
        let cache = base("XDG_CACHE_HOME", home.join(".cache"));
        let mut data_directories = vec![data.clone()];
        let system: Vec<PathBuf> = list("XDG_DATA_DIRS", ':')
            .into_iter()
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .collect();
        if system.is_empty() {
            data_directories.extend(["/usr/local/share", "/usr/share"].map(PathBuf::from));
        } else {
            data_directories.extend(system);
        }
        data_directories.push(data.join("flatpak/exports/share"));
        data_directories.push(PathBuf::from("/var/lib/flatpak/exports/share"));
        let mut applications: Vec<PathBuf> = Vec::new();
        for directory in data_directories {
            let directory = directory.join("applications");
            if !applications.contains(&directory) {
                applications.push(directory);
            }
        }
        let native = |program: &str| vec![program.to_owned()];
        let flatpak = |id: &str| ["flatpak", "run", id].map(str::to_owned).to_vec();
        let sandbox = |id: &str| home.join(".var/app").join(id);
        Self {
            applications,
            steam: vec![
                steam::Installation {
                    root: data.join("Steam"),
                    command: native("steam"),
                },
                steam::Installation {
                    root: home.join(".steam/debian-installation"),
                    command: native("steam"),
                },
                steam::Installation {
                    root: sandbox(STEAM_FLATPAK).join(".local/share/Steam"),
                    command: flatpak(STEAM_FLATPAK),
                },
            ],
            lutris: vec![
                lutris::Installation {
                    data: data.join("lutris"),
                    cache: cache.join("lutris"),
                    command: native("lutris"),
                },
                lutris::Installation {
                    data: sandbox(LUTRIS_FLATPAK).join("data/lutris"),
                    cache: sandbox(LUTRIS_FLATPAK).join("cache/lutris"),
                    command: flatpak(LUTRIS_FLATPAK),
                },
            ],
            heroic: vec![
                heroic::Installation {
                    root: config.join("heroic"),
                    command: native("heroic"),
                },
                heroic::Installation {
                    root: sandbox(HEROIC_FLATPAK).join("config/heroic"),
                    command: flatpak(HEROIC_FLATPAK),
                },
            ],
            environment: Environment {
                locales: locales(),
                desktops: list("XDG_CURRENT_DESKTOP", ':'),
                search_path: env::var_os("PATH")
                    .map(|path| env::split_paths(&path).collect())
                    .unwrap_or_default(),
            },
        }
    }

    pub fn watched(&self) -> Vec<PathBuf> {
        let mut paths = self.applications.clone();
        for installation in &self.steam {
            paths.extend(
                steam::library_folders(&installation.root)
                    .into_iter()
                    .map(|folder| folder.join("steamapps")),
            );
        }
        paths.extend(
            self.lutris
                .iter()
                .map(|installation| installation.data.clone()),
        );
        for installation in &self.heroic {
            for directory in [
                "legendaryConfig/legendary",
                "gog_store",
                "nile_config/nile",
                "sideload_apps",
                "store_cache",
            ] {
                paths.push(installation.root.join(directory));
            }
        }
        paths
    }
}
