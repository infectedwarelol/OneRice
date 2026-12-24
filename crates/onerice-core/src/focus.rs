#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Move(Direction),
    Activate,
    Back,
    Menu,
    Search,
    PreviousPage,
    NextPage,
    Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

fn interval_gap(start: f32, length: f32, other_start: f32, other_length: f32) -> f32 {
    (other_start - (start + length))
        .max(start - (other_start + other_length))
        .max(0.0)
}

fn score(from: Bounds, to: Bounds, direction: Direction) -> Option<f32> {
    let from_center = (from.x + from.width / 2.0, from.y + from.height / 2.0);
    let to_center = (to.x + to.width / 2.0, to.y + to.height / 2.0);
    let horizontal = matches!(direction, Direction::Left | Direction::Right);
    let (travel, ahead) = match direction {
        Direction::Right => (to.x - (from.x + from.width), to_center.0 - from_center.0),
        Direction::Left => (from.x - (to.x + to.width), from_center.0 - to_center.0),
        Direction::Down => (to.y - (from.y + from.height), to_center.1 - from_center.1),
        Direction::Up => (from.y - (to.y + to.height), from_center.1 - to_center.1),
    };
    if ahead <= 0.0 || travel < -1.0 {
        return None;
    }
    let (gap, offset) = if horizontal {
        (
            interval_gap(from.y, from.height, to.y, to.height),
            (to_center.1 - from_center.1).abs(),
        )
    } else {
        (
            interval_gap(from.x, from.width, to.x, to.width),
            (to_center.0 - from_center.0).abs(),
        )
    };
    Some(travel.max(0.0) + gap * 4.0 + offset * 0.1)
}

pub fn nearest(from: Bounds, candidates: &[Bounds], direction: Direction) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter_map(|(index, bounds)| score(from, *bounds, direction).map(|score| (index, score)))
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds {
        Bounds {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn moves_between_large_and_stacked_tiles() {
        let tiles = [
            bounds(0.0, 0.0, 400.0, 400.0),
            bounds(410.0, 0.0, 195.0, 195.0),
            bounds(410.0, 205.0, 195.0, 195.0),
            bounds(0.0, 410.0, 195.0, 195.0),
        ];
        assert_eq!(nearest(tiles[1], &tiles, Direction::Down), Some(2));
        assert_eq!(nearest(tiles[2], &tiles, Direction::Left), Some(0));
        assert_eq!(nearest(tiles[0], &tiles, Direction::Down), Some(3));
        assert!(matches!(
            nearest(tiles[0], &tiles, Direction::Right),
            Some(1 | 2)
        ));
    }

    #[test]
    fn stops_at_edges() {
        let tiles = [bounds(0.0, 0.0, 10.0, 10.0), bounds(20.0, 0.0, 10.0, 10.0)];
        assert_eq!(nearest(tiles[0], &tiles, Direction::Left), None);
        assert_eq!(nearest(tiles[0], &tiles, Direction::Up), None);
        assert_eq!(nearest(tiles[1], &tiles, Direction::Right), None);
    }
}
