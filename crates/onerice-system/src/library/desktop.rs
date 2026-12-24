use onerice_core::library::{Icon, Kind, LibraryEntry, Source};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const LAUNCHERS: [&str; 6] = [
    "steam",
    "net.lutris.Lutris",
    "lutris",
    "heroic",
    "com.heroicgameslauncher.hgl",
    "com.valvesoftware.Steam",
];

pub struct Environment {
    pub locales: Vec<String>,
    pub desktops: Vec<String>,
    pub search_path: Vec<PathBuf>,
}

pub struct DesktopFile {
    pub entry: LibraryEntry,
    pub path: PathBuf,
}

pub fn locale_candidates(locale: &str) -> Vec<String> {
    let (locale, modifier) = match locale.split_once('@') {
        Some((locale, modifier)) => (locale, Some(modifier)),
        None => (locale, None),
    };
    let locale = locale.split('.').next().unwrap_or_default();
    if matches!(locale, "" | "C" | "POSIX") {
        return Vec::new();
    }
    let language = locale.split('_').next().unwrap_or_default();
    let mut candidates = Vec::new();
    if let Some(modifier) = modifier {
        candidates.push(format!("{locale}@{modifier}"));
        candidates.push(format!("{language}@{modifier}"));
    }
    candidates.push(locale.to_owned());
    candidates.push(language.to_owned());
    let mut seen = HashSet::new();
    candidates.retain(|candidate| seen.insert(candidate.clone()));
    candidates
}

fn unescape(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        match characters.next() {
            Some('s') => output.push(' '),
            Some('n') => output.push('\n'),
            Some('t') => output.push('\t'),
            Some('r') => output.push('\r'),
            Some('\\') => output.push('\\'),
            Some(other) => {
                output.push('\\');
                output.push(other);
            }
            None => output.push('\\'),
        }
    }
    output
}

fn desktop_group(text: &str) -> HashMap<&str, &str> {
    let mut inside = false;
    let mut values = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            values.entry(key.trim_end()).or_insert(value.trim_start());
        }
    }
    values
}

pub fn split_exec(value: &str) -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' => {
                current.push(characters.next()?);
                started = true;
            }
            character if character.is_whitespace() && !quoted => {
                if started {
                    arguments.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            character => {
                current.push(character);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        arguments.push(current);
    }
    Some(arguments)
}

pub fn expand_exec(value: &str, name: &str, icon: &str, path: &Path) -> Option<Vec<String>> {
    let mut command = Vec::new();
    for argument in split_exec(value)? {
        if argument == "%i" {
            if !icon.is_empty() {
                command.push("--icon".to_owned());
                command.push(icon.to_owned());
            }
            continue;
        }
        let mut expanded = String::with_capacity(argument.len());
        let mut removed = false;
        let mut characters = argument.chars();
        while let Some(character) = characters.next() {
            if character != '%' {
                expanded.push(character);
                continue;
            }
            match characters.next() {
                Some('%') => expanded.push('%'),
                Some('c') => expanded.push_str(name),
                Some('k') => expanded.push_str(&path.to_string_lossy()),
                Some(_) => removed = true,
                None => return None,
            }
        }
        if !(removed && expanded.is_empty()) {
            command.push(expanded);
        }
    }
    command
        .first()
        .is_some_and(|program| !program.is_empty())
        .then_some(command)
}

pub fn executable_exists(program: &str, search_path: &[PathBuf]) -> bool {
    let is_executable = |path: &Path| {
        fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return is_executable(Path::new(program));
    }
    !program.is_empty()
        && search_path
            .iter()
            .any(|directory| is_executable(&directory.join(program)))
}

pub fn parse(
    text: &str,
    desktop_id: &str,
    path: &Path,
    environment: &Environment,
) -> Option<LibraryEntry> {
    let group = desktop_group(text);
    let string = |key: &str| group.get(key).map(|value| unescape(value));
    let enabled = |key: &str| group.get(key).is_some_and(|value| *value == "true");
    let list = |key: &str| -> Option<Vec<&str>> {
        group.get(key).map(|value| {
            value
                .split(';')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .collect()
        })
    };
    if group.get("Type") != Some(&"Application") || enabled("Hidden") || enabled("NoDisplay") {
        return None;
    }
    let current = |names: &[&str]| {
        names
            .iter()
            .any(|name| environment.desktops.iter().any(|desktop| desktop == name))
    };
    if list("OnlyShowIn").is_some_and(|names| !current(&names))
        || list("NotShowIn").is_some_and(|names| current(&names))
    {
        return None;
    }
    if string("TryExec").is_some_and(|program| {
        !program.is_empty() && !executable_exists(&program, &environment.search_path)
    }) {
        return None;
    }
    let name = environment
        .locales
        .iter()
        .find_map(|locale| string(&format!("Name[{locale}]")))
        .or_else(|| string("Name"))
        .filter(|name| !name.is_empty())?;
    let icon_name = string("Icon").unwrap_or_default();
    let stem = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    let command = match string("Exec").filter(|value| !value.trim().is_empty()) {
        Some(value) => expand_exec(&value, &name, &icon_name, path)?,
        None if enabled("DBusActivatable") => {
            vec![
                "gapplication".to_owned(),
                "launch".to_owned(),
                stem.to_owned(),
            ]
        }
        None => return None,
    };
    let flatpak = string("X-Flatpak").filter(|id| !id.is_empty());
    let categories = list("Categories").unwrap_or_default();
    let kind = if categories.contains(&"Game") && !LAUNCHERS.contains(&stem) {
        Kind::Game
    } else {
        Kind::App
    };
    let icon = if icon_name.is_empty() {
        Icon::Missing
    } else if Path::new(&icon_name).is_absolute() {
        Icon::File(PathBuf::from(&icon_name))
    } else {
        Icon::Named(icon_name)
    };
    let source = if flatpak.is_some() {
        Source::Flatpak
    } else {
        Source::Desktop
    };
    let id = match &flatpak {
        Some(_) => format!("flatpak:{stem}"),
        None => format!("desktop:{stem}"),
    };
    Some(LibraryEntry {
        id,
        name,
        source,
        kind,
        icon,
        artwork: None,
        command,
        working_directory: string("Path")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute()),
        terminal: enabled("Terminal"),
        removable: flatpak.as_deref() == Some(stem),
    })
}

fn collect(directory: &Path, prefix: &str, depth: usize, files: &mut Vec<(String, PathBuf)>) {
    let Ok(children) = fs::read_dir(directory) else {
        return;
    };
    for child in children.flatten() {
        let path = child.path();
        let name = child.file_name().to_string_lossy().into_owned();
        if path.extension() == Some(OsStr::new("desktop")) {
            files.push((format!("{prefix}{name}"), path));
        } else if depth > 0 && path.is_dir() {
            collect(&path, &format!("{prefix}{name}-"), depth - 1, files);
        }
    }
}

pub fn scan(directories: &[PathBuf], environment: &Environment) -> Vec<DesktopFile> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for directory in directories {
        let mut files = Vec::new();
        collect(directory, "", 4, &mut files);
        files.sort();
        for (id, path) in files {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            if let Some(entry) = parse(&String::from_utf8_lossy(&bytes), &id, &path, environment) {
                result.push(DesktopFile { entry, path });
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment() -> Environment {
        Environment {
            locales: locale_candidates("de_AT.UTF-8@euro"),
            desktops: vec!["Hyprland".to_owned()],
            search_path: vec![PathBuf::from("/usr/bin")],
        }
    }

    fn parse_text(body: &str) -> Option<LibraryEntry> {
        parse(
            &format!("[Desktop Entry]\nType=Application\n{body}"),
            "org.example.App.desktop",
            Path::new("/apps/org.example.App.desktop"),
            &environment(),
        )
    }

    #[test]
    fn exec_quotes_and_field_codes_are_expanded() {
        let expand = |text| expand_exec(text, "My App", "my-icon", Path::new("/a/b.desktop"));
        assert_eq!(
            expand(r#""/opt/My App/run" --title=%c %U %i 100%% "a \"b\" \$HOME" "" %k"#).unwrap(),
            [
                "/opt/My App/run",
                "--title=My App",
                "--icon",
                "my-icon",
                "100%",
                "a \"b\" $HOME",
                "",
                "/a/b.desktop"
            ]
        );
        assert_eq!(expand("app; rm -rf /").unwrap(), ["app;", "rm", "-rf", "/"]);
        for invalid in ["\"open", "", "app %", "%f"] {
            assert_eq!(expand(invalid), None);
        }
    }

    #[test]
    fn localized_name_and_groups() {
        let entry = parse_text(
            "Name=Files\nName[de]=Dateien\nName[fr]=Fichiers\nExec=files %U\nIcon=/x/y.png\nTerminal=true\nCategories=Game;\n[Desktop Action new]\nName=New\nExec=other\n",
        )
        .unwrap();
        assert_eq!(entry.name, "Dateien");
        assert_eq!(entry.command, ["files"]);
        assert_eq!(entry.icon, Icon::File("/x/y.png".into()));
        assert_eq!(entry.kind, Kind::Game);
        assert_eq!(entry.id, "desktop:org.example.App");
        assert!(entry.terminal && !entry.removable);
    }

    #[test]
    fn invisible_entries_are_skipped() {
        for body in [
            "Name=A\nExec=a\nNoDisplay=true",
            "Name=A\nExec=a\nHidden=true",
            "Name=A\nExec=a\nOnlyShowIn=KDE;",
            "Name=A\nExec=a\nNotShowIn=GNOME;Hyprland;",
            "Name=A\nExec=a\nTryExec=surely-not-installed-anywhere",
            "Name=A",
            "Exec=a",
        ] {
            assert!(parse_text(body).is_none(), "{body}");
        }
        assert!(parse_text("Name=A\nExec=a\nOnlyShowIn=Hyprland;\nTryExec=env").is_some());
        assert!(parse("\0garbage", "x.desktop", Path::new("/x"), &environment()).is_none());
    }

    #[test]
    fn flatpak_exports_are_recognized() {
        let entry = parse_text("Name=A\nExec=/usr/bin/flatpak run org.example.App @@u %U @@\nX-Flatpak=org.example.App").unwrap();
        assert_eq!(entry.id, "flatpak:org.example.App");
        assert_eq!(entry.source, Source::Flatpak);
        assert!(entry.removable);
    }

    #[test]
    fn earlier_directory_wins_even_when_hidden() {
        let root = crate::testing::directory("desktop-precedence");
        let (user, system) = (root.join("user"), root.join("system"));
        fs::create_dir_all(user.join("kde")).unwrap();
        fs::create_dir_all(&system).unwrap();
        let text = |name: &str, extra: &str| {
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec=a\n{extra}")
        };
        fs::write(user.join("a.desktop"), text("User", "")).unwrap();
        fs::write(system.join("a.desktop"), text("System", "")).unwrap();
        fs::write(user.join("b.desktop"), text("B", "Hidden=true")).unwrap();
        fs::write(system.join("b.desktop"), text("B", "")).unwrap();
        fs::write(user.join("kde/c.desktop"), text("C", "")).unwrap();
        let found = scan(&[user, system], &environment());
        let names: Vec<_> = found
            .iter()
            .map(|file| (file.entry.id.as_str(), file.entry.name.as_str()))
            .collect();
        assert_eq!(names, [("desktop:a", "User"), ("desktop:kde-c", "C")]);
        fs::remove_dir_all(root).unwrap();
    }
}
