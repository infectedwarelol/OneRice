use onerice_core::library::{Icon, Kind, LibraryEntry, Source};
use std::collections::BTreeMap;
use std::fs;
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;

const MAXIMUM_DEPTH: usize = 32;
const FULLY_INSTALLED: u32 = 4;
const REDISTRIBUTABLES: &str = "228980";
const PORTRAITS: [&str; 2] = ["library_600x900.jpg", "library_capsule.jpg"];
const LANDSCAPES: [&str; 3] = ["library_header.jpg", "header.jpg", "library_hero.jpg"];

#[derive(Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Section(BTreeMap<String, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Section(values) => values.get(&key.to_ascii_lowercase()),
            Self::Text(_) => None,
        }
    }

    fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Self::Text(text) => Some(text),
            Self::Section(_) => None,
        }
    }
}

enum Token {
    Text(String),
    Open,
    Close,
    End,
}

fn next_token(characters: &mut Peekable<Chars<'_>>) -> Option<Token> {
    loop {
        let Some(character) = characters.next() else {
            return Some(Token::End);
        };
        match character {
            character if character.is_whitespace() => {}
            '/' if characters.peek() == Some(&'/') => {
                characters.by_ref().find(|character| *character == '\n');
            }
            '{' => return Some(Token::Open),
            '}' => return Some(Token::Close),
            '"' => {
                let mut text = String::new();
                loop {
                    match characters.next()? {
                        '"' => return Some(Token::Text(text)),
                        '\\' => match characters.next()? {
                            'n' => text.push('\n'),
                            't' => text.push('\t'),
                            other => text.push(other),
                        },
                        other => text.push(other),
                    }
                }
            }
            first => {
                let mut text = String::from(first);
                while let Some(character) = characters.next_if(|character| {
                    !character.is_whitespace() && !matches!(character, '{' | '}' | '"')
                }) {
                    text.push(character);
                }
                return Some(Token::Text(text));
            }
        }
    }
}

fn parse_section(characters: &mut Peekable<Chars<'_>>, depth: usize) -> Option<Value> {
    if depth > MAXIMUM_DEPTH {
        return None;
    }
    let mut values = BTreeMap::new();
    loop {
        let key = match next_token(characters)? {
            Token::Text(key) => key.to_ascii_lowercase(),
            Token::Close if depth > 0 => return Some(Value::Section(values)),
            Token::End if depth == 0 => return Some(Value::Section(values)),
            _ => return None,
        };
        let value = match next_token(characters)? {
            Token::Text(text) => Value::Text(text),
            Token::Open => parse_section(characters, depth + 1)?,
            Token::Close | Token::End => return None,
        };
        values.insert(key, value);
    }
}

pub fn parse_vdf(text: &str) -> Option<Value> {
    parse_section(&mut text.chars().peekable(), 0)
}

pub struct Installation {
    pub root: PathBuf,
    pub command: Vec<String>,
}

pub fn library_folders(root: &Path) -> Vec<PathBuf> {
    let mut folders = vec![root.to_owned()];
    let document = fs::read_to_string(root.join("steamapps/libraryfolders.vdf"))
        .ok()
        .and_then(|text| parse_vdf(&text));
    if let Some(Value::Section(entries)) = document
        .as_ref()
        .and_then(|document| document.get("libraryfolders"))
    {
        for (key, value) in entries {
            if !key.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let path = match value {
                Value::Text(path) => Some(path.as_str()),
                Value::Section(_) => value.text("path"),
            };
            if let Some(path) = path.map(PathBuf::from).filter(|path| path.is_absolute())
                && !folders.iter().any(|folder| same_directory(folder, &path))
            {
                folders.push(path);
            }
        }
    }
    folders
}

fn same_directory(left: &Path, right: &Path) -> bool {
    left == right
        || matches!((left.canonicalize(), right.canonicalize()), (Ok(left), Ok(right)) if left == right)
}

fn is_tool(id: &str, name: &str, directory: Option<&Path>) -> bool {
    id == REDISTRIBUTABLES
        || name.starts_with("Steam Linux Runtime")
        || name == "Proton"
        || name.starts_with("Proton ")
        || directory.is_some_and(|directory| directory.join("toolmanifest.vdf").exists())
}

fn artwork(root: &Path, id: &str) -> Option<PathBuf> {
    let users = fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten();
    for user in users {
        for extension in ["png", "jpg"] {
            let custom = user
                .path()
                .join("config/grid")
                .join(format!("{id}p.{extension}"));
            if custom.is_file() {
                return Some(custom);
            }
        }
    }
    let cache = root.join("appcache/librarycache");
    let directory = cache.join(id);
    let mut directories = vec![directory.clone()];
    directories.extend(
        fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|child| child.path())
            .filter(|path| path.is_dir()),
    );
    for names in [PORTRAITS.as_slice(), LANDSCAPES.as_slice()] {
        for name in names {
            let legacy = cache.join(format!("{id}_{name}"));
            if let Some(found) = directories
                .iter()
                .map(|directory| directory.join(name))
                .chain([legacy])
                .find(|path| path.is_file())
            {
                return Some(found);
            }
        }
    }
    None
}

pub fn parse_manifest(
    text: &str,
    steamapps: &Path,
    installation: &Installation,
) -> Option<LibraryEntry> {
    let document = parse_vdf(text)?;
    let state = document.get("AppState")?;
    let id = state
        .text("appid")
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))?;
    let name = state.text("name").filter(|name| !name.is_empty())?;
    let flags: u32 = state.text("StateFlags")?.parse().ok()?;
    let directory = state
        .text("installdir")
        .filter(|directory| !directory.is_empty() && !directory.contains('/'))
        .map(|directory| steamapps.join("common").join(directory));
    if flags & FULLY_INSTALLED == 0 || is_tool(id, name, directory.as_deref()) {
        return None;
    }
    let mut command = installation.command.clone();
    command.push(format!("steam://rungameid/{id}"));
    Some(LibraryEntry {
        id: format!("steam:{id}"),
        name: name.to_owned(),
        source: Source::Steam,
        kind: Kind::Game,
        icon: Icon::Named(format!("steam_icon_{id}")),
        artwork: artwork(&installation.root, id),
        command,
        working_directory: None,
        terminal: false,
        removable: true,
    })
}

pub fn scan(installation: &Installation) -> Vec<LibraryEntry> {
    let mut entries = Vec::new();
    for folder in library_folders(&installation.root) {
        let steamapps = folder.join("steamapps");
        for child in fs::read_dir(&steamapps).into_iter().flatten().flatten() {
            let name = child.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            if let Ok(bytes) = fs::read(child.path()) {
                entries.extend(parse_manifest(
                    &String::from_utf8_lossy(&bytes),
                    &steamapps,
                    installation,
                ));
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str, name: &str, flags: u32, directory: &str) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"{directory}\"\n\t\"UserConfig\"\n\t{{\n\t}}\n}}\n"
        )
    }

    #[test]
    fn vdf_handles_nesting_escapes_and_comments() {
        let document = parse_vdf(
            "// note\n\"Root\" { \"Path\" \"C:\\\\Games \\\"x\\\"\" bare 5 \"Inner\" { } }",
        )
        .unwrap();
        let root = document.get("root").unwrap();
        assert_eq!(root.text("path"), Some("C:\\Games \"x\""));
        assert_eq!(root.text("BARE"), Some("5"));
        assert_eq!(root.get("inner"), Some(&Value::Section(BTreeMap::new())));
    }

    #[test]
    fn malformed_vdf_is_rejected() {
        let nested = "\"a\" {".repeat(5000);
        for text in [
            "\"a\"",
            "\"a\" {",
            "}",
            "\"a\" }",
            "\"open",
            nested.as_str(),
        ] {
            assert_eq!(parse_vdf(text), None);
        }
    }

    #[test]
    fn scans_every_library_and_skips_tools() {
        let root = crate::testing::directory("steam");
        let other = root.join("other");
        for path in [
            "steamapps/common/Tool",
            "appcache/librarycache/10/abc",
            "other/steamapps",
        ] {
            fs::create_dir_all(root.join(path)).unwrap();
        }
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                root.display(),
                other.display()
            ),
        )
        .unwrap();
        fs::write(root.join("steamapps/common/Tool/toolmanifest.vdf"), "").unwrap();
        let portrait = root.join("appcache/librarycache/10/abc/library_capsule.jpg");
        fs::write(&portrait, "").unwrap();
        for (folder, id, name, flags, directory) in [
            (&root, "10", "Counter-Strike", 6, "Half-Life"),
            (&root, "20", "Downloading", 1026, "Downloading"),
            (&root, "30", "Custom Tool", 4, "Tool"),
            (&root, "1493710", "Proton Experimental", 4, "Proton"),
            (&other, "40", "Portal", 4, "Portal"),
        ] {
            fs::write(
                folder.join(format!("steamapps/appmanifest_{id}.acf")),
                manifest(id, name, flags, directory),
            )
            .unwrap();
        }
        let installation = Installation {
            root: root.clone(),
            command: vec!["steam".to_owned()],
        };
        let mut entries = scan(&installation);
        entries.sort_by(|left, right| left.id.cmp(&right.id));
        let ids: Vec<_> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["steam:10", "steam:40"]);
        assert_eq!(entries[0].artwork.as_ref(), Some(&portrait));
        assert_eq!(entries[0].command, ["steam", "steam://rungameid/10"]);
        fs::remove_dir_all(root).unwrap();
    }
}
