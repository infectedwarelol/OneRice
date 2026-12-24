use crate::dbus::describe;
use crate::events::{Backoff, Events, Published};
use onerice_core::service::{Command, Event};
use rustix::net::netlink::{KOBJECT_UEVENT, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, recv, socket_with};
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc::UnboundedReceiver;
use zbus::Connection;

const ROOT: &str = "/sys/class/backlight";
const ABSENT: &str = "This display has no adjustable brightness";
const LOGIND: &str = "org.freedesktop.login1";
const SESSION: &str = "org.freedesktop.login1.Session";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";

#[derive(Debug, PartialEq, Eq)]
struct Backlight {
    name: String,
    current: u32,
    maximum: u32,
}

impl Backlight {
    fn percent(&self) -> u8 {
        let percent =
            (u64::from(self.current) * 100 + u64::from(self.maximum) / 2) / u64::from(self.maximum);
        u8::try_from(percent.min(100)).unwrap_or(100)
    }

    fn raw(&self, percent: u8) -> u32 {
        let raw = (u64::from(self.maximum) * u64::from(percent.min(100)) + 50) / 100;
        u32::try_from(raw).unwrap_or(self.maximum).max(1)
    }
}

fn number(path: PathBuf) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn read(root: &Path) -> Option<Backlight> {
    let mut devices: Vec<_> = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let priority = match fs::read_to_string(path.join("type")).ok()?.trim() {
                "firmware" => 0,
                "platform" => 1,
                _ => 2,
            };
            let maximum = number(path.join("max_brightness")).filter(|maximum| *maximum > 0)?;
            let backlight = Backlight {
                name: entry.file_name().to_string_lossy().into_owned(),
                current: number(path.join("brightness"))?,
                maximum,
            };
            Some((priority, backlight))
        })
        .collect();
    devices.sort_by(|left, right| (left.0, &left.1.name).cmp(&(right.0, &right.1.name)));
    devices.into_iter().next().map(|(_, backlight)| backlight)
}

fn open_uevents() -> io::Result<AsyncFd<OwnedFd>> {
    let socket = socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        Some(KOBJECT_UEVENT),
    )?;
    bind(&socket, &SocketAddrNetlink::new(0, 1))?;
    unsafe { AsyncFd::register(socket) }.map_err(io::Error::from)
}

fn concerns_backlight(message: &[u8]) -> bool {
    message
        .split(|byte| *byte == 0)
        .any(|field| field == b"SUBSYSTEM=backlight")
}

async fn wait_for_change(uevents: &AsyncFd<OwnedFd>) {
    let mut buffer = [0u8; 8192];
    loop {
        let Ok(mut ready) = uevents.readable().await else {
            return std::future::pending().await;
        };
        let received = ready.try_io(|socket| {
            recv(socket.get_ref(), &mut buffer[..], RecvFlags::empty()).map_err(io::Error::from)
        });
        match received {
            Ok(Ok((length, _))) if concerns_backlight(&buffer[..length.min(8192)]) => return,
            Ok(Err(error)) if error.raw_os_error() == Some(105) => return,
            _ => {}
        }
    }
}

async fn write(backlight: &Backlight, percent: u8) -> zbus::Result<()> {
    Connection::system()
        .await?
        .call_method(
            Some(LOGIND),
            SESSION_PATH,
            Some(SESSION),
            "SetBrightness",
            &("backlight", backlight.name.as_str(), backlight.raw(percent)),
        )
        .await
        .map(drop)
}

pub async fn run(mut commands: UnboundedReceiver<Command>, events: Events) {
    let root = Path::new(ROOT);
    let mut published = Published::new(events.clone(), Event::Brightness);
    let mut backoff = Backoff::new();
    let mut publish = || match read(root) {
        Some(backlight) => published.ready(backlight.percent()),
        None => published.unavailable(ABSENT),
    };
    publish();
    let uevents = loop {
        match open_uevents() {
            Ok(uevents) => break uevents,
            Err(_) => backoff.wait().await,
        }
    };
    loop {
        tokio::select! {
            () = wait_for_change(&uevents) => publish(),
            command = commands.recv() => {
                let Some(mut command) = command else {
                    return;
                };
                while let Ok(next) = commands.try_recv() {
                    command = next;
                }
                let Command::SetBrightness(percent) = command else {
                    continue;
                };
                match read(root) {
                    None => events.error(ABSENT),
                    Some(backlight) => {
                        if let Err(error) = write(&backlight, percent).await {
                            events.error(format!("Could not change the brightness: {}", describe(&error)));
                        }
                        publish();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_firmware_and_ignores_broken_devices() {
        let root = crate::testing::directory("backlight");
        assert_eq!(read(&root), None);
        for (name, kind, current, maximum) in [
            ("raw", "raw", "10", "100"),
            ("acpi", "firmware", "120", "255"),
            ("broken", "firmware", "x", "0"),
        ] {
            let device = root.join(name);
            fs::create_dir(&device).unwrap();
            fs::write(device.join("type"), kind).unwrap();
            fs::write(device.join("brightness"), current).unwrap();
            fs::write(device.join("max_brightness"), maximum).unwrap();
        }
        let backlight = read(&root).unwrap();
        assert_eq!(backlight.name, "acpi");
        assert_eq!(backlight.percent(), 47);
        assert_eq!(backlight.raw(0), 1);
        assert_eq!(backlight.raw(200), 255);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_backlight_events_matter() {
        assert!(concerns_backlight(
            b"change@/devices/x\0ACTION=change\0SUBSYSTEM=backlight\0"
        ));
        assert!(!concerns_backlight(b"add@/devices/y\0SUBSYSTEM=usb\0"));
    }
}
