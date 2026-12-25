use crate::artwork;
use crate::context::Context;
use crate::glyph::Glyph;
use crate::theme;
use crate::widgets::{clear, column, label, line};
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, ContentFit, GestureClick, IconTheme, Image, Overflow,
    Picture, gdk, glib,
};
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use onerice_core::library::LibraryEntry;
use onerice_core::service::{Command, OpenWindow, Preview, SwitchStep};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

const REVEAL_DELAY: Duration = Duration::from_millis(120);
const PREVIEW_HEIGHTS: [i32; 6] = [220, 180, 140, 110, 80, 50];
const NARROWEST: f64 = 0.8;
const WIDEST: f64 = 2.0;
const TILE_PADDING: i32 = 12;
const TITLE_HEIGHT: i32 = 32;
const SCREEN_SHARE: f64 = 0.85;

struct Tile {
    address: String,
    widget: gtk4::Box,
    picture: Picture,
    placeholder: Image,
}

pub struct Switcher {
    window: ApplicationWindow,
    rows: gtk4::Box,
    tiles: RefCell<Vec<Tile>>,
    selected: Cell<Option<usize>>,
    focused: Cell<bool>,
    reveal: RefCell<Option<glib::SourceId>>,
    before_focus: Box<dyn Fn()>,
    context: Rc<Context>,
}

fn preview_width(size: (i32, i32), height: i32) -> i32 {
    let ratio = f64::from(size.0.max(1)) / f64::from(size.1.max(1));
    (f64::from(height) * ratio.clamp(NARROWEST, WIDEST)).round() as i32
}

fn split_rows(widths: &[i32], available: i32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (index, width) in widths.iter().enumerate() {
        if index > start && used + theme::SPACE_MEDIUM + width > available {
            rows.push(start..index);
            (start, used) = (index, 0);
        }
        if index > start {
            used += theme::SPACE_MEDIUM;
        }
        used += width;
    }
    if start < widths.len() {
        rows.push(start..widths.len());
    }
    rows
}

fn arrange(sizes: &[(i32, i32)], available: (i32, i32)) -> (i32, Vec<Range<usize>>) {
    let layout = |height: i32| {
        let widths: Vec<i32> = sizes
            .iter()
            .map(|size| preview_width(*size, height) + TILE_PADDING * 2)
            .collect();
        (height, split_rows(&widths, available.0))
    };
    PREVIEW_HEIGHTS
        .into_iter()
        .map(layout)
        .find(|(height, rows)| {
            let row = height + TITLE_HEIGHT + TILE_PADDING * 3 + theme::SPACE_MEDIUM;
            i32::try_from(rows.len()).is_ok_and(|rows| rows.saturating_mul(row) <= available.1)
        })
        .unwrap_or_else(|| layout(PREVIEW_HEIGHTS[PREVIEW_HEIGHTS.len() - 1]))
}

fn stepped(selected: Option<usize>, focused: bool, count: usize, forward: bool) -> usize {
    match (selected, forward) {
        (Some(index), true) => (index + 1) % count,
        (Some(index), false) => (index + count - 1) % count,
        (None, true) => usize::from(focused) % count,
        (None, false) => count - 1,
    }
}

fn matching_entry<'a>(library: &'a [LibraryEntry], class: &str) -> Option<&'a LibraryEntry> {
    let class = class.to_lowercase();
    if class.is_empty() {
        return None;
    }
    let steam = class
        .strip_prefix("steam_app_")
        .map(|id| format!("steam:{id}"));
    let short_id = |entry: &LibraryEntry| {
        let id = entry.id.to_lowercase();
        id.rsplit(':').next().unwrap_or_default().to_owned()
    };
    let tests: [&dyn Fn(&LibraryEntry) -> bool; 5] = [
        &|entry| steam.as_ref() == Some(&entry.id),
        &|entry| short_id(entry) == class,
        &|entry| entry.name.to_lowercase() == class,
        &|entry| short_id(entry).rsplit('.').next() == Some(class.as_str()),
        &|entry| {
            short_id(entry)
                .strip_prefix(&class)
                .is_some_and(|rest| rest.starts_with('-'))
        },
    ];
    tests
        .iter()
        .find_map(|test| library.iter().find(|entry| test(entry)))
}

fn icon(library: &[LibraryEntry], class: &str, size: i32) -> Image {
    if let Some(entry) = matching_entry(library, class) {
        return artwork::entry_image(entry, size);
    }
    let image = Image::new();
    image.set_pixel_size(size);
    let theme = IconTheme::for_display(&image.display());
    let lowercase = class.to_lowercase();
    match [class, lowercase.as_str()]
        .into_iter()
        .find(|name| !name.is_empty() && theme.has_icon(name))
    {
        Some(name) => image.set_icon_name(Some(name)),
        None => image.set_paintable(Glyph::App.paintable(size).as_ref()),
    }
    image
}

fn available_space() -> (i32, i32) {
    let share = |length: i32| (f64::from(length) * SCREEN_SHARE) as i32 - theme::SPACE_LARGE * 2;
    gdk::Display::default()
        .into_iter()
        .flat_map(|display| {
            display
                .monitors()
                .iter::<gdk::Monitor>()
                .filter_map(Result::ok)
                .map(|monitor| monitor.geometry())
                .collect::<Vec<_>>()
        })
        .map(|area| (share(area.width()), share(area.height())))
        .reduce(|first, second| (first.0.min(second.0), first.1.min(second.1)))
        .unwrap_or((1200, 700))
}

impl Switcher {
    pub fn new(
        application: &Application,
        context: &Rc<Context>,
        before_focus: Box<dyn Fn()>,
    ) -> Rc<Self> {
        let window = ApplicationWindow::new(application);
        window.set_title(Some("OneRice window switcher"));
        window.add_css_class("onerice");
        window.add_css_class("switcher");
        window.set_resizable(false);
        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("onerice-switcher"));
            window.set_layer(Layer::Overlay);
            window.set_keyboard_mode(KeyboardMode::None);
            window.set_exclusive_zone(-1);
        } else {
            window.set_decorated(false);
        }
        let rows = column(theme::SPACE_MEDIUM);
        rows.add_css_class("switcher-panel");
        window.set_child(Some(&rows));
        Rc::new(Self {
            window,
            rows,
            tiles: RefCell::default(),
            selected: Cell::new(None),
            focused: Cell::new(false),
            reveal: RefCell::default(),
            before_focus,
            context: context.clone(),
        })
    }

    pub fn open(self: &Rc<Self>, windows: &[OpenWindow], focused: bool) {
        self.close();
        let sizes: Vec<_> = windows.iter().map(|window| window.size).collect();
        let (height, rows) = arrange(&sizes, available_space());
        for row in rows {
            let content = line(theme::SPACE_MEDIUM);
            content.set_halign(Align::Center);
            for window in &windows[row] {
                let tile = self.tile(window, height);
                content.append(&tile.widget);
                self.tiles.borrow_mut().push(tile);
            }
            self.rows.append(&content);
        }
        self.focused.set(focused);
        let owner = Rc::downgrade(self);
        let reveal = glib::timeout_add_local_once(REVEAL_DELAY, move || {
            if let Some(switcher) = owner.upgrade() {
                switcher.reveal.take();
                switcher.window.present();
            }
        });
        self.reveal.replace(Some(reveal));
    }

    fn tile(self: &Rc<Self>, window: &OpenWindow, height: i32) -> Tile {
        let width = preview_width(window.size, height);
        let library = self.context.library.borrow().clone();
        let header = line(theme::SPACE_SMALL);
        header.set_size_request(width, TITLE_HEIGHT);
        header.append(&icon(&library, &window.class, theme::GLYPH_MEDIUM));
        let title = if window.title.trim().is_empty() {
            &window.class
        } else {
            &window.title
        };
        let title = label(title, &["small"]);
        title.set_width_chars(1);
        title.set_max_width_chars(1);
        title.set_hexpand(true);
        header.append(&title);

        let placeholder = icon(&library, &window.class, theme::HOME_ICON.min(height / 2));
        let picture = Picture::new();
        picture.set_content_fit(ContentFit::Contain);
        picture.set_can_shrink(true);
        let stage = gtk4::Overlay::new();
        stage.add_css_class("switcher-preview");
        stage.set_size_request(width, height);
        stage.set_overflow(Overflow::Hidden);
        stage.set_child(Some(&placeholder));
        stage.add_overlay(&picture);

        let widget = column(TILE_PADDING);
        widget.add_css_class("switcher-tile");
        widget.append(&header);
        widget.append(&stage);
        let click = GestureClick::new();
        let owner = Rc::downgrade(self);
        let address = window.address.clone();
        click.connect_released(move |_, _, _, _| {
            if let Some(switcher) = owner.upgrade() {
                switcher.focus(address.clone());
            }
        });
        widget.add_controller(click);
        Tile {
            address: window.address.clone(),
            widget,
            picture,
            placeholder,
        }
    }

    pub fn step(&self, step: SwitchStep) {
        let count = self.tiles.borrow().len();
        if count == 0 {
            return;
        }
        match step {
            SwitchStep::Next | SwitchStep::Previous => {
                let forward = step == SwitchStep::Next;
                let selected = stepped(self.selected.get(), self.focused.get(), count, forward);
                self.select(selected);
            }
            SwitchStep::Commit => {
                let address = self
                    .selected
                    .get()
                    .and_then(|index| Some(self.tiles.borrow().get(index)?.address.clone()));
                match address {
                    Some(address) => self.focus(address),
                    None => self.close(),
                }
            }
            SwitchStep::Cancel => self.close(),
        }
    }

    fn select(&self, selected: usize) {
        self.selected.set(Some(selected));
        for (index, tile) in self.tiles.borrow().iter().enumerate() {
            if index == selected {
                tile.widget.add_css_class("selected");
            } else {
                tile.widget.remove_css_class("selected");
            }
        }
    }

    pub fn show_preview(&self, preview: Preview) {
        let tiles = self.tiles.borrow();
        let Some(tile) = tiles.iter().find(|tile| tile.address == preview.address) else {
            return;
        };
        let (Ok(width), Ok(height)) = (i32::try_from(preview.width), i32::try_from(preview.height))
        else {
            return;
        };
        let texture = gdk::MemoryTexture::new(
            width,
            height,
            gdk::MemoryFormat::R8g8b8,
            &glib::Bytes::from_owned(preview.pixels),
            preview.width * 3,
        );
        tile.picture.set_paintable(Some(&texture));
        tile.placeholder.set_visible(false);
    }

    fn focus(&self, address: String) {
        self.close();
        (self.before_focus)();
        self.context.send(Command::FocusWindow(address));
    }

    fn close(&self) {
        if let Some(reveal) = self.reveal.take() {
            reveal.remove();
        }
        self.window.set_visible(false);
        self.selected.set(None);
        self.tiles.borrow_mut().clear();
        clear(&self.rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::library::{Icon, Kind, Source};

    fn entry(id: &str, name: &str) -> LibraryEntry {
        LibraryEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            source: Source::Desktop,
            kind: Kind::App,
            icon: Icon::Missing,
            artwork: None,
            command: Vec::new(),
            working_directory: None,
            terminal: false,
            removable: false,
        }
    }

    #[test]
    fn first_step_skips_the_focused_window() {
        assert_eq!(stepped(None, true, 3, true), 1);
        assert_eq!(stepped(None, false, 3, true), 0);
        assert_eq!(stepped(None, true, 1, true), 0);
        assert_eq!(stepped(None, true, 3, false), 2);
        assert_eq!(stepped(Some(2), true, 3, true), 0);
        assert_eq!(stepped(Some(0), true, 3, false), 2);
    }

    #[test]
    fn many_windows_wrap_and_shrink() {
        let (height, rows) = arrange(&[(1920, 1080); 3], (1500, 800));
        assert_eq!((height, rows.len()), (PREVIEW_HEIGHTS[0], 1));
        let (height, rows) = arrange(&[(1920, 1080); 24], (1500, 800));
        assert!(height < PREVIEW_HEIGHTS[0]);
        assert_eq!(rows.iter().map(ExactSizeIterator::len).sum::<usize>(), 24);
        assert!(arrange(&[], (1500, 800)).1.is_empty());
        assert_eq!(arrange(&[(100, 100)], (0, 0)).1.len(), 1);
    }

    #[test]
    fn window_classes_find_their_application() {
        let library = [
            entry("desktop:spotify-launcher", "Spotify (Launcher)"),
            entry("desktop:com.mitchellh.ghostty", "Ghostty"),
            entry("desktop:org.mozilla.firefox", "Web Browser"),
            entry("steam:440", "Team Fortress 2"),
        ];
        let found = |class| matching_entry(&library, class).map(|entry| entry.id.as_str());
        assert_eq!(found("Spotify"), Some("desktop:spotify-launcher"));
        assert_eq!(
            found("com.mitchellh.ghostty"),
            Some("desktop:com.mitchellh.ghostty")
        );
        assert_eq!(found("firefox"), Some("desktop:org.mozilla.firefox"));
        assert_eq!(found("steam_app_440"), Some("steam:440"));
        assert_eq!(found("unknown"), None);
        assert_eq!(found(""), None);
    }
}
