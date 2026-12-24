use super::desktop::executable_exists;
use crate::games::{MARKER, marks_process};
use onerice_core::library::LibraryEntry;
use std::env;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

const TERMINALS: [(&str, &[&str]); 10] = [
    ("xdg-terminal-exec", &[]),
    ("kitty", &[]),
    ("foot", &[]),
    ("alacritty", &["-e"]),
    ("ghostty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("xfce4-terminal", &["-x"]),
    ("xterm", &["-e"]),
];

fn search_path() -> Vec<PathBuf> {
    env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect())
        .unwrap_or_default()
}

fn terminal_command(
    command: &[String],
    preferred: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> Option<Vec<String>> {
    let known = |program: &str| {
        let name = program.rsplit('/').next().unwrap_or(program);
        TERMINALS
            .iter()
            .find(|(terminal, _)| *terminal == name)
            .map_or(["-e"].as_slice(), |(_, arguments)| *arguments)
    };
    let program = preferred
        .filter(|program| !program.is_empty() && exists(program))
        .or_else(|| {
            TERMINALS
                .iter()
                .map(|(program, _)| *program)
                .find(|program| exists(program))
        })?;
    let mut result = vec![program.to_owned()];
    result.extend(known(program).iter().map(|argument| (*argument).to_owned()));
    result.extend_from_slice(command);
    Some(result)
}

fn spawn(arguments: &[String], entry: &LibraryEntry) -> Result<(), String> {
    let (program, arguments) = arguments
        .split_first()
        .ok_or_else(|| "it has no command".to_owned())?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if marks_process(entry) {
        command.env(MARKER, &entry.id);
    }
    if let Some(directory) = entry
        .working_directory
        .clone()
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .filter(|directory| directory.is_dir())
    {
        command.current_dir(directory);
    }
    unsafe {
        command.pre_exec(|| rustix::process::setsid().map(drop).map_err(io::Error::from));
    }
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            format!("{program} was not found")
        } else {
            error.to_string()
        }
    })?;
    tokio::spawn(async move { child.wait().await });
    Ok(())
}

pub fn start(entry: &LibraryEntry) -> Result<(), String> {
    if !entry.terminal {
        return spawn(&entry.command, entry);
    }
    let search_path = search_path();
    let preferred = env::var("TERMINAL").ok();
    let command = terminal_command(&entry.command, preferred.as_deref(), |program| {
        executable_exists(program, &search_path)
    })
    .ok_or_else(|| "no terminal is installed".to_owned())?;
    spawn(&command, entry)
}

pub fn uninstall_steam(entry: &LibraryEntry) -> Result<(), String> {
    let id = entry
        .id
        .strip_prefix("steam:")
        .ok_or_else(|| "it is not a Steam game".to_owned())?;
    let mut command = entry.command.clone();
    command.pop();
    command.push(format!("steam://uninstall/{id}"));
    spawn(&command, entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::library::{Icon, Kind, Source};
    use std::time::Duration;

    #[test]
    fn terminals_receive_the_command_as_arguments() {
        let command = ["htop".to_owned(), "a b".to_owned()];
        assert_eq!(
            terminal_command(&command, None, |program| program == "konsole").unwrap(),
            ["konsole", "-e", "htop", "a b"]
        );
        assert_eq!(
            terminal_command(&command, Some("/usr/bin/foot"), |_| true).unwrap(),
            ["/usr/bin/foot", "htop", "a b"]
        );
        assert_eq!(terminal_command(&command, Some("foot"), |_| false), None);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn launches_without_a_shell_in_a_new_session() {
        let root = crate::testing::directory("launch");
        let output = root.join("$(touch injected)");
        let mut entry = LibraryEntry {
            id: "desktop:test".to_owned(),
            name: "Test".to_owned(),
            source: Source::Desktop,
            kind: Kind::Game,
            icon: Icon::Missing,
            artwork: None,
            command: [
                "sh",
                "-c",
                "echo $ONERICE_GAME $$ $(ps -o sid= -p $$) > \"$0\"",
                output.to_str().unwrap(),
            ]
            .map(str::to_owned)
            .into(),
            working_directory: Some(root.clone()),
            terminal: false,
            removable: false,
        };
        start(&entry).unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let text = std::fs::read_to_string(&output).unwrap();
        let words: Vec<_> = text.split_whitespace().collect();
        assert_eq!(words[0], "desktop:test");
        assert_eq!(words[1], words[2]);
        let state = std::fs::read_to_string(format!("/proc/{}/stat", words[1]));
        assert!(state.is_err());
        entry.command = vec!["onerice-does-not-exist".to_owned()];
        assert_eq!(
            start(&entry),
            Err("onerice-does-not-exist was not found".to_owned())
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
