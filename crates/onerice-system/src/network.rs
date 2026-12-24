use crate::dbus::{
    ManagedService, Objects, Peer, Properties, describe, property, signal_interface, signal_member,
};
use crate::events::{Events, Published};
use futures_util::StreamExt;
use onerice_core::service::{AccessPoint, Availability, Command, Event, Network, Wifi};
use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;
use zbus::Message;
use zbus::wire::{OwnedObjectPath, OwnedVariant, Variant};

const MANAGER: &str = "org.freedesktop.NetworkManager";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const STATISTICS: &str = "org.freedesktop.NetworkManager.Device.Statistics";
const DEVICE_TYPE_WIFI: u32 = 2;
const STATE_CONNECTED_GLOBAL: u32 = 70;
const ACTIVE_ACTIVATED: u32 = 2;
const ACTIVE_DEACTIVATED: u32 = 4;
const ACTIVATION_LIMIT: Duration = Duration::from_secs(90);

type Settings = HashMap<String, Properties>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Security {
    Open,
    Wep,
    Personal,
    Sae,
    Enterprise,
}

impl Security {
    fn detect(flags: u32, wpa: u32, rsn: u32) -> Self {
        let combined = wpa | rsn;
        if combined & 0x200 != 0 || combined & 0x2000 != 0 {
            Self::Enterprise
        } else if combined & 0x100 != 0 {
            Self::Personal
        } else if combined & 0x400 != 0 {
            Self::Sae
        } else if combined & (0x800 | 0x1000) != 0 {
            Self::Open
        } else if flags & 1 != 0 {
            Self::Wep
        } else {
            Self::Open
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Point {
    path: OwnedObjectPath,
    ssid: Vec<u8>,
    strength: u8,
    security: Security,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Topology {
    wifi_device: Option<OwnedObjectPath>,
    points: Vec<Point>,
}

fn interface<'a>(
    objects: &'a Objects,
    path: &OwnedObjectPath,
    name: &str,
) -> Option<&'a Properties> {
    objects.get(path)?.get(name)
}

fn build(
    objects: &Objects,
    saved: &HashMap<OwnedObjectPath, Option<Vec<u8>>>,
) -> Option<(Network, Topology)> {
    let manager = objects
        .iter()
        .find(|(path, _)| path.as_str() == MANAGER_PATH)?
        .1
        .get(MANAGER)?;
    let connection = property::<OwnedObjectPath>(manager, "PrimaryConnection")
        .and_then(|path| property::<String>(interface(objects, &path, ACTIVE)?, "Id"));
    let online =
        property::<u32>(manager, "State").is_some_and(|state| state >= STATE_CONNECTED_GLOBAL);
    let mut devices: Vec<_> = objects
        .iter()
        .filter(|(_, interfaces)| {
            interfaces.get(DEVICE).is_some_and(|device| {
                property::<u32>(device, "DeviceType") == Some(DEVICE_TYPE_WIFI)
            })
        })
        .filter_map(|(path, interfaces)| Some((path, interfaces.get(WIRELESS)?)))
        .collect();
    devices.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    let Some((device, wireless)) = devices.first() else {
        let network = Network {
            online,
            connection,
            wifi: Availability::Unavailable("No Wi-Fi adapter found".to_owned()),
        };
        return Some((network, Topology::default()));
    };
    let current = property::<OwnedObjectPath>(wireless, "ActiveAccessPoint");
    let mut strongest: HashMap<Vec<u8>, (Point, bool)> = HashMap::new();
    for path in property::<Vec<OwnedObjectPath>>(wireless, "AccessPoints").unwrap_or_default() {
        let Some(values) = interface(objects, &path, POINT) else {
            continue;
        };
        let ssid = property::<Vec<u8>>(values, "Ssid").unwrap_or_default();
        if ssid.is_empty() || ssid.iter().all(|byte| *byte == 0) {
            continue;
        }
        let flag = |name| property::<u32>(values, name).unwrap_or_default();
        let active = current.as_ref() == Some(&path);
        let point = Point {
            path,
            strength: property::<u8>(values, "Strength")
                .unwrap_or_default()
                .min(100),
            security: Security::detect(flag("Flags"), flag("WpaFlags"), flag("RsnFlags")),
            ssid: ssid.clone(),
        };
        match strongest.get_mut(&ssid) {
            Some((existing, was_active)) => {
                *was_active |= active;
                if point.strength > existing.strength {
                    *existing = point;
                }
            }
            None => {
                strongest.insert(ssid, (point, active));
            }
        }
    }
    let mut points: Vec<_> = strongest.into_values().collect();
    points.sort_by(|(left, left_active), (right, right_active)| {
        right_active
            .cmp(left_active)
            .then(right.strength.cmp(&left.strength))
            .then(left.ssid.cmp(&right.ssid))
    });
    let access_points = points
        .iter()
        .map(|(point, active)| AccessPoint {
            ssid: String::from_utf8_lossy(&point.ssid).into_owned(),
            strength: point.strength,
            secured: point.security != Security::Open,
            saved: saved.values().flatten().any(|ssid| *ssid == point.ssid),
            active: *active,
        })
        .collect();
    let network = Network {
        online,
        connection,
        wifi: Availability::Ready(Wifi {
            enabled: property::<bool>(manager, "WirelessEnabled").unwrap_or_default(),
            access_points,
        }),
    };
    let topology = Topology {
        wifi_device: Some((*device).clone()),
        points: points.into_iter().map(|(point, _)| point).collect(),
    };
    Some((network, topology))
}

fn secret_settings(security: Security, password: Option<&str>) -> Result<Settings, String> {
    let text = |value: &str| {
        OwnedVariant::try_from(Variant::from(value)).map_err(|error| error.to_string())
    };
    let mut settings = Settings::new();
    let Some(password) = password.filter(|password| !password.is_empty()) else {
        return match security {
            Security::Open => Ok(settings),
            Security::Enterprise => {
                Err("Enterprise Wi-Fi networks must be set up first".to_owned())
            }
            _ => Err("This network needs a password".to_owned()),
        };
    };
    let mut values = Properties::new();
    match security {
        Security::Open => return Ok(settings),
        Security::Enterprise => {
            return Err("Enterprise Wi-Fi networks must be set up first".to_owned());
        }
        Security::Wep => {
            values.insert("key-mgmt".to_owned(), text("none")?);
            values.insert("wep-key0".to_owned(), text(password)?);
        }
        Security::Personal => {
            let hexadecimal =
                password.len() == 64 && password.bytes().all(|byte| byte.is_ascii_hexdigit());
            if !(8..=63).contains(&password.len()) && !hexadecimal {
                return Err("A Wi-Fi password has 8 to 63 characters".to_owned());
            }
            values.insert("key-mgmt".to_owned(), text("wpa-psk")?);
            values.insert("psk".to_owned(), text(password)?);
        }
        Security::Sae => {
            values.insert("key-mgmt".to_owned(), text("sae")?);
            values.insert("psk".to_owned(), text(password)?);
        }
    }
    settings.insert("802-11-wireless-security".to_owned(), values);
    Ok(settings)
}

async fn wait_for_activation(peer: &Peer, active: &OwnedObjectPath) -> Result<(), String> {
    let mut signals = peer.signals().await.map_err(|error| describe(&error))?;
    let waiting = async {
        loop {
            let state = peer
                .call(
                    active.as_str(),
                    crate::dbus::PROPERTIES,
                    "Get",
                    &(ACTIVE, "State"),
                )
                .await
                .ok()
                .and_then(|reply| reply.body().deserialize::<OwnedVariant>().ok())
                .and_then(|value| u32::try_from(value).ok());
            match state {
                Some(ACTIVE_ACTIVATED) => return true,
                None | Some(ACTIVE_DEACTIVATED) => return false,
                Some(_) => {}
            }
            loop {
                match signals.next().await {
                    None => return false,
                    Some(Ok(signal))
                        if signal
                            .header()
                            .path()
                            .is_some_and(|path| path.as_str() == active.as_str()) =>
                    {
                        break;
                    }
                    Some(_) => {}
                }
            }
        }
    };
    match tokio::time::timeout(ACTIVATION_LIMIT, waiting).await {
        Ok(true) => Ok(()),
        _ => Err("connection was refused, check the password and signal".to_owned()),
    }
}

async fn update_secret(
    peer: &Peer,
    connection: &OwnedObjectPath,
    secret: Settings,
) -> zbus::Result<()> {
    let mut settings: Settings = peer
        .call(connection.as_str(), SETTINGS, "GetSettings", &())
        .await?
        .body()
        .deserialize()?;
    for (section, values) in secret {
        settings.entry(section).or_default().extend(values);
    }
    peer.call(connection.as_str(), SETTINGS, "Update", &settings)
        .await
        .map(drop)
}

async fn connect(
    peer: Peer,
    topology: Topology,
    saved: Option<OwnedObjectPath>,
    ssid: String,
    password: Option<String>,
) -> Result<(), String> {
    let device = topology
        .wifi_device
        .ok_or_else(|| "No Wi-Fi adapter found".to_owned())?;
    let point = topology
        .points
        .into_iter()
        .find(|point| String::from_utf8_lossy(&point.ssid) == ssid)
        .ok_or_else(|| format!("{ssid} is no longer in range"))?;
    let failure = |error: zbus::Error| format!("Could not connect to {ssid}: {}", describe(&error));
    let password = password.filter(|password| !password.is_empty());
    if let Some(connection) = saved {
        if let Some(password) = password {
            let secret = secret_settings(point.security, Some(&password))?;
            update_secret(&peer, &connection, secret)
                .await
                .map_err(failure)?;
        }
        let active: OwnedObjectPath = peer
            .call(
                MANAGER_PATH,
                MANAGER,
                "ActivateConnection",
                &(&connection, &device, &point.path),
            )
            .await
            .and_then(|reply| reply.body().deserialize())
            .map_err(failure)?;
        return wait_for_activation(&peer, &active)
            .await
            .map_err(|reason| format!("Could not connect to {ssid}: {reason}"));
    }
    let settings = secret_settings(point.security, password.as_deref())?;
    let (created, active): (OwnedObjectPath, OwnedObjectPath) = peer
        .call(
            MANAGER_PATH,
            MANAGER,
            "AddAndActivateConnection",
            &(&settings, &device, &point.path),
        )
        .await
        .and_then(|reply| reply.body().deserialize())
        .map_err(failure)?;
    if let Err(reason) = wait_for_activation(&peer, &active).await {
        let _ = peer.call(created.as_str(), SETTINGS, "Delete", &()).await;
        return Err(format!("Could not connect to {ssid}: {reason}"));
    }
    Ok(())
}

pub struct NetworkService {
    published: Published<Network>,
    topology: Topology,
    saved: HashMap<OwnedObjectPath, Option<Vec<u8>>>,
}

impl NetworkService {
    pub fn new(events: Events) -> Self {
        Self {
            published: Published::new(events, Event::Network),
            topology: Topology::default(),
            saved: HashMap::new(),
        }
    }

    async fn load_saved(&mut self, peer: &Peer, objects: &Objects) {
        self.saved.retain(|path, _| objects.contains_key(path));
        for (path, interfaces) in objects {
            if !interfaces.contains_key(SETTINGS) || self.saved.contains_key(path) {
                continue;
            }
            let ssid = peer
                .call(path.as_str(), SETTINGS, "GetSettings", &())
                .await
                .ok()
                .and_then(|reply| reply.body().deserialize::<Settings>().ok())
                .and_then(|settings| property(settings.get("802-11-wireless")?, "ssid"));
            self.saved.insert(path.clone(), ssid);
        }
    }
}

impl ManagedService for NetworkService {
    const NAME: &'static str = MANAGER;
    const ABSENT: &'static str = "NetworkManager is not running";

    fn unavailable(&mut self, reason: &str) {
        self.topology = Topology::default();
        self.saved.clear();
        self.published.unavailable(reason);
    }

    async fn connected(&mut self, _peer: &Peer) -> zbus::Result<()> {
        self.saved.clear();
        Ok(())
    }

    fn observe(&mut self, signal: &Message) -> bool {
        let interface = signal_interface(signal).unwrap_or_default();
        if interface == SETTINGS
            && signal_member(signal).as_deref() == Some("Updated")
            && let Some(path) = signal.header().path()
        {
            self.saved
                .retain(|saved, _| saved.as_str() != path.as_str());
        }
        if interface == crate::dbus::PROPERTIES {
            return signal
                .body()
                .deserialize::<(String, Properties, Vec<String>)>()
                .is_ok_and(|(changed, _, _)| changed != STATISTICS);
        }
        true
    }

    async fn refresh(&mut self, peer: &Peer) -> zbus::Result<()> {
        let objects = peer.objects("/org/freedesktop").await?;
        self.load_saved(peer, &objects).await;
        match build(&objects, &self.saved) {
            Some((network, topology)) => {
                self.topology = topology;
                self.published.ready(network);
            }
            None => self
                .published
                .unavailable("NetworkManager returned an unexpected answer"),
        }
        Ok(())
    }

    fn execute(
        &mut self,
        peer: &Peer,
        command: Command,
    ) -> impl Future<Output = Result<(), String>> + Send + 'static {
        let peer = peer.clone();
        let topology = self.topology.clone();
        let saved = match &command {
            Command::ConnectWifi { ssid, .. } => self
                .saved
                .iter()
                .find(|(_, saved)| {
                    saved
                        .as_ref()
                        .is_some_and(|saved| String::from_utf8_lossy(saved) == *ssid)
                })
                .map(|(path, _)| path.clone()),
            _ => None,
        };
        async move {
            let device = || {
                topology
                    .wifi_device
                    .clone()
                    .ok_or_else(|| "No Wi-Fi adapter found".to_owned())
            };
            match command {
                Command::SetWifiEnabled(enabled) => peer
                    .set(MANAGER_PATH, MANAGER, "WirelessEnabled", enabled.into())
                    .await
                    .map_err(|error| format!("Could not switch Wi-Fi: {}", describe(&error))),
                Command::ScanWifi => {
                    let options = Properties::new();
                    peer.call(device()?.as_str(), WIRELESS, "RequestScan", &options)
                        .await
                        .map(drop)
                        .map_err(|error| format!("Could not scan for Wi-Fi: {}", describe(&error)))
                }
                Command::DisconnectWifi => peer
                    .call(device()?.as_str(), DEVICE, "Disconnect", &())
                    .await
                    .map(drop)
                    .map_err(|error| format!("Could not disconnect: {}", describe(&error))),
                Command::ConnectWifi { ssid, password } => {
                    connect(
                        peer,
                        topology,
                        saved,
                        ssid,
                        password.map(|secret| secret.reveal().to_owned()),
                    )
                    .await
                }
                _ => Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(text).unwrap()
    }

    fn value<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(value.into()).unwrap()
    }

    fn insert(objects: &mut Objects, at: &str, name: &str, values: Vec<(&str, OwnedVariant)>) {
        objects.entry(path(at)).or_default().insert(
            name.to_owned(),
            values
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        );
    }

    fn sample() -> Objects {
        let mut objects = Objects::new();
        insert(
            &mut objects,
            MANAGER_PATH,
            MANAGER,
            vec![
                ("State", value(70u32)),
                ("WirelessEnabled", value(true)),
                ("PrimaryConnection", value(path("/active/1").into_inner())),
            ],
        );
        insert(
            &mut objects,
            "/active/1",
            ACTIVE,
            vec![("Id", value("Home"))],
        );
        objects
    }

    #[test]
    fn missing_adapter_keeps_the_network_available() {
        let (network, _) = build(&sample(), &HashMap::new()).unwrap();
        assert!(network.online);
        assert_eq!(network.connection.as_deref(), Some("Home"));
        assert!(matches!(network.wifi, Availability::Unavailable(_)));
        assert!(build(&Objects::new(), &HashMap::new()).is_none());
    }

    #[test]
    fn access_points_are_grouped_and_sorted() {
        let mut objects = sample();
        insert(
            &mut objects,
            "/device/1",
            DEVICE,
            vec![("DeviceType", value(2u32))],
        );
        let points: Vec<_> = ["/ap/1", "/ap/2", "/ap/3", "/ap/4"]
            .map(|point| path(point).into_inner())
            .into();
        insert(
            &mut objects,
            "/device/1",
            WIRELESS,
            vec![
                ("ActiveAccessPoint", value(path("/ap/1").into_inner())),
                ("AccessPoints", value(points)),
            ],
        );
        for (at, ssid, strength, rsn) in [
            ("/ap/1", "Home", 40u8, 0x100u32),
            ("/ap/2", "Home", 70, 0x100),
            ("/ap/3", "Cafe", 90, 0),
            ("/ap/4", "", 99, 0),
        ] {
            insert(
                &mut objects,
                at,
                POINT,
                vec![
                    ("Ssid", value(ssid.as_bytes().to_vec())),
                    ("Strength", value(strength)),
                    ("RsnFlags", value(rsn)),
                ],
            );
        }
        let saved = HashMap::from([(path("/settings/1"), Some(b"Home".to_vec()))]);
        let (network, topology) = build(&objects, &saved).unwrap();
        let Availability::Ready(wifi) = network.wifi else {
            panic!("expected Wi-Fi");
        };
        assert_eq!(
            wifi.access_points,
            [
                AccessPoint {
                    ssid: "Home".to_owned(),
                    strength: 70,
                    secured: true,
                    saved: true,
                    active: true
                },
                AccessPoint {
                    ssid: "Cafe".to_owned(),
                    strength: 90,
                    secured: false,
                    saved: false,
                    active: false
                },
            ]
        );
        assert_eq!(topology.points[0].path, path("/ap/2"));
    }

    #[test]
    fn passwords_are_checked_before_use() {
        assert!(secret_settings(Security::Personal, Some("short")).is_err());
        assert!(secret_settings(Security::Personal, None).is_err());
        assert!(secret_settings(Security::Enterprise, Some("long enough")).is_err());
        assert!(secret_settings(Security::Open, None).unwrap().is_empty());
        assert!(
            secret_settings(Security::Personal, Some("long enough"))
                .unwrap()
                .contains_key("802-11-wireless-security")
        );
    }
}
