use onerice_core::config::{Config, State};
use onerice_core::storage;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const QUIET_PERIOD: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Config(Config),
    State(State),
}

pub struct Writer {
    changes: Option<Sender<Change>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Unsaved {
    config: Option<Config>,
    state: Option<State>,
}

impl Unsaved {
    fn accept(&mut self, change: Change) {
        match change {
            Change::Config(config) => self.config = Some(config),
            Change::State(state) => self.state = Some(state),
        }
    }

    fn write(&mut self, config_file: Option<&PathBuf>, state_file: Option<&PathBuf>) {
        let config = self.config.take().zip(config_file);
        let state = self.state.take().zip(state_file);
        let results = [
            config.map(|(config, path)| storage::save(path, &config)),
            state.map(|(state, path)| storage::save(path, &state)),
        ];
        for error in results.into_iter().flatten().filter_map(Result::err) {
            eprintln!("onerice: cannot save changes: {error}");
        }
    }
}

impl Writer {
    pub fn start(config_file: Option<PathBuf>, state_file: Option<PathBuf>) -> Self {
        let (changes, receiver) = mpsc::channel();
        let thread = thread::spawn(move || {
            while let Ok(first) = receiver.recv() {
                let mut unsaved = Unsaved::default();
                unsaved.accept(first);
                let closed = loop {
                    match receiver.recv_timeout(QUIET_PERIOD) {
                        Ok(change) => unsaved.accept(change),
                        Err(RecvTimeoutError::Timeout) => break false,
                        Err(RecvTimeoutError::Disconnected) => break true,
                    }
                };
                unsaved.write(config_file.as_ref(), state_file.as_ref());
                if closed {
                    break;
                }
            }
        });
        Self {
            changes: Some(changes),
            thread: Some(thread),
        }
    }

    pub fn save(&self, change: Change) {
        if let Some(changes) = &self.changes
            && changes.send(change).is_err()
        {
            eprintln!("onerice: the settings writer has stopped");
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.changes.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_change_is_written_when_the_writer_closes() {
        let directory = std::env::temp_dir().join(format!("onerice-writer-{}", std::process::id()));
        let config_file = directory.join("config.toml");
        let writer = Writer::start(Some(config_file.clone()), None);
        for status in ["first", "last"] {
            let mut config = Config::default();
            config.profile.status = status.to_owned();
            writer.save(Change::Config(config));
        }
        writer.save(Change::State(State::default()));
        drop(writer);
        let saved: Config = storage::load(&config_file).unwrap();
        assert_eq!(saved.profile.status, "last");
        std::fs::remove_dir_all(directory).unwrap();
    }
}
