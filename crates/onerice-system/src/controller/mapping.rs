use evdev::{AbsoluteAxisCode, EventSummary, InputEvent, KeyCode};
use onerice_core::focus::{Action, Direction};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_INTERVAL: Duration = Duration::from_millis(110);
const PRESS_THRESHOLD: f32 = 0.55;
const RELEASE_THRESHOLD: f32 = 0.4;

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub minimum: i32,
    pub maximum: i32,
}

impl Range {
    fn normalize(self, value: i32) -> f32 {
        let (minimum, maximum) = (self.minimum as f32, self.maximum as f32);
        let half = (maximum - minimum) / 2.0;
        if half <= 0.0 {
            return 0.0;
        }
        ((value as f32 - minimum - half) / half).clamp(-1.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Button(KeyCode),
    Hat,
    Stick,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    origin: Origin,
    direction: Direction,
    repeat_at: Instant,
}

pub struct Mapper {
    overlay: KeyCode,
    search: KeyCode,
    ranges: HashMap<u16, Range>,
    stick: (f32, f32),
    held: Option<Held>,
    suppressed: bool,
}

fn direction_button(code: KeyCode) -> Option<Direction> {
    match code {
        KeyCode::BTN_DPAD_UP => Some(Direction::Up),
        KeyCode::BTN_DPAD_DOWN => Some(Direction::Down),
        KeyCode::BTN_DPAD_LEFT => Some(Direction::Left),
        KeyCode::BTN_DPAD_RIGHT => Some(Direction::Right),
        _ => None,
    }
}

impl Mapper {
    pub fn new(overlay: KeyCode, search: KeyCode, ranges: HashMap<u16, Range>) -> Self {
        Self {
            overlay,
            search,
            ranges,
            stick: (0.0, 0.0),
            held: None,
            suppressed: false,
        }
    }

    pub fn suppress(&mut self, suppressed: bool) {
        self.suppressed = suppressed;
        self.held = None;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.held.map(|held| held.repeat_at)
    }

    pub fn repeat(&mut self, now: Instant) -> Option<Action> {
        let held = self.held.as_mut().filter(|held| held.repeat_at <= now)?;
        held.repeat_at = now + REPEAT_INTERVAL;
        Some(Action::Move(held.direction))
    }

    pub fn handle(&mut self, event: InputEvent, now: Instant) -> Option<Action> {
        match event.destructure() {
            EventSummary::Key(_, code, value) => self.button(code, value, now),
            EventSummary::AbsoluteAxis(_, code, value) => self.axis(code, value, now),
            _ => None,
        }
    }

    fn button(&mut self, code: KeyCode, value: i32, now: Instant) -> Option<Action> {
        if value == 0 {
            self.release(Origin::Button(code));
            return None;
        }
        if value != 1 {
            return None;
        }
        if code == self.overlay {
            return Some(Action::Overlay);
        }
        if self.suppressed {
            return None;
        }
        if let Some(direction) = direction_button(code) {
            return self.press(Origin::Button(code), direction, now);
        }
        match code {
            KeyCode::BTN_SOUTH => Some(Action::Activate),
            KeyCode::BTN_EAST => Some(Action::Back),
            KeyCode::BTN_START => Some(Action::Menu),
            KeyCode::BTN_TL => Some(Action::PreviousPage),
            KeyCode::BTN_TR => Some(Action::NextPage),
            code if code == self.search => Some(Action::Search),
            _ => None,
        }
    }

    fn axis(&mut self, code: AbsoluteAxisCode, value: i32, now: Instant) -> Option<Action> {
        match code {
            AbsoluteAxisCode::ABS_HAT0X | AbsoluteAxisCode::ABS_HAT0Y => {
                let horizontal = code == AbsoluteAxisCode::ABS_HAT0X;
                let direction = match (horizontal, value.signum()) {
                    (true, -1) => Direction::Left,
                    (true, 1) => Direction::Right,
                    (false, -1) => Direction::Up,
                    (false, 1) => Direction::Down,
                    _ => {
                        if self.held.is_some_and(|held| {
                            held.origin == Origin::Hat
                                && matches!(held.direction, Direction::Left | Direction::Right)
                                    == horizontal
                        }) {
                            self.held = None;
                        }
                        return None;
                    }
                };
                self.press(Origin::Hat, direction, now)
            }
            AbsoluteAxisCode::ABS_X | AbsoluteAxisCode::ABS_Y => {
                let range = self.ranges.get(&code.0)?;
                let position = range.normalize(value);
                if code == AbsoluteAxisCode::ABS_X {
                    self.stick.0 = position;
                } else {
                    self.stick.1 = position;
                }
                self.move_stick(now)
            }
            _ => None,
        }
    }

    fn move_stick(&mut self, now: Instant) -> Option<Action> {
        let (x, y) = self.stick;
        let current = self
            .held
            .filter(|held| held.origin == Origin::Stick)
            .map(|held| held.direction);
        if let Some(direction) = current {
            let along = match direction {
                Direction::Left => -x,
                Direction::Right => x,
                Direction::Up => -y,
                Direction::Down => y,
            };
            let across = match direction {
                Direction::Left | Direction::Right => y.abs(),
                Direction::Up | Direction::Down => x.abs(),
            };
            if along >= RELEASE_THRESHOLD && across <= along + 0.2 {
                return None;
            }
            self.release(Origin::Stick);
        }
        if x.abs().max(y.abs()) < PRESS_THRESHOLD {
            return None;
        }
        let direction = match (x.abs() >= y.abs(), x > 0.0, y > 0.0) {
            (true, true, _) => Direction::Right,
            (true, false, _) => Direction::Left,
            (false, _, true) => Direction::Down,
            (false, _, false) => Direction::Up,
        };
        self.press(Origin::Stick, direction, now)
    }

    fn press(&mut self, origin: Origin, direction: Direction, now: Instant) -> Option<Action> {
        if self.suppressed {
            return None;
        }
        self.held = Some(Held {
            origin,
            direction,
            repeat_at: now + REPEAT_DELAY,
        });
        Some(Action::Move(direction))
    }

    fn release(&mut self, origin: Origin) {
        if self.held.is_some_and(|held| held.origin == origin) {
            self.held = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::EventType;

    const LEFT: Action = Action::Move(Direction::Left);
    const RIGHT: Action = Action::Move(Direction::Right);
    const DOWN: Action = Action::Move(Direction::Down);

    fn mapper() -> Mapper {
        let range = Range {
            minimum: -32768,
            maximum: 32767,
        };
        Mapper::new(
            KeyCode::BTN_MODE,
            KeyCode::BTN_NORTH,
            HashMap::from([
                (AbsoluteAxisCode::ABS_X.0, range),
                (AbsoluteAxisCode::ABS_Y.0, range),
            ]),
        )
    }

    fn key(code: KeyCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::KEY.0, code.0, value)
    }

    fn axis(code: AbsoluteAxisCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::ABSOLUTE.0, code.0, value)
    }

    #[test]
    fn buttons_map_to_actions_once() {
        let mut mapper = mapper();
        let now = Instant::now();
        for (code, action) in [
            (KeyCode::BTN_SOUTH, Action::Activate),
            (KeyCode::BTN_EAST, Action::Back),
            (KeyCode::BTN_START, Action::Menu),
            (KeyCode::BTN_NORTH, Action::Search),
            (KeyCode::BTN_TL, Action::PreviousPage),
            (KeyCode::BTN_TR, Action::NextPage),
            (KeyCode::BTN_MODE, Action::Overlay),
        ] {
            assert_eq!(mapper.handle(key(code, 1), now), Some(action));
            assert_eq!(mapper.handle(key(code, 2), now), None);
            assert_eq!(mapper.handle(key(code, 0), now), None);
        }
        assert_eq!(mapper.handle(key(KeyCode::BTN_THUMBL, 1), now), None);
    }

    #[test]
    fn overlay_button_replaces_the_default_meaning() {
        let mut mapper = Mapper::new(KeyCode::BTN_START, KeyCode::BTN_NORTH, HashMap::new());
        let now = Instant::now();
        assert_eq!(
            mapper.handle(key(KeyCode::BTN_START, 1), now),
            Some(Action::Overlay)
        );
        assert_eq!(mapper.handle(key(KeyCode::BTN_MODE, 1), now), None);
    }

    #[test]
    fn directions_repeat_until_released() {
        let mut mapper = mapper();
        let start = Instant::now();
        let hat = AbsoluteAxisCode::ABS_HAT0X;
        assert_eq!(mapper.handle(axis(hat, -1), start), Some(LEFT));
        assert_eq!(mapper.repeat(start + REPEAT_DELAY / 2), None);
        assert_eq!(mapper.deadline(), Some(start + REPEAT_DELAY));
        assert_eq!(mapper.repeat(start + REPEAT_DELAY), Some(LEFT));
        assert_eq!(
            mapper.deadline(),
            Some(start + REPEAT_DELAY + REPEAT_INTERVAL)
        );
        mapper.handle(axis(AbsoluteAxisCode::ABS_HAT0Y, 0), start);
        assert!(mapper.deadline().is_some());
        mapper.handle(axis(hat, 0), start);
        assert_eq!(mapper.deadline(), None);
    }

    #[test]
    fn stick_uses_deadzone_and_hysteresis() {
        let mut mapper = mapper();
        let now = Instant::now();
        let x = AbsoluteAxisCode::ABS_X;
        assert_eq!(mapper.handle(axis(x, 12000), now), None);
        assert_eq!(mapper.handle(axis(x, 25000), now), Some(RIGHT));
        assert_eq!(mapper.handle(axis(x, 15000), now), None);
        assert!(mapper.deadline().is_some());
        assert_eq!(mapper.handle(axis(x, 9000), now), None);
        assert_eq!(mapper.deadline(), None);
        assert_eq!(
            mapper.handle(axis(AbsoluteAxisCode::ABS_Y, 32767), now),
            Some(DOWN)
        );
        assert_eq!(
            Range {
                minimum: 0,
                maximum: 0
            }
            .normalize(5),
            0.0
        );
    }

    #[test]
    fn only_overlay_works_while_suppressed() {
        let mut mapper = mapper();
        let now = Instant::now();
        mapper.handle(key(KeyCode::BTN_DPAD_LEFT, 1), now);
        mapper.suppress(true);
        assert_eq!(mapper.deadline(), None);
        assert_eq!(mapper.handle(key(KeyCode::BTN_SOUTH, 1), now), None);
        assert_eq!(
            mapper.handle(axis(AbsoluteAxisCode::ABS_X, 32767), now),
            None
        );
        assert_eq!(
            mapper.handle(key(KeyCode::BTN_MODE, 1), now),
            Some(Action::Overlay)
        );
        mapper.suppress(false);
        assert_eq!(
            mapper.handle(key(KeyCode::BTN_SOUTH, 1), now),
            Some(Action::Activate)
        );
    }
}
