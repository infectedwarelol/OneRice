use async_channel::{Receiver, Sender};
use onerice_core::service::{Command, Event};

pub struct Services {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
}
