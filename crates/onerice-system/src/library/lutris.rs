use onerice_core::library::{Icon, Kind, LibraryEntry, Source};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Installation {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub command: Vec<String>,
}

fn artwork(installation: &Installation, slug: &str) -> Option<PathBuf> {
    [&installation.data, &installation.cache]
        .into_iter()
        .flat_map(|root| [root.join("coverart"), root.join("banners")])
        .flat_map(|directory| {
            ["jpg", "png"].map(|extension| directory.join(format!("{slug}.{extension}")))
        })
        .find(|path| path.is_file())
}

fn read(installation: &Installation, database: &Path) -> rusqlite::Result<Vec<LibraryEntry>> {
    let connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_secs(1))?;
    let mut statement = connection
        .prepare("SELECT id, name, slug, runner FROM games WHERE installed = 1 AND name <> ''")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        ))
    })?;
    Ok(rows
        .flatten()
        .filter(|(_, _, _, runner)| runner != "steam")
        .map(|(id, name, slug, _)| {
            let slug = if slug.contains('/') {
                ""
            } else {
                slug.as_str()
            };
            let mut command = installation.command.clone();
            command.push(format!("lutris:rungameid/{id}"));
            LibraryEntry {
                id: format!("lutris:{id}"),
                name,
                source: Source::Lutris,
                kind: Kind::Game,
                icon: if slug.is_empty() {
                    Icon::Missing
                } else {
                    Icon::Named(format!("lutris_{slug}"))
                },
                artwork: artwork(installation, slug),
                command,
                working_directory: None,
                terminal: false,
                removable: false,
            }
        })
        .collect())
}

pub fn scan(installation: &Installation) -> Vec<LibraryEntry> {
    let database = installation.data.join("pga.db");
    if !database.is_file() {
        return Vec::new();
    }
    read(installation, &database).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_installed_games() {
        let root = crate::testing::directory("lutris");
        let installation = Installation {
            data: root.clone(),
            cache: root.join("cache"),
            command: vec!["lutris".to_owned()],
        };
        assert!(scan(&installation).is_empty());
        let connection = Connection::open(root.join("pga.db")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, runner TEXT, installed INTEGER);
                 INSERT INTO games VALUES (1, 'Celeste', 'celeste', 'linux', 1);
                 INSERT INTO games VALUES (2, 'Gone', 'gone', 'wine', 0);
                 INSERT INTO games VALUES (3, 'Portal', 'portal', 'steam', 1);
                 INSERT INTO games VALUES (4, 'Bare', NULL, NULL, 1);",
            )
            .unwrap();
        fs::create_dir(root.join("coverart")).unwrap();
        let cover = root.join("coverart/celeste.jpg");
        fs::write(&cover, "").unwrap();
        let entries = scan(&installation);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, "lutris:1");
        assert_eq!(entries[0].command, ["lutris", "lutris:rungameid/1"]);
        assert_eq!(entries[0].artwork, Some(cover));
        assert_eq!(entries[1].icon, Icon::Missing);
        fs::write(root.join("pga.db"), "not a database").unwrap();
        assert!(scan(&installation).is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
