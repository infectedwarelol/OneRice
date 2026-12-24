use crate::canvas::Canvas;
use crate::theme;
use gtk4::prelude::*;
use gtk4::{Snapshot, gdk, graphene, gsk};

const GRID: f32 = 24.0;
const LINE: f32 = 1.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Home,
    Library,
    Store,
    Settings,
    Profile,
    Search,
    Quick,
    Bell,
    BellOff,
    Power,
    Restart,
    Sleep,
    Leave,
    Wifi,
    WifiOff,
    Bluetooth,
    Volume,
    Muted,
    Output,
    Brightness,
    Lock,
    Check,
    Forward,
    Up,
    Folder,
    Picture,
    Game,
    App,
    Close,
}

impl Glyph {
    pub const ALL: [Self; 29] = [
        Self::Home,
        Self::Library,
        Self::Store,
        Self::Settings,
        Self::Profile,
        Self::Search,
        Self::Quick,
        Self::Bell,
        Self::BellOff,
        Self::Power,
        Self::Restart,
        Self::Sleep,
        Self::Leave,
        Self::Wifi,
        Self::WifiOff,
        Self::Bluetooth,
        Self::Volume,
        Self::Muted,
        Self::Output,
        Self::Brightness,
        Self::Lock,
        Self::Check,
        Self::Forward,
        Self::Up,
        Self::Folder,
        Self::Picture,
        Self::Game,
        Self::App,
        Self::Close,
    ];

    fn outline(self) -> &'static str {
        match self {
            Self::Home => "M3 21 V13 H7 V9 H11 V4 H13 V9 H17 V13 H21 V21 H14 V16 H10 V21 Z",
            Self::Library => {
                "M3 3 H14 V14 H3 Z M17 3 H21 V8 H17 Z M17 11 H21 V21 H17 Z M3 17 H14 V21 H3 Z"
            }
            Self::Store => "M4 8 H20 V21 H4 Z M8 8 V3 H16 V8 M8 13 H16",
            Self::Settings => {
                "M3 6 H12 M17 6 H21 M12 3 H17 V9 H12 Z M3 18 H6 M11 18 H21 M6 15 H11 V21 H6 Z"
            }
            Self::Profile => "M8 3 H16 V11 H8 Z M3 21 V18 H6 V15 H18 V18 H21 V21 Z",
            Self::Search => "M4 4 H15 V15 H4 Z M15 15 L21 21",
            Self::Quick => "M3 5 H21 M3 12 H15 M3 19 H9",
            Self::Bell => "M4 17 V15 H6 V7 H9 V4 H15 V7 H18 V15 H20 V17 Z M10 21 H14",
            Self::BellOff => {
                "M4 17 V15 H6 V7 H9 V4 H15 V7 H18 V15 H20 V17 Z M10 21 H14 M3 3 L21 21"
            }
            Self::Power => "M12 3 V12 M8 5 H5 V20 H19 V5 H16",
            Self::Restart => "M20 12 V20 H4 V5 H18 M14 1 L18 5 L14 9",
            Self::Sleep => "M4 4 H12 L4 13 H12 M14 12 H20 L14 20 H20",
            Self::Leave => "M12 4 H4 V20 H12 M9 12 H21 M17 8 L21 12 L17 16",
            Self::Wifi => "M3 9 V6 H21 V9 M7 14 V11 H17 V14 M11 18 H13 V20 H11 Z",
            Self::WifiOff => "M3 9 V6 H21 V9 M7 14 V11 H17 V14 M11 18 H13 V20 H11 Z M3 21 L21 3",
            Self::Bluetooth => "M6 7 L18 17 L12 22 V2 L18 7 L6 17",
            Self::Volume => "M3 9 H7 L12 4 V20 L7 15 H3 Z M16 9 V15 M20 6 V18",
            Self::Muted => "M3 9 H7 L12 4 V20 L7 15 H3 Z M16 9 L21 15 M21 9 L16 15",
            Self::Output => "M5 2 H19 V22 H5 Z M9 12 H15 V18 H9 Z M11 6 H13",
            Self::Brightness => {
                "M8 8 H16 V16 H8 Z M12 2 V4 M12 20 V22 M2 12 H4 M20 12 H22 M5 5 L6 6 M18 18 L19 19 M19 5 L18 6 M6 18 L5 19"
            }
            Self::Lock => "M5 11 H19 V21 H5 Z M8 11 V4 H16 V11",
            Self::Check => "M4 12 L10 18 L20 6",
            Self::Forward => "M9 5 L16 12 L9 19",
            Self::Up => "M12 20 V4 M6 10 L12 4 L18 10",
            Self::Folder => "M3 5 H10 V8 H21 V20 H3 Z",
            Self::Picture => "M3 4 H21 V20 H3 Z M3 17 H7 V14 H11 V17 H14 V11 H18 V15 H21",
            Self::Game => "M3 8 H21 V18 H16 V15 H8 V18 H3 Z M7 10 V13 M5 11 H9 M16 11 H18",
            Self::App => "M3 4 H21 V20 H3 Z M3 9 H21 M6 6 H7",
            Self::Close => "M5 5 L19 19 M19 5 L5 19",
        }
    }

    fn path(self) -> Option<gsk::Path> {
        gsk::Path::parse(self.outline()).ok()
    }

    pub fn widget(self, size: i32) -> Canvas {
        let path = self.path();
        let canvas = Canvas::new(size, size, move |snapshot, width, height, color| {
            if let Some(path) = &path {
                stroke(snapshot, path, width, height, &color);
            }
        });
        canvas.set_halign(gtk4::Align::Center);
        canvas.set_valign(gtk4::Align::Center);
        canvas
    }

    pub fn paintable(self, size: i32) -> Option<gdk::Paintable> {
        let extent = size as f32;
        let snapshot = Snapshot::new();
        stroke(
            &snapshot,
            &self.path()?,
            extent,
            extent,
            &theme::rgba(theme::TEXT_MUTED),
        );
        snapshot.to_paintable(Some(&graphene::Size::new(extent, extent)))
    }
}

fn stroke(snapshot: &Snapshot, path: &gsk::Path, width: f32, height: f32, color: &gdk::RGBA) {
    let scale = width.min(height) / GRID;
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        (width - GRID * scale) / 2.0,
        (height - GRID * scale) / 2.0,
    ));
    snapshot.scale(scale, scale);
    snapshot.append_stroke(path, &gsk::Stroke::new(LINE), color);
    snapshot.restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outline_parses() {
        for glyph in Glyph::ALL {
            assert!(glyph.path().is_some(), "{glyph:?}");
        }
    }
}
