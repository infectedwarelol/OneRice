use crate::events::{Backoff, Events};
use futures_util::{FutureExt, StreamExt};
use onerice_core::service::Command;
use std::collections::HashMap;
use std::future::Future;
use std::num::NonZeroUsize;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;
use zbus::message::Type;
use zbus::names::OwnedUniqueName;
use zbus::wire::{ObjectPath, OwnedObjectPath, OwnedVariant};
use zbus::{Connection, MatchRule, Message, MessageStream};

pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const BUS: &str = "org.freedesktop.DBus";
const SETTLE: Duration = Duration::from_millis(250);

pub type Properties = HashMap<String, OwnedVariant>;
pub type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;

pub fn property<T>(properties: &Properties, name: &str) -> Option<T>
where
    T: TryFrom<OwnedVariant>,
{
    T::try_from(properties.get(name)?.clone()).ok()
}

pub fn describe(error: &zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(name, message, _) => {
            message.clone().unwrap_or_else(|| name.to_string())
        }
        other => other.to_string(),
    }
}

pub fn signal_member(message: &Message) -> Option<String> {
    message.header().member().map(ToString::to_string)
}

pub fn signal_interface(message: &Message) -> Option<String> {
    message.header().interface().map(ToString::to_string)
}

pub async fn owner(connection: &Connection, name: &str) -> zbus::Result<Option<OwnedUniqueName>> {
    let owned: bool = connection
        .call_method(
            Some(BUS),
            "/org/freedesktop/DBus",
            Some(BUS),
            "NameHasOwner",
            &name,
        )
        .await?
        .body()
        .deserialize()?;
    if !owned {
        return Ok(None);
    }
    let reply = connection
        .call_method(
            Some(BUS),
            "/org/freedesktop/DBus",
            Some(BUS),
            "GetNameOwner",
            &name,
        )
        .await;
    Ok(match reply {
        Ok(reply) => Some(reply.body().deserialize()?),
        Err(_) => None,
    })
}

pub async fn owner_changes(connection: &Connection, name: &str) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BUS)
        .interface(BUS)
        .member("NameOwnerChanged")
        .add_arg(name)
        .build()?;
    MessageStream::for_match_rule(rule.into_owned(), connection, NonZeroUsize::new(16)).await
}

pub struct Peer {
    pub connection: Connection,
    pub owner: OwnedUniqueName,
}

impl Clone for Peer {
    fn clone(&self) -> Self {
        Self {
            connection: self.connection.clone(),
            owner: self.owner.clone(),
        }
    }
}

impl Peer {
    pub async fn call<B>(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<Message>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        let path = ObjectPath::try_from(path)?;
        self.connection
            .call_method(
                Some(self.owner.as_str()),
                path,
                Some(interface),
                method,
                body,
            )
            .await
    }

    pub async fn set(
        &self,
        path: &str,
        interface: &str,
        name: &str,
        value: OwnedVariant,
    ) -> zbus::Result<()> {
        self.call(path, PROPERTIES, "Set", &(interface, name, value))
            .await
            .map(drop)
    }

    pub async fn objects(&self, root: &str) -> zbus::Result<Objects> {
        self.call(root, OBJECT_MANAGER, "GetManagedObjects", &())
            .await?
            .body()
            .deserialize()
    }

    pub async fn signals(&self) -> zbus::Result<MessageStream> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(self.owner.as_str())
            .build()?;
        MessageStream::for_match_rule(rule.into_owned(), &self.connection, NonZeroUsize::new(256))
            .await
    }
}

pub trait ManagedService {
    const NAME: &'static str;
    const ABSENT: &'static str;

    fn unavailable(&mut self, reason: &str);
    fn connected(&mut self, peer: &Peer) -> impl Future<Output = zbus::Result<()>>;
    fn observe(&mut self, signal: &Message) -> bool;
    fn refresh(&mut self, peer: &Peer) -> impl Future<Output = zbus::Result<()>>;
    fn execute(
        &mut self,
        peer: &Peer,
        command: Command,
    ) -> impl Future<Output = Result<(), String>> + Send + 'static;
}

async fn reject_while<T>(
    commands: &mut UnboundedReceiver<Command>,
    events: &Events,
    reason: &str,
    waiting: impl Future<Output = T>,
) -> Option<T> {
    tokio::pin!(waiting);
    loop {
        tokio::select! {
            result = &mut waiting => return Some(result),
            command = commands.recv() => {
                command?;
                events.error(reason);
            }
        }
    }
}

async fn session<S: ManagedService>(
    service: &mut S,
    connection: &Connection,
    commands: &mut UnboundedReceiver<Command>,
    events: &Events,
    backoff: &mut Backoff,
) -> zbus::Result<bool> {
    let mut changes = owner_changes(connection, S::NAME).await?;
    loop {
        let Some(owner) = owner(connection, S::NAME).await? else {
            service.unavailable(S::ABSENT);
            match reject_while(commands, events, S::ABSENT, changes.next()).await {
                None => return Ok(false),
                Some(None) => return Ok(true),
                Some(Some(_)) => continue,
            }
        };
        let peer = Peer {
            connection: connection.clone(),
            owner,
        };
        let mut signals = peer.signals().await?;
        service.connected(&peer).await?;
        service.refresh(&peer).await?;
        backoff.reset();
        let mut running = JoinSet::new();
        loop {
            tokio::select! {
                change = changes.next() => match change {
                    Some(_) => break,
                    None => return Ok(true),
                },
                signal = signals.next() => {
                    let Some(signal) = signal else {
                        return Ok(true);
                    };
                    let mut relevant = signal.is_ok_and(|signal| service.observe(&signal));
                    if !relevant {
                        continue;
                    }
                    tokio::time::sleep(SETTLE).await;
                    while let Some(Some(signal)) = signals.next().now_or_never() {
                        relevant |= signal.is_ok_and(|signal| service.observe(&signal));
                    }
                    if relevant && let Err(error) = service.refresh(&peer).await {
                        service.unavailable(&describe(&error));
                    }
                }
                command = commands.recv() => {
                    let Some(command) = command else {
                        return Ok(false);
                    };
                    let job = service.execute(&peer, command);
                    let events = events.clone();
                    running.spawn(async move {
                        if let Err(reason) = job.await {
                            events.error(reason);
                        }
                    });
                }
                Some(_) = running.join_next() => {}
            }
        }
    }
}

pub async fn run<S: ManagedService>(
    mut service: S,
    mut commands: UnboundedReceiver<Command>,
    events: Events,
) {
    let mut backoff = Backoff::new();
    loop {
        let result = match Connection::system().await {
            Ok(connection) => {
                session(
                    &mut service,
                    &connection,
                    &mut commands,
                    &events,
                    &mut backoff,
                )
                .await
            }
            Err(error) => Err(error),
        };
        let reason = match result {
            Ok(false) => return,
            Ok(true) => "The system bus closed the connection".to_owned(),
            Err(error) => describe(&error),
        };
        service.unavailable(&reason);
        if reject_while(&mut commands, &events, &reason, backoff.wait())
            .await
            .is_none()
        {
            return;
        }
    }
}
