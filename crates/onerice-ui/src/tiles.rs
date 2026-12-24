use onerice_core::config::{PinnedTile, State, TileSize};
use onerice_core::focus::{Bounds, Direction, nearest};
use onerice_core::library::{Icon, Kind, LibraryEntry};

const SEED_SIZES: [TileSize; 5] = [
    TileSize::Large,
    TileSize::Wide,
    TileSize::Small,
    TileSize::Small,
    TileSize::Wide,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub column: i32,
    pub row: i32,
    pub width: i32,
    pub height: i32,
}

impl Cell {
    fn overlaps(self, other: Self) -> bool {
        self.column < other.column + other.width
            && other.column < self.column + self.width
            && self.row < other.row + other.height
            && other.row < self.row + self.height
    }

    fn bounds(self) -> Bounds {
        Bounds {
            x: self.column as f32,
            y: self.row as f32,
            width: self.width as f32,
            height: self.height as f32,
        }
    }
}

fn span(size: TileSize) -> (i32, i32) {
    match size {
        TileSize::Small => (1, 1),
        TileSize::Wide => (2, 1),
        TileSize::Large => (3, 2),
    }
}

pub fn arrange(sizes: &[TileSize], columns: i32) -> Vec<Cell> {
    let mut placed: Vec<Cell> = Vec::with_capacity(sizes.len());
    for size in sizes {
        let (width, height) = span(*size);
        let width = width.min(columns);
        let cell = (0..)
            .flat_map(|row| (0..=columns - width).map(move |column| (row, column)))
            .map(|(row, column)| Cell {
                column,
                row,
                width,
                height,
            })
            .find(|cell| !placed.iter().any(|other| cell.overlaps(*other)));
        placed.extend(cell);
    }
    placed
}

pub fn is_pinned(state: &State, id: &str) -> bool {
    state.tiles.iter().any(|tile| tile.id == id)
}

pub fn toggle_pin(state: &mut State, id: &str) {
    if is_pinned(state, id) {
        state.tiles.retain(|tile| tile.id != id);
    } else {
        let size = if state.tiles.is_empty() {
            TileSize::Large
        } else {
            TileSize::Small
        };
        state.tiles.push(PinnedTile {
            id: id.to_owned(),
            size,
        });
    }
}

pub fn resize(state: &mut State, id: &str, size: TileSize) {
    for tile in &mut state.tiles {
        if tile.id == id {
            tile.size = size;
        } else if size == TileSize::Large && tile.size == TileSize::Large {
            tile.size = TileSize::Wide;
        }
    }
}

pub fn move_onto(state: &mut State, id: &str, target: &str) {
    let position = |wanted: &str| state.tiles.iter().position(|tile| tile.id == wanted);
    if let (Some(from), Some(to)) = (position(id), position(target)) {
        let tile = state.tiles.remove(from);
        state.tiles.insert(to, tile);
    }
}

pub fn move_towards(
    state: &mut State,
    visible: &[PinnedTile],
    id: &str,
    direction: Direction,
    columns: i32,
) -> bool {
    let sizes: Vec<TileSize> = visible.iter().map(|tile| tile.size).collect();
    let bounds: Vec<Bounds> = arrange(&sizes, columns)
        .into_iter()
        .map(Cell::bounds)
        .collect();
    let Some(current) = visible.iter().position(|tile| tile.id == id) else {
        return false;
    };
    let Some(target) = nearest(bounds[current], &bounds, direction) else {
        return false;
    };
    move_onto(state, id, &visible[target].id);
    true
}

pub fn needs_seed(state: &State) -> bool {
    state.tiles.is_empty() && state.recents.is_empty() && state.hidden.is_empty()
}

pub fn seed(entries: &[LibraryEntry], preferred: &[String]) -> Vec<PinnedTile> {
    let preference = |entry: &LibraryEntry| {
        preferred
            .iter()
            .position(|name| entry.id.contains(name.as_str()))
            .unwrap_or(preferred.len())
    };
    let mut candidates: Vec<&LibraryEntry> = entries
        .iter()
        .filter(|entry| !entry.terminal && entry.icon != Icon::Missing)
        .collect();
    candidates.sort_by_key(|entry| {
        (
            entry.kind != Kind::Game,
            entry.artwork.is_none(),
            preference(entry),
        )
    });
    let games = candidates
        .iter()
        .filter(|entry| entry.kind == Kind::Game)
        .count()
        .min(3);
    let apps = candidates
        .iter()
        .filter(|entry| entry.kind == Kind::App)
        .take(SEED_SIZES.len() - games);
    let picked: Vec<&LibraryEntry> = candidates.iter().take(games).chain(apps).copied().collect();
    picked
        .into_iter()
        .zip(SEED_SIZES)
        .map(|(entry, size)| PinnedTile {
            id: entry.id.clone(),
            size,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::library::Source;

    fn entry(id: &str, kind: Kind) -> LibraryEntry {
        LibraryEntry {
            id: id.to_owned(),
            name: id.to_owned(),
            source: Source::Desktop,
            kind,
            icon: Icon::Named(id.to_owned()),
            artwork: None,
            command: vec![id.to_owned()],
            working_directory: None,
            terminal: false,
            removable: false,
        }
    }

    fn state(ids: &[&str]) -> State {
        let mut state = State::default();
        for id in ids {
            toggle_pin(&mut state, id);
        }
        state
    }

    #[test]
    fn seeded_sizes_fill_two_rows_without_holes() {
        let cells = arrange(&SEED_SIZES, 6);
        let area: i32 = cells.iter().map(|cell| cell.width * cell.height).sum();
        assert_eq!(area, 12);
        assert!(cells.iter().all(|cell| cell.row + cell.height <= 2));
        for (index, cell) in cells.iter().enumerate() {
            assert!(!cells[..index].iter().any(|other| cell.overlaps(*other)));
        }
    }

    #[test]
    fn narrow_grids_still_place_every_tile() {
        assert_eq!(arrange(&SEED_SIZES, 2).len(), SEED_SIZES.len());
    }

    #[test]
    fn only_one_tile_is_dominant() {
        let mut state = state(&["a", "b", "c"]);
        assert_eq!(state.tiles[0].size, TileSize::Large);
        resize(&mut state, "b", TileSize::Large);
        assert_eq!(state.tiles[0].size, TileSize::Wide);
        assert_eq!(state.tiles[1].size, TileSize::Large);
    }

    #[test]
    fn moving_takes_the_place_of_the_neighbour() {
        let mut state = state(&["a", "b", "c"]);
        let visible = state.tiles.clone();
        assert!(move_towards(&mut state, &visible, "b", Direction::Right, 6));
        let ids: Vec<_> = state.tiles.iter().map(|tile| tile.id.as_str()).collect();
        assert_eq!(ids, ["a", "c", "b"]);
        let visible = state.tiles.clone();
        assert!(!move_towards(
            &mut state,
            &visible,
            "b",
            Direction::Right,
            6
        ));
    }

    #[test]
    fn seed_prefers_games_then_favoured_apps() {
        let entries = [
            entry("avahi", Kind::App),
            entry("firefox", Kind::App),
            entry("celeste", Kind::Game),
        ];
        let tiles = seed(&entries, &["firefox".to_owned()]);
        let ids: Vec<_> = tiles.iter().map(|tile| tile.id.as_str()).collect();
        assert_eq!(ids, ["celeste", "firefox", "avahi"]);
        assert_eq!(tiles[0].size, TileSize::Large);
        assert!(seed(&[], &[]).is_empty());
    }
}
