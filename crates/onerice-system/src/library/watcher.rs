use futures_util::StreamExt;
use inotify::{EventMask, EventStream, Inotify, WatchDescriptor, WatchMask, Watches};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SETTLE: Duration = Duration::from_millis(750);
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

enum Interest {
    Everything,
    Names(HashSet<OsString>),
}

pub struct Watcher {
    watches: Watches,
    stream: EventStream<Vec<u8>>,
    interests: HashMap<WatchDescriptor, Interest>,
}

fn is_noise(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.ends_with(".tmp")
        || name.ends_with("-journal")
        || name.ends_with("-shm")
        || name == "mimeinfo.cache"
}

fn nearest_existing(path: &Path) -> Option<(PathBuf, OsString)> {
    let mut missing = path;
    loop {
        let parent = missing.parent()?;
        if parent.is_dir() {
            return Some((parent.to_owned(), missing.file_name()?.to_owned()));
        }
        missing = parent;
    }
}

impl Watcher {
    pub fn new() -> io::Result<Self> {
        let inotify = Inotify::init()?;
        let watches = inotify.watches();
        Ok(Self {
            watches,
            stream: inotify.into_event_stream(vec![0u8; 8192])?,
            interests: HashMap::new(),
        })
    }

    pub fn watch(&mut self, paths: &[PathBuf]) {
        let mask = WatchMask::CREATE
            | WatchMask::CLOSE_WRITE
            | WatchMask::MOVED_TO
            | WatchMask::MOVED_FROM
            | WatchMask::DELETE
            | WatchMask::DELETE_SELF
            | WatchMask::MOVE_SELF;
        let mut wanted = HashMap::new();
        for path in paths {
            if path.is_dir() {
                if let Ok(descriptor) = self.watches.add(path, mask) {
                    wanted.insert(descriptor, Interest::Everything);
                }
            } else if let Some((parent, name)) = nearest_existing(path)
                && let Ok(descriptor) = self.watches.add(&parent, mask)
                && let Interest::Names(names) = wanted
                    .entry(descriptor)
                    .or_insert_with(|| Interest::Names(HashSet::new()))
            {
                names.insert(name);
            }
        }
        for (descriptor, _) in std::mem::replace(&mut self.interests, wanted) {
            if !self.interests.contains_key(&descriptor) {
                let _ = self.watches.remove(descriptor);
            }
        }
    }

    async fn next(&mut self) -> bool {
        loop {
            let event = match self.stream.next().await {
                Some(Ok(event)) => event,
                _ => return false,
            };
            if event.mask.contains(EventMask::Q_OVERFLOW) {
                return true;
            }
            if event.mask.contains(EventMask::IGNORED) {
                continue;
            }
            let relevant = match (self.interests.get(&event.wd), &event.name) {
                (Some(Interest::Everything), Some(name)) => !is_noise(name),
                (Some(Interest::Names(names)), Some(name)) => names.contains(name),
                (Some(_), None) => true,
                (None, _) => false,
            };
            if relevant {
                return true;
            }
        }
    }

    pub async fn changed(&mut self) -> bool {
        if !self.next().await {
            return false;
        }
        let limit = tokio::time::Instant::now() + SETTLE_LIMIT;
        while tokio::time::Instant::now() < limit {
            match tokio::time::timeout(SETTLE, self.next()).await {
                Ok(true) => {}
                Ok(false) => return false,
                Err(_) => break,
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn notices_new_files_and_directories() {
        let root = crate::testing::directory("watcher");
        let wanted = root.join("deep/applications");
        let mut watcher = Watcher::new().unwrap();
        watcher.watch(std::slice::from_ref(&wanted));
        std::fs::write(root.join("unrelated"), "").unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), watcher.next())
                .await
                .is_err()
        );
        std::fs::create_dir_all(&wanted).unwrap();
        assert!(watcher.changed().await);
        watcher.watch(std::slice::from_ref(&wanted));
        std::fs::write(wanted.join("a.desktop"), "").unwrap();
        assert!(watcher.changed().await);
        std::fs::remove_dir_all(root).unwrap();
    }
}
