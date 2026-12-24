use crate::dbus::{self, describe};
use crate::events::{Backoff, Events, Published, unix_time};
use futures_util::StreamExt;
use onerice_core::service::{Command, Event, Notification, NotificationAction};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::AbortHandle;
use zbus::connection::Connection;
use zbus::fdo::RequestNameFlags;
use zbus::object_server::SignalEmitter;
use zbus::wire::OwnedVariant;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const MAXIMUM_ACTIVE: usize = 200;
const MAXIMUM_TEXT: usize = 4096;
const MAXIMUM_ACTIONS: usize = 16;
const EXPIRED: u32 = 1;
const DISMISSED: u32 = 2;
const CLOSED_BY_CALL: u32 = 3;
const UNDEFINED: u32 = 4;

type Hints = HashMap<String, OwnedVariant>;

struct Active {
    notification: Notification,
    resident: bool,
    expiry: Option<AbortHandle>,
}

impl Drop for Active {
    fn drop(&mut self) {
        if let Some(expiry) = &self.expiry {
            expiry.abort();
        }
    }
}

struct Request {
    application: String,
    replaces: u32,
    icon: String,
    summary: String,
    body: String,
    actions: Vec<String>,
    hints: Hints,
    timeout: i32,
}

#[derive(Default)]
struct Store {
    last_id: u32,
    active: BTreeMap<u32, Active>,
}

fn limit(text: &str) -> String {
    text.chars().take(MAXIMUM_TEXT).collect()
}

fn hint<T: TryFrom<OwnedVariant>>(hints: &Hints, name: &str) -> Option<T> {
    T::try_from(hints.get(name)?.clone()).ok()
}

fn icon(icon: &str, hints: &Hints) -> String {
    ["image-path", "image_path"]
        .into_iter()
        .filter_map(|name| hint::<String>(hints, name))
        .chain([icon.to_owned()])
        .chain(hint::<String>(hints, "desktop-entry"))
        .find(|icon| !icon.is_empty())
        .map(|icon| match icon.strip_prefix("file://") {
            Some(path) => crate::text::percent_decode(path),
            None => icon,
        })
        .unwrap_or_default()
}

impl Store {
    fn next_id(&mut self) -> u32 {
        loop {
            self.last_id = self.last_id.wrapping_add(1).max(1);
            if !self.active.contains_key(&self.last_id) {
                return self.last_id;
            }
        }
    }

    fn insert(&mut self, request: Request, received_at: u64) -> (Notification, Option<u32>) {
        let id = if self.active.contains_key(&request.replaces) {
            request.replaces
        } else {
            self.next_id()
        };
        let critical = hint::<u8>(&request.hints, "urgency").is_some_and(|urgency| urgency >= 2);
        let actions = request
            .actions
            .as_chunks::<2>()
            .0
            .iter()
            .take(MAXIMUM_ACTIONS)
            .map(|pair| NotificationAction {
                key: pair[0].clone(),
                label: limit(&pair[1]),
            })
            .collect();
        let notification = Notification {
            id,
            application: limit(&request.application),
            icon: icon(&request.icon, &request.hints),
            summary: limit(&request.summary),
            body: limit(&request.body),
            critical,
            timeout_ms: u32::try_from(request.timeout)
                .ok()
                .filter(|timeout| *timeout > 0 && !critical),
            received_at,
            actions,
        };
        self.active.insert(
            id,
            Active {
                notification: notification.clone(),
                resident: hint::<bool>(&request.hints, "resident").unwrap_or_default(),
                expiry: None,
            },
        );
        let evicted = (self.active.len() > MAXIMUM_ACTIVE)
            .then(|| self.active.keys().copied().find(|other| *other != id))
            .flatten();
        if let Some(evicted) = evicted {
            self.active.remove(&evicted);
        }
        (notification, evicted)
    }

    fn remove(&mut self, id: u32) -> bool {
        self.active.remove(&id).is_some()
    }

    fn invocation(&self, id: u32, key: &str) -> Option<bool> {
        let active = self.active.get(&id)?;
        active
            .notification
            .actions
            .iter()
            .any(|action| action.key == key)
            .then_some(active.resident)
    }
}

#[derive(Clone)]
struct Shared {
    store: Arc<Mutex<Store>>,
    events: Events,
}

impl Shared {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn close(&self, emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> bool {
        let removed = self.store().remove(id);
        if removed {
            self.announce_closed(emitter, id, reason).await;
        }
        removed
    }

    async fn announce_closed(&self, emitter: &SignalEmitter<'_>, id: u32, reason: u32) {
        self.events.send(Event::NotificationClosed(id));
        let _ = Server::notification_closed(emitter, id, reason).await;
    }
}

struct Server {
    shared: Shared,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        application: String,
        replaces: u32,
        icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: Hints,
        timeout: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> u32 {
        let request = Request {
            application,
            replaces,
            icon,
            summary,
            body,
            actions,
            hints,
            timeout,
        };
        let (notification, evicted) = self.shared.store().insert(request, unix_time());
        let id = notification.id;
        if let Some(evicted) = evicted {
            self.shared
                .announce_closed(&emitter, evicted, UNDEFINED)
                .await;
        }
        if let Some(timeout) = notification.timeout_ms {
            let shared = self.shared.clone();
            let emitter = emitter.to_owned();
            let expiry = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(u64::from(timeout))).await;
                let removed = {
                    let mut store = shared.store();
                    if let Some(active) = store.active.get_mut(&id) {
                        active.expiry = None;
                    }
                    store.remove(id)
                };
                if removed {
                    shared.announce_closed(&emitter, id, EXPIRED).await;
                }
            });
            if let Some(active) = self.shared.store().active.get_mut(&id) {
                active.expiry = Some(expiry.abort_handle());
            }
        }
        self.shared
            .events
            .send(Event::NotificationReceived(notification));
        id
    }

    async fn close_notification(
        &self,
        id: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        self.shared.close(&emitter, id, CLOSED_BY_CALL).await;
    }

    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["actions", "body", "persistence"]
    }

    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        ("OneRice", "OneRice", env!("CARGO_PKG_VERSION"), "1.2")
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, key: &str) -> zbus::Result<()>;
}

async fn owner_name(connection: &Connection) -> String {
    let reply = connection.call_method(Some(NAME), PATH, Some(NAME), "GetServerInformation", &());
    match tokio::time::timeout(Duration::from_secs(2), reply).await {
        Ok(Ok(reply)) => reply
            .body()
            .deserialize::<(String, String, String, String)>()
            .map_or_else(|_| "another program".to_owned(), |(name, ..)| name),
        _ => "another program".to_owned(),
    }
}

async fn execute(command: Command, shared: &Shared, emitter: &SignalEmitter<'_>) {
    match command {
        Command::DismissNotification(id) => {
            shared.close(emitter, id, DISMISSED).await;
        }
        Command::InvokeNotification { id, key } => {
            let resident = shared.store().invocation(id, &key);
            let Some(resident) = resident else {
                shared
                    .events
                    .error("This notification is no longer available");
                return;
            };
            let _ = Server::action_invoked(emitter, id, &key).await;
            if !resident {
                shared.close(emitter, id, DISMISSED).await;
            }
        }
        _ => {}
    }
}

async fn session(
    shared: &Shared,
    published: &mut Published<()>,
    commands: &mut UnboundedReceiver<Command>,
    backoff: &mut Backoff,
) -> zbus::Result<bool> {
    let connection = Connection::session().await?;
    connection
        .object_server()
        .at(
            PATH,
            Server {
                shared: shared.clone(),
            },
        )
        .await?;
    let emitter = SignalEmitter::new(&connection, PATH)?;
    let mut changes = dbus::owner_changes(&connection, NAME).await?;
    backoff.reset();
    loop {
        match connection
            .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
            .await
        {
            Ok(_) => published.ready(()),
            Err(zbus::Error::NameTaken) => {
                let owner = owner_name(&connection).await;
                published.unavailable(format!("Notifications are handled by {owner}"));
            }
            Err(error) => return Err(error),
        }
        loop {
            tokio::select! {
                change = changes.next() => {
                    let Some(change) = change else {
                        return Ok(true);
                    };
                    let released = change
                        .and_then(|change| change.body().deserialize::<(String, String, String)>())
                        .is_ok_and(|(_, _, owner)| owner.is_empty());
                    if released {
                        break;
                    }
                }
                command = commands.recv() => {
                    let Some(command) = command else {
                        return Ok(false);
                    };
                    execute(command, shared, &emitter).await;
                }
            }
        }
    }
}

pub async fn run(mut commands: UnboundedReceiver<Command>, events: Events) {
    let shared = Shared {
        store: Arc::default(),
        events: events.clone(),
    };
    let mut published = Published::new(events, Event::NotificationServer);
    let mut backoff = Backoff::new();
    loop {
        let reason = match session(&shared, &mut published, &mut commands, &mut backoff).await {
            Ok(false) => return,
            Ok(true) => "The session bus closed the connection".to_owned(),
            Err(error) => describe(&error),
        };
        published.unavailable(reason);
        backoff.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::wire::Variant;

    fn request(replaces: u32, summary: &str) -> Request {
        Request {
            application: "test".to_owned(),
            replaces,
            icon: "icon".to_owned(),
            summary: summary.to_owned(),
            body: String::new(),
            actions: ["default", "Open", "odd"].map(str::to_owned).into(),
            hints: Hints::new(),
            timeout: -1,
        }
    }

    fn value<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(value.into()).unwrap()
    }

    #[test]
    fn replacement_keeps_the_id_and_unknown_ids_are_not_reused() {
        let mut store = Store::default();
        let (first, _) = store.insert(request(0, "one"), 1);
        let (second, _) = store.insert(request(first.id, "two"), 2);
        assert_eq!(first.id, second.id);
        assert_eq!(store.active.len(), 1);
        assert_eq!(store.active[&first.id].notification.summary, "two");
        let (third, _) = store.insert(request(99, "three"), 3);
        assert_eq!(third.id, 2);
        assert!(store.remove(first.id));
        assert!(!store.remove(first.id));
        let (fourth, _) = store.insert(request(first.id, "four"), 4);
        assert_eq!(fourth.id, 3);
    }

    #[test]
    fn urgency_timeout_and_images_are_read() {
        let mut store = Store::default();
        let mut normal = request(0, "normal");
        normal.timeout = 1500;
        normal
            .hints
            .insert("image-path".to_owned(), value("file:///tmp/a%20b.png"));
        let (normal, _) = store.insert(normal, 1);
        assert_eq!(normal.timeout_ms, Some(1500));
        assert_eq!(normal.icon, "/tmp/a b.png");
        assert!(!normal.critical);
        let mut critical = request(0, "critical");
        critical.timeout = 1500;
        critical.hints.insert("urgency".to_owned(), value(2u8));
        let (critical, _) = store.insert(critical, 1);
        assert!(critical.critical);
        assert_eq!(critical.timeout_ms, None);
    }

    #[test]
    fn actions_and_memory_are_bounded() {
        let mut store = Store::default();
        let (first, _) = store.insert(request(0, "first"), 1);
        assert_eq!(first.actions.len(), 1);
        assert_eq!(store.invocation(first.id, "default"), Some(false));
        assert_eq!(store.invocation(first.id, "other"), None);
        for _ in 1..MAXIMUM_ACTIVE {
            assert_eq!(store.insert(request(0, "more"), 1).1, None);
        }
        assert_eq!(store.insert(request(0, "last"), 1).1, Some(first.id));
        assert_eq!(store.active.len(), MAXIMUM_ACTIVE);
        store.last_id = u32::MAX;
        assert_ne!(store.insert(request(0, "wrapped"), 1).0.id, 0);
    }
}
