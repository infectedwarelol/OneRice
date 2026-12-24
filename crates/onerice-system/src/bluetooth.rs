use crate::dbus::{ManagedService, Objects, Peer, describe, property};
use crate::events::{Events, Published};
use onerice_core::service::{Bluetooth, BluetoothDevice, Command, Event};
use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use zbus::Message;
use zbus::wire::{ObjectPath, OwnedObjectPath};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const AGENT_PATH: &str = "/io/github/infectedwarelol/OneRice/Agent";
const NO_ADAPTER: &str = "No Bluetooth adapter found";
const LEGACY_PIN: &str = "0000";
const PAIR_LIMIT: Duration = Duration::from_secs(60);

type Pairing = Arc<Mutex<HashSet<String>>>;

fn contains(pairing: &Pairing, device: &str) -> bool {
    pairing
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(device)
}

struct PairingGuard {
    pairing: Pairing,
    device: String,
}

impl PairingGuard {
    fn new(pairing: Pairing, device: String) -> Self {
        pairing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(device.clone());
        Self { pairing, device }
    }
}

impl Drop for PairingGuard {
    fn drop(&mut self) {
        self.pairing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.device);
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

struct Agent {
    pairing: Pairing,
}

impl Agent {
    fn authorize(&self, device: &ObjectPath<'_>) -> Result<(), AgentError> {
        if contains(&self.pairing, device.as_str()) {
            Ok(())
        } else {
            Err(AgentError::Rejected(
                "Pairing was not started from OneRice".to_owned(),
            ))
        }
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    fn request_pin_code(&self, device: ObjectPath<'_>) -> Result<String, AgentError> {
        self.authorize(&device).map(|()| LEGACY_PIN.to_owned())
    }

    fn request_passkey(&self, device: ObjectPath<'_>) -> Result<u32, AgentError> {
        self.authorize(&device).map(|()| 0)
    }

    fn display_pin_code(
        &self,
        device: ObjectPath<'_>,
        _pin_code: String,
    ) -> Result<(), AgentError> {
        self.authorize(&device)
    }

    fn display_passkey(&self, _device: ObjectPath<'_>, _passkey: u32, _entered: u16) {}

    fn request_confirmation(
        &self,
        device: ObjectPath<'_>,
        _passkey: u32,
    ) -> Result<(), AgentError> {
        self.authorize(&device)
    }

    fn request_authorization(&self, device: ObjectPath<'_>) -> Result<(), AgentError> {
        self.authorize(&device)
    }

    fn authorize_service(&self, device: ObjectPath<'_>, _uuid: String) -> Result<(), AgentError> {
        self.authorize(&device)
    }

    fn cancel(&self) {}
}

fn valid_address(address: &str) -> bool {
    address.len() == 17
        && address.bytes().enumerate().all(|(index, byte)| {
            if index % 3 == 2 {
                byte == b':'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn build(objects: &Objects) -> Option<(OwnedObjectPath, Bluetooth)> {
    let mut adapters: Vec<_> = objects
        .iter()
        .filter_map(|(path, interfaces)| Some((path, interfaces.get(ADAPTER)?)))
        .collect();
    adapters.sort_by_key(|(path, values)| {
        (
            !property::<bool>(values, "Powered").unwrap_or_default(),
            path.as_str().to_owned(),
        )
    });
    let (adapter, values) = adapters.first()?;
    let mut devices: Vec<_> = objects
        .values()
        .filter_map(|interfaces| interfaces.get(DEVICE))
        .filter(|device| property::<OwnedObjectPath>(device, "Adapter").as_ref() == Some(*adapter))
        .filter_map(|device| {
            let address = property::<String>(device, "Address")?;
            let flag = |name| property::<bool>(device, name).unwrap_or_default();
            let named = property::<String>(device, "Name").is_some();
            let paired = flag("Paired");
            if !named && !paired {
                return None;
            }
            Some(BluetoothDevice {
                name: property::<String>(device, "Alias")
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| address.clone()),
                address,
                paired,
                connected: flag("Connected"),
            })
        })
        .collect();
    devices.sort_by(|left, right| {
        right
            .connected
            .cmp(&left.connected)
            .then(right.paired.cmp(&left.paired))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.address.cmp(&right.address))
    });
    let bluetooth = Bluetooth {
        powered: property::<bool>(values, "Powered").unwrap_or_default(),
        discovering: property::<bool>(values, "Discovering").unwrap_or_default(),
        devices,
    };
    Some(((*adapter).clone(), bluetooth))
}

async fn pair(peer: &Peer, device: &str, pairing: Pairing) -> zbus::Result<()> {
    let guard = PairingGuard::new(pairing, device.to_owned());
    let result = tokio::time::timeout(PAIR_LIMIT, peer.call(device, DEVICE, "Pair", &())).await;
    match result {
        Ok(result) => {
            result?;
        }
        Err(_) => {
            let _ = peer.call(device, DEVICE, "CancelPairing", &()).await;
            return Err(zbus::Error::Failure("the device did not answer".to_owned()));
        }
    }
    peer.set(device, DEVICE, "Trusted", true.into()).await?;
    let connected = peer.call(device, DEVICE, "Connect", &()).await.map(drop);
    drop(guard);
    connected
}

pub struct BluetoothService {
    published: Published<Bluetooth>,
    adapter: Option<OwnedObjectPath>,
    pairing: Pairing,
}

impl BluetoothService {
    pub fn new(events: Events) -> Self {
        Self {
            published: Published::new(events, Event::Bluetooth),
            adapter: None,
            pairing: Pairing::default(),
        }
    }
}

impl ManagedService for BluetoothService {
    const NAME: &'static str = BLUEZ;
    const ABSENT: &'static str = "The Bluetooth service is not running";

    fn unavailable(&mut self, reason: &str) {
        self.adapter = None;
        self.published.unavailable(reason);
    }

    async fn connected(&mut self, peer: &Peer) -> zbus::Result<()> {
        peer.connection
            .object_server()
            .at(
                AGENT_PATH,
                Agent {
                    pairing: self.pairing.clone(),
                },
            )
            .await?;
        let path = ObjectPath::try_from(AGENT_PATH)?;
        peer.call(
            "/org/bluez",
            AGENT_MANAGER,
            "RegisterAgent",
            &(path, "NoInputNoOutput"),
        )
        .await
        .map(drop)
    }

    fn observe(&mut self, _signal: &Message) -> bool {
        true
    }

    async fn refresh(&mut self, peer: &Peer) -> zbus::Result<()> {
        match build(&peer.objects("/").await?) {
            Some((adapter, bluetooth)) => {
                self.adapter = Some(adapter);
                self.published.ready(bluetooth);
            }
            None => {
                self.adapter = None;
                self.published.unavailable(NO_ADAPTER);
            }
        }
        Ok(())
    }

    fn execute(
        &mut self,
        peer: &Peer,
        command: Command,
    ) -> impl Future<Output = Result<(), String>> + Send + 'static {
        let peer = peer.clone();
        let adapter = self.adapter.clone();
        let pairing = self.pairing.clone();
        async move {
            let adapter = adapter.ok_or_else(|| NO_ADAPTER.to_owned())?;
            let device = |address: &str| {
                if valid_address(address) {
                    Ok(format!(
                        "{}/dev_{}",
                        adapter.as_str(),
                        address.to_ascii_uppercase().replace(':', "_")
                    ))
                } else {
                    Err("Invalid Bluetooth address".to_owned())
                }
            };
            let (action, result) = match command {
                Command::SetBluetoothPowered(powered) => (
                    "switch Bluetooth",
                    peer.set(adapter.as_str(), ADAPTER, "Powered", powered.into())
                        .await,
                ),
                Command::SetBluetoothDiscovery(enabled) => {
                    let method = if enabled {
                        "StartDiscovery"
                    } else {
                        "StopDiscovery"
                    };
                    (
                        "change Bluetooth discovery",
                        peer.call(adapter.as_str(), ADAPTER, method, &())
                            .await
                            .map(drop),
                    )
                }
                Command::PairBluetooth(address) => (
                    "pair the device",
                    pair(&peer, &device(&address)?, pairing).await,
                ),
                Command::ConnectBluetooth(address) => (
                    "connect the device",
                    peer.call(&device(&address)?, DEVICE, "Connect", &())
                        .await
                        .map(drop),
                ),
                Command::DisconnectBluetooth(address) => (
                    "disconnect the device",
                    peer.call(&device(&address)?, DEVICE, "Disconnect", &())
                        .await
                        .map(drop),
                ),
                _ => return Ok(()),
            };
            result.map_err(|error| format!("Could not {action}: {}", describe(&error)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_validated() {
        assert!(valid_address("AA:bb:01:23:45:67"));
        for invalid in [
            "",
            "AA:BB:01:23:45",
            "AA:BB:01:23:45:6/",
            "../../../../../..",
        ] {
            assert!(!valid_address(invalid));
        }
    }

    #[test]
    fn agent_only_accepts_devices_being_paired() {
        let agent = Agent {
            pairing: Pairing::default(),
        };
        let device = ObjectPath::try_from("/org/bluez/hci0/dev_1").unwrap();
        assert!(agent.authorize(&device).is_err());
        let guard = PairingGuard::new(agent.pairing.clone(), device.to_string());
        assert!(agent.authorize(&device).is_ok());
        drop(guard);
        assert!(agent.authorize(&device).is_err());
    }
}
