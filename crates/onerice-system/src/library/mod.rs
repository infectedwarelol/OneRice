mod desktop;
mod heroic;
mod launch;
mod locations;
mod lutris;
mod steam;
mod watcher;

use crate::events::{Backoff, Events, unix_time};
use crate::games::Games;
use crate::process;
use crate::store::pacman;
use crate::text::percent_decode;
use locations::Locations;
use onerice_core::library::{LibraryEntry, Source};
use onerice_core::service::{Command, Event, Package, PackageSource};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;
use watcher::Watcher;

const LAUNCHER_PRIORITY: [Source; 5] = [
    Source::Steam,
    Source::Lutris,
    Source::Heroic,
    Source::Flatpak,
    Source::Desktop,
];

struct Scan {
    entries: Vec<LibraryEntry>,
    desktop_files: HashMap<String, PathBuf>,
    watched: Vec<PathBuf>,
}

fn launcher_target(command: &[String]) -> Option<String> {
    command.iter().find_map(|argument| {
        if let Some(rest) = argument.strip_prefix("steam://rungameid/") {
            let id = rest.trim_end_matches('/');
            return Some(format!("steam:{id}"));
        }
        if let Some(rest) = argument.strip_prefix("lutris:rungameid/") {
            return Some(format!("lutris:{rest}"));
        }
        let rest = argument.strip_prefix("heroic://launch")?;
        if let Some(query) = rest.trim_start_matches('/').strip_prefix('?') {
            let value = |name: &str| {
                query.split('&').find_map(|pair| {
                    let (key, value) = pair.split_once('=')?;
                    (key == name).then(|| percent_decode(value))
                })
            };
            return Some(format!("heroic:{}:{}", value("runner")?, value("appName")?));
        }
        let (runner, app) = rest.strip_prefix('/')?.split_once('/')?;
        Some(format!("heroic:{runner}:{}", percent_decode(app)))
    })
}

fn deduplicate(mut entries: Vec<LibraryEntry>) -> Vec<LibraryEntry> {
    entries.sort_by_key(|entry| {
        LAUNCHER_PRIORITY
            .iter()
            .position(|source| *source == entry.source)
    });
    let launchers: HashSet<String> = entries
        .iter()
        .filter(|entry| !matches!(entry.source, Source::Desktop | Source::Flatpak))
        .map(|entry| entry.id.clone())
        .collect();
    let mut ids = HashSet::new();
    let mut commands = HashSet::new();
    entries.retain(|entry| {
        let shortcut = matches!(entry.source, Source::Desktop | Source::Flatpak);
        if shortcut
            && launcher_target(&entry.command).is_some_and(|target| launchers.contains(&target))
        {
            return false;
        }
        ids.insert(entry.id.clone())
            && commands.insert((entry.name.to_lowercase(), entry.command.clone()))
    });
    entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.clone()));
    entries
}

fn scan() -> Scan {
    let locations = Locations::detect();
    let mut entries = Vec::new();
    let mut desktop_files = HashMap::new();
    for file in desktop::scan(&locations.applications, &locations.environment) {
        if file.entry.source == Source::Desktop {
            desktop_files.insert(file.entry.id.clone(), file.path);
        }
        entries.push(file.entry);
    }
    entries.extend(locations.steam.iter().flat_map(steam::scan));
    entries.extend(locations.lutris.iter().flat_map(lutris::scan));
    entries.extend(locations.heroic.iter().flat_map(heroic::scan));
    let entries = deduplicate(entries);
    desktop_files.retain(|id, _| entries.iter().any(|entry| entry.id == *id));
    Scan {
        entries,
        desktop_files,
        watched: locations.watched(),
    }
}

async fn find_owners(paths: Vec<PathBuf>) -> HashMap<PathBuf, Option<String>> {
    let mut owners: HashMap<PathBuf, Option<String>> =
        paths.iter().map(|path| (path.clone(), None)).collect();
    let arguments = ["-Qo".into(), "--".into()]
        .into_iter()
        .chain(paths.into_iter().map(PathBuf::into_os_string));
    if let Ok(output) = process::output("pacman", arguments).await {
        for (path, owner) in pacman::parse_owners(&output.stdout) {
            owners.insert(PathBuf::from(path), Some(owner.to_owned()));
        }
    }
    owners
}

struct Library {
    entries: Vec<LibraryEntry>,
    published: Option<Vec<LibraryEntry>>,
    desktop_files: HashMap<String, PathBuf>,
    owners: HashMap<PathBuf, Option<String>>,
    lookup: Option<JoinHandle<HashMap<PathBuf, Option<String>>>>,
    events: Events,
    games: Games,
    packages: UnboundedSender<Command>,
}

impl Library {
    fn owner(&self, entry: &LibraryEntry) -> Option<&str> {
        self.owners
            .get(self.desktop_files.get(&entry.id)?)?
            .as_deref()
    }

    fn accept(&mut self, scan: Scan) {
        self.entries = scan.entries;
        self.desktop_files = scan.desktop_files;
        self.owners
            .retain(|path, _| self.desktop_files.values().any(|known| known == path));
        self.look_up_owners();
        self.publish();
    }

    fn look_up_owners(&mut self) {
        if self.lookup.is_some() {
            return;
        }
        let unknown: Vec<_> = self
            .desktop_files
            .values()
            .filter(|path| !self.owners.contains_key(*path))
            .cloned()
            .collect();
        if !unknown.is_empty() {
            self.lookup = Some(tokio::spawn(find_owners(unknown)));
        }
    }

    fn publish(&mut self) {
        for index in 0..self.entries.len() {
            if self.entries[index].source == Source::Desktop {
                self.entries[index].removable = self.owner(&self.entries[index]).is_some();
            }
        }
        if self.published.as_ref() != Some(&self.entries) {
            self.published = Some(self.entries.clone());
            self.events.send(Event::Library(self.entries.clone()));
        }
    }

    fn find(&self, id: &str) -> Option<&LibraryEntry> {
        let entry = self.entries.iter().find(|entry| entry.id == id);
        if entry.is_none() {
            self.events.error("This entry is no longer installed");
        }
        entry
    }

    fn launch(&self, id: &str) {
        let Some(entry) = self.find(id) else {
            return;
        };
        match launch::start(entry) {
            Ok(()) => {
                self.games.launched(entry);
                self.events.send(Event::Launched {
                    id: entry.id.clone(),
                    launched_at: unix_time(),
                });
            }
            Err(reason) => self
                .events
                .error(format!("Could not start {}: {reason}", entry.name)),
        }
    }

    fn uninstall(&self, id: &str) {
        let Some(entry) = self.find(id) else {
            return;
        };
        let package = |source, id: &str| Package {
            source,
            id: id.to_owned(),
            name: entry.name.clone(),
            version: String::new(),
            summary: String::new(),
            installed: true,
        };
        let package = match entry.source {
            Source::Steam => {
                if let Err(reason) = launch::uninstall_steam(entry) {
                    self.events.error(format!("Could not open Steam: {reason}"));
                }
                return;
            }
            Source::Flatpak if entry.removable => entry
                .id
                .strip_prefix("flatpak:")
                .map(|id| package(PackageSource::Flathub, id)),
            Source::Desktop => self
                .owner(entry)
                .map(|owner| package(PackageSource::Pacman, owner)),
            _ => None,
        };
        match package {
            Some(package) => {
                let _ = self.packages.send(Command::RemovePackage(package));
            }
            None => self
                .events
                .error(format!("{} cannot be removed from here", entry.name)),
        }
    }
}

async fn finished<T>(task: &mut Option<JoinHandle<T>>) -> Option<T> {
    match task {
        Some(running) => {
            let result = running.await.ok();
            *task = None;
            result
        }
        None => std::future::pending().await,
    }
}

async fn wait_for_changes(watcher: &mut Option<Watcher>, backoff: &mut Backoff) {
    if let Some(active) = watcher {
        if active.changed().await {
            return;
        }
        *watcher = None;
    }
    backoff.wait().await;
    *watcher = Watcher::new().ok();
}

pub async fn run(
    mut commands: UnboundedReceiver<Command>,
    packages: UnboundedSender<Command>,
    games: Games,
    events: Events,
) {
    let mut library = Library {
        entries: Vec::new(),
        published: None,
        desktop_files: HashMap::new(),
        owners: HashMap::new(),
        lookup: None,
        events,
        games,
        packages,
    };
    let mut watcher = Watcher::new().ok();
    let mut backoff = Backoff::new();
    let mut scanning = Some(tokio::task::spawn_blocking(scan));
    let mut rescan = false;
    if let Some(watcher) = &mut watcher {
        watcher.watch(&Locations::detect().watched());
    }
    loop {
        tokio::select! {
            result = finished(&mut scanning) => {
                if let Some(result) = result {
                    if let Some(watcher) = &mut watcher {
                        watcher.watch(&result.watched);
                    }
                    library.accept(result);
                }
            }
            owners = finished(&mut library.lookup) => {
                library.owners.extend(owners.unwrap_or_default());
                library.look_up_owners();
                library.publish();
            }
            () = wait_for_changes(&mut watcher, &mut backoff) => rescan = true,
            command = commands.recv() => match command {
                None => return,
                Some(Command::RefreshLibrary) => rescan = true,
                Some(Command::Launch(id)) => library.launch(&id),
                Some(Command::UninstallEntry(id)) => library.uninstall(&id),
                Some(_) => {}
            },
        }
        if rescan && scanning.is_none() {
            rescan = false;
            scanning = Some(tokio::task::spawn_blocking(scan));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::library::{Icon, Kind};

    fn entry(id: &str, source: Source, name: &str, command: &[&str]) -> LibraryEntry {
        LibraryEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            source,
            kind: Kind::Game,
            icon: Icon::Missing,
            artwork: None,
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            working_directory: None,
            terminal: false,
            removable: false,
        }
    }

    #[test]
    fn shortcuts_of_known_games_are_dropped() {
        let entries = deduplicate(vec![
            entry(
                "desktop:Portal",
                Source::Desktop,
                "Portal",
                &["steam", "steam://rungameid/400"],
            ),
            entry(
                "steam:400",
                Source::Steam,
                "Portal",
                &["steam", "steam://rungameid/400"],
            ),
            entry(
                "desktop:Missing",
                Source::Desktop,
                "Missing",
                &["steam", "steam://rungameid/1"],
            ),
            entry(
                "desktop:Hades",
                Source::Desktop,
                "Hades",
                &["xdg-open", "heroic://launch/legendary/Min"],
            ),
            entry("heroic:legendary:Min", Source::Heroic, "Hades", &["heroic"]),
            entry("desktop:a", Source::Desktop, "App", &["app"]),
            entry("desktop:b", Source::Desktop, "app", &["app"]),
        ]);
        let ids: Vec<_> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "desktop:a",
                "heroic:legendary:Min",
                "desktop:Missing",
                "steam:400"
            ]
        );
    }

    #[test]
    fn launcher_links_are_understood() {
        let target = |link: &str| launcher_target(&[link.to_owned()]);
        assert_eq!(
            target("heroic://launch?appName=a%20b&runner=gog").as_deref(),
            Some("heroic:gog:a b")
        );
        assert_eq!(target("lutris:rungameid/7").as_deref(), Some("lutris:7"));
        assert_eq!(target("heroic://launch?appName=x"), None);
        assert_eq!(target("https://example.org"), None);
    }
}
