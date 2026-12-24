use crate::text::percent_encode;
use onerice_core::library::{Icon, Kind, LibraryEntry, Source};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub struct Installation {
    pub root: PathBuf,
    pub command: Vec<String>,
}

struct Game {
    runner: &'static str,
    app: String,
    title: String,
    art: Option<String>,
}

fn read(path: &Path) -> Value {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn art(value: &Value) -> Option<String> {
    text(value, "art_square").or_else(|| text(value, "art_cover"))
}

fn catalog(value: &Value, key: &str) -> HashMap<String, (String, Option<String>)> {
    items(value, key)
        .filter_map(|game| Some((text(game, "app_name")?, (text(game, "title")?, art(game)))))
        .collect()
}

fn from_catalog(
    runner: &'static str,
    apps: impl Iterator<Item = String>,
    catalog: &HashMap<String, (String, Option<String>)>,
) -> Vec<Game> {
    apps.filter_map(|app| {
        let (title, art) = catalog.get(&app)?.clone();
        Some(Game {
            runner,
            app,
            title,
            art,
        })
    })
    .collect()
}

fn games(root: &Path) -> Vec<Game> {
    let cache = root.join("store_cache");
    let mut games = Vec::new();

    let epic = catalog(&read(&cache.join("legendary_library.json")), "library");
    let installed = read(&root.join("legendaryConfig/legendary/installed.json"));
    for (app, game) in installed.as_object().into_iter().flatten() {
        if game["is_dlc"] == Value::Bool(true) {
            continue;
        }
        let known = epic.get(app);
        if let Some(title) = known
            .map(|(title, _)| title.clone())
            .or_else(|| text(game, "title"))
        {
            games.push(Game {
                runner: "legendary",
                app: app.clone(),
                title,
                art: known.and_then(|(_, art)| art.clone()),
            });
        }
    }

    let installed = read(&root.join("gog_store/installed.json"));
    games.extend(from_catalog(
        "gog",
        items(&installed, "installed")
            .filter(|game| game["is_dlc"] != Value::Bool(true))
            .filter_map(|game| text(game, "appName")),
        &catalog(&read(&cache.join("gog_library.json")), "games"),
    ));

    let installed = read(&root.join("nile_config/nile/installed.json"));
    games.extend(from_catalog(
        "nile",
        installed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|game| text(game, "id")),
        &catalog(&read(&cache.join("nile_library.json")), "library"),
    ));

    let sideloaded = read(&root.join("sideload_apps/library.json"));
    games.extend(
        items(&sideloaded, "games")
            .filter(|game| game["is_installed"] == Value::Bool(true))
            .filter_map(|game| {
                Some(Game {
                    runner: "sideload",
                    app: text(game, "app_name")?,
                    title: text(game, "title")?,
                    art: art(game),
                })
            }),
    );
    games
}

fn local_file(root: &Path, app: &str, art: Option<&str>) -> Option<PathBuf> {
    let from_art = art
        .map(|art| PathBuf::from(art.strip_prefix("file://").unwrap_or(art)))
        .filter(|path| path.is_absolute() && path.is_file());
    from_art.or_else(|| {
        if app.contains('/') {
            return None;
        }
        ["png", "jpg"]
            .map(|extension| root.join("icons").join(format!("{app}.{extension}")))
            .into_iter()
            .find(|path| path.is_file())
    })
}

pub fn scan(installation: &Installation) -> Vec<LibraryEntry> {
    games(&installation.root)
        .into_iter()
        .map(|game| {
            let artwork = local_file(&installation.root, &game.app, game.art.as_deref());
            let mut command = installation.command.clone();
            command.push("--no-gui".to_owned());
            command.push(format!(
                "heroic://launch?appName={}&runner={}",
                percent_encode(&game.app),
                game.runner
            ));
            LibraryEntry {
                id: format!("heroic:{}:{}", game.runner, game.app),
                name: game.title,
                source: Source::Heroic,
                kind: Kind::Game,
                icon: artwork.clone().map_or(Icon::Missing, Icon::File),
                artwork,
                command,
                working_directory: None,
                terminal: false,
                removable: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_store() {
        let root = crate::testing::directory("heroic");
        let cover = root.join("cover.png");
        fs::write(&cover, "").unwrap();
        for (path, text) in [
            (
                "legendaryConfig/legendary/installed.json",
                r#"{"Epic1":{"title":"Epic Game","is_dlc":false},"Dlc":{"title":"Dlc","is_dlc":true}}"#.to_owned(),
            ),
            (
                "gog_store/installed.json",
                r#"{"installed":[{"appName":"12"},{"appName":"unknown"}]}"#.to_owned(),
            ),
            (
                "store_cache/gog_library.json",
                r#"{"games":[{"app_name":"12","title":"Gog Game","art_square":"https://example.org/a.jpg"},{"app_name":"13","title":"Not installed"}]}"#.to_owned(),
            ),
            ("nile_config/nile/installed.json", "{broken".to_owned()),
            (
                "sideload_apps/library.json",
                format!(
                    r#"{{"games":[{{"app_name":"a b","title":"Side","is_installed":true,"art_cover":"file://{}"}}]}}"#,
                    cover.display()
                ),
            ),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let entries = scan(&Installation {
            root: root.clone(),
            command: vec!["heroic".to_owned()],
        });
        let ids: Vec<_> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "heroic:legendary:Epic1",
                "heroic:gog:12",
                "heroic:sideload:a b"
            ]
        );
        assert_eq!(entries[1].artwork, None);
        assert_eq!(entries[2].artwork, Some(cover));
        assert_eq!(
            entries[2].command[2],
            "heroic://launch?appName=a%20b&runner=sideload"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
