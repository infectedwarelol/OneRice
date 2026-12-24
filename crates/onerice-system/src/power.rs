use crate::dbus::describe;
use crate::events::Events;
use crate::hyprland;
use onerice_core::service::PowerAction;
use std::future::Future;
use zbus::Connection;

pub trait PowerBackend {
    fn logind(&self, method: &'static str) -> impl Future<Output = Result<(), String>> + Send;
    fn compositor(
        &self,
        request: &'static str,
    ) -> impl Future<Output = Result<String, String>> + Send;
}

#[derive(Clone, Copy)]
pub struct SystemPower;

impl PowerBackend for SystemPower {
    async fn logind(&self, method: &'static str) -> Result<(), String> {
        let result = async {
            Connection::system()
                .await?
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    method,
                    &true,
                )
                .await
                .map(drop)
        };
        result.await.map_err(|error| describe(&error))
    }

    async fn compositor(&self, request: &'static str) -> Result<String, String> {
        hyprland::request(request)
            .await
            .map_err(|error| error.to_string())
    }
}

pub async fn execute(backend: &impl PowerBackend, action: PowerAction) -> Result<(), String> {
    match action {
        PowerAction::Shutdown => backend.logind("PowerOff").await,
        PowerAction::Reboot => backend.logind("Reboot").await,
        PowerAction::Suspend => backend.logind("Suspend").await,
        PowerAction::Logout => {
            let reply = backend.compositor("dispatch hl.dsp.exit()").await?;
            if reply.trim() == "ok" {
                return Ok(());
            }
            let legacy = backend.compositor("dispatch exit").await?;
            if legacy.trim() == "ok" {
                Ok(())
            } else {
                Err(legacy.trim().to_owned())
            }
        }
    }
}

pub async fn run(backend: impl PowerBackend, action: PowerAction, events: Events) {
    if let Err(reason) = execute(&backend, action).await {
        let verb = match action {
            PowerAction::Shutdown => "shut down",
            PowerAction::Reboot => "restart",
            PowerAction::Suspend => "suspend",
            PowerAction::Logout => "log out",
        };
        events.error(format!("Could not {verb}: {reason}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::service::Event;
    use std::sync::Mutex;

    struct FakePower {
        calls: Mutex<Vec<&'static str>>,
        accepted: &'static str,
    }

    impl FakePower {
        fn new(accepted: &'static str) -> Self {
            Self {
                calls: Mutex::default(),
                accepted,
            }
        }
    }

    impl PowerBackend for &FakePower {
        async fn logind(&self, method: &'static str) -> Result<(), String> {
            self.calls.lock().unwrap().push(method);
            if self.accepted == "none" {
                Err("denied".to_owned())
            } else {
                Ok(())
            }
        }

        async fn compositor(&self, request: &'static str) -> Result<String, String> {
            self.calls.lock().unwrap().push(request);
            Ok(if request == self.accepted {
                "ok".to_owned()
            } else {
                "Invalid dispatcher".to_owned()
            })
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn actions_reach_the_right_backend() {
        for (action, accepted, expected) in [
            (PowerAction::Shutdown, "", vec!["PowerOff"]),
            (PowerAction::Reboot, "", vec!["Reboot"]),
            (PowerAction::Suspend, "", vec!["Suspend"]),
            (
                PowerAction::Logout,
                "dispatch hl.dsp.exit()",
                vec!["dispatch hl.dsp.exit()"],
            ),
            (
                PowerAction::Logout,
                "dispatch exit",
                vec!["dispatch hl.dsp.exit()", "dispatch exit"],
            ),
        ] {
            let fake = FakePower::new(accepted);
            assert_eq!(execute(&&fake, action).await, Ok(()));
            assert_eq!(*fake.calls.lock().unwrap(), expected);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn failures_are_reported() {
        let fake = FakePower::new("none");
        let (sender, receiver) = async_channel::unbounded();
        run(&fake, PowerAction::Reboot, Events::new(sender)).await;
        assert_eq!(
            receiver.recv().await.unwrap(),
            Event::Error("Could not restart: denied".to_owned())
        );
    }
}
