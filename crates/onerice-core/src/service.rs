use crate::focus::Action;
use crate::library::LibraryEntry;
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability<T> {
    Pending,
    Ready(T),
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessPoint {
    pub ssid: String,
    pub strength: u8,
    pub secured: bool,
    pub saved: bool,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub online: bool,
    pub connection: Option<String>,
    pub wifi: Availability<Wifi>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wifi {
    pub enabled: bool,
    pub access_points: Vec<AccessPoint>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bluetooth {
    pub powered: bool,
    pub discovering: bool,
    pub devices: Vec<BluetoothDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioOutput {
    pub id: u32,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audio {
    pub volume_percent: u8,
    pub muted: bool,
    pub outputs: Vec<AudioOutput>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Shutdown,
    Reboot,
    Suspend,
    Logout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackageSource {
    Pacman,
    Flathub,
    Aur,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub source: PackageSource,
    pub id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub installed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDetails {
    pub package: Package,
    pub description: String,
    pub homepage: Option<String>,
    pub build_script: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobState {
    Running(String),
    Succeeded,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationAction {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    pub application: String,
    pub icon: String,
    pub summary: String,
    pub body: String,
    pub critical: bool,
    pub timeout_ms: Option<u32>,
    pub received_at: u64,
    pub actions: Vec<NotificationAction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchStep {
    Next,
    Previous,
    Commit,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWindow {
    pub address: String,
    pub class: String,
    pub title: String,
    pub size: (i32, i32),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Preview {
    pub address: String,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl fmt::Debug for Preview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Preview")
            .field("address", &self.address)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    RefreshLibrary,
    Launch(String),
    UninstallEntry(String),
    SetWifiEnabled(bool),
    ScanWifi,
    ConnectWifi {
        ssid: String,
        password: Option<Secret>,
    },
    DisconnectWifi,
    SetBluetoothPowered(bool),
    SetBluetoothDiscovery(bool),
    PairBluetooth(String),
    ConnectBluetooth(String),
    DisconnectBluetooth(String),
    SetVolume(u8),
    SetMuted(bool),
    SelectOutput(u32),
    SetBrightness(u8),
    BrowsePackages(PackageSource),
    SearchPackages {
        request: u64,
        query: String,
    },
    LoadPackage(Package),
    InstallPackage(Package),
    RemovePackage(Package),
    DismissNotification(u32),
    InvokeNotification {
        id: u32,
        key: String,
    },
    FocusWindow(String),
    Power(PowerAction),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Library(Vec<LibraryEntry>),
    Launched {
        id: String,
        launched_at: u64,
    },
    Network(Availability<Network>),
    Bluetooth(Availability<Bluetooth>),
    Audio(Availability<Audio>),
    Brightness(Availability<u8>),
    BrowseResults {
        source: PackageSource,
        packages: Result<Vec<Package>, String>,
    },
    SearchResults {
        request: u64,
        source: PackageSource,
        packages: Result<Vec<Package>, String>,
    },
    PackageLoaded {
        source: PackageSource,
        id: String,
        details: Result<PackageDetails, String>,
    },
    PackageJob {
        package: Package,
        state: JobState,
    },
    NotificationServer(Availability<()>),
    NotificationReceived(Notification),
    NotificationClosed(u32),
    ControllerConnected(String),
    ControllerDisconnected(String),
    SwitchOpened {
        windows: Vec<OpenWindow>,
        focused: bool,
    },
    Switch(SwitchStep),
    WindowPreview(Preview),
    Input(Action),
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_never_reach_debug_output() {
        let command = Command::ConnectWifi {
            ssid: "home".to_owned(),
            password: Some(Secret::new("hunter22")),
        };
        assert!(!format!("{command:?}").contains("hunter22"));
    }
}
