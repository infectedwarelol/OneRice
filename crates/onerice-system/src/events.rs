use async_channel::Sender;
use onerice_core::service::{Availability, Event};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Events(Sender<Event>);

impl Events {
    pub fn new(sender: Sender<Event>) -> Self {
        Self(sender)
    }

    pub fn send(&self, event: Event) {
        let _ = self.0.try_send(event);
    }

    pub fn error(&self, message: impl Into<String>) {
        self.send(Event::Error(message.into()));
    }

    pub async fn closed(&self) {
        self.0.closed().await;
    }
}

pub struct Published<T> {
    events: Events,
    wrap: fn(Availability<T>) -> Event,
    last: Option<Availability<T>>,
}

impl<T: Clone + PartialEq> Published<T> {
    pub fn new(events: Events, wrap: fn(Availability<T>) -> Event) -> Self {
        Self {
            events,
            wrap,
            last: None,
        }
    }

    pub fn publish(&mut self, value: Availability<T>) {
        if self.last.as_ref() != Some(&value) {
            self.last = Some(value.clone());
            self.events.send((self.wrap)(value));
        }
    }

    pub fn ready(&mut self, value: T) {
        self.publish(Availability::Ready(value));
    }

    pub fn unavailable(&mut self, reason: impl Into<String>) {
        self.publish(Availability::Unavailable(reason.into()));
    }

    pub fn reason(&self) -> Option<&str> {
        match &self.last {
            Some(Availability::Unavailable(reason)) => Some(reason),
            _ => None,
        }
    }
}

pub struct Backoff(Duration);

impl Backoff {
    const INITIAL: Duration = Duration::from_secs(1);
    const MAXIMUM: Duration = Duration::from_secs(60);

    pub fn new() -> Self {
        Self(Self::INITIAL)
    }

    pub fn reset(&mut self) {
        self.0 = Self::INITIAL;
    }

    pub fn advance(&mut self) -> Duration {
        let delay = self.0;
        self.0 = (delay * 2).min(Self::MAXIMUM);
        delay
    }

    pub async fn wait(&mut self) {
        tokio::time::sleep(self.advance()).await;
    }
}

pub fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
