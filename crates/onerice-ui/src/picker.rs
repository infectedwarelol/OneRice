use crate::context::Context;
use crate::glyph::Glyph;
use crate::overlay::Placement;
use crate::terrace::{self, BUNDLED};
use crate::widgets::{
    button, clear, column, fitting_height, framed, label, line, name_control, notice, panel_header,
    scroller, small_glyph, waiting,
};
use crate::{artwork, navigation, theme};
use gtk4::glib::{self, BoxedAnyObject};
use gtk4::prelude::*;
use gtk4::{
    Align, Button, GridView, Image, Label, ListItem, SignalListItemFactory, SingleSelection, gio,
};
use onerice_core::config::{Background, parse_color};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const IMAGE_PANEL: &str = "images";
const BACKGROUND_PANEL: &str = "background";
const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg"];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Parent(PathBuf),
    Folder(PathBuf),
    Image(PathBuf),
}

impl Place {
    fn title(&self) -> String {
        match self {
            Self::Parent(_) => "Up one folder".to_owned(),
            Self::Folder(path) | Self::Image(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
        }
    }
}

fn list_places(folder: &Path) -> Result<Vec<Place>, String> {
    let mut folders = Vec::new();
    let mut images = Vec::new();
    for item in std::fs::read_dir(folder).map_err(|error| error.to_string())? {
        let Ok(item) = item else {
            continue;
        };
        let path = item.path();
        if item.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            folders.push(path);
        } else if path.extension().is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        }) {
            images.push(path);
        }
    }
    folders.sort();
    images.sort();
    Ok(folder
        .parent()
        .map(|parent| Place::Parent(parent.to_owned()))
        .into_iter()
        .chain(folders.into_iter().map(Place::Folder))
        .chain(images.into_iter().map(Place::Image))
        .collect())
}

struct ImagePicker {
    context: Rc<Context>,
    location: Label,
    status: gtk4::Box,
    store: gio::ListStore,
    grid: GridView,
    folder: RefCell<PathBuf>,
}

fn build_factory() -> SignalListItemFactory {
    let factory = SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<ListItem>() else {
            return;
        };
        let cell = column(theme::SPACE_SMALL);
        cell.add_css_class("cell");
        let image = Image::new();
        image.set_size_request(-1, theme::THUMBNAIL);
        cell.append(&image);
        let name = label("", &["small"]);
        name.set_xalign(0.5);
        cell.append(&name);
        navigation::activate_on_click(&cell, item);
        item.set_child(Some(&cell));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<ListItem>() else {
            return;
        };
        let (Some(object), Some(cell)) =
            (item.item().and_downcast::<BoxedAnyObject>(), item.child())
        else {
            return;
        };
        let place = object.borrow::<Place>();
        if let Some(image) = cell.first_child().and_downcast::<Image>() {
            let glyph = match &*place {
                Place::Parent(_) => Glyph::Up,
                Place::Folder(_) | Place::Image(_) => Glyph::Folder,
            };
            if let Place::Image(path) = &*place {
                artwork::show_file(&image, path, theme::THUMBNAIL, Glyph::Picture);
            } else {
                image.set_widget_name("");
                image.set_pixel_size(theme::GLYPH_LARGE);
                image.set_paintable(glyph.paintable(theme::GLYPH_LARGE).as_ref());
            }
        }
        if let Some(name) = cell.last_child().and_downcast::<Label>() {
            name.set_text(&place.title());
        }
        item.set_accessible_label(&place.title());
    });
    factory
}

impl ImagePicker {
    fn show_folder(self: &Rc<Self>, folder: PathBuf) {
        self.folder.replace(folder.clone());
        self.location.set_text(&folder.to_string_lossy());
        clear(&self.status);
        self.status.append(&waiting("Opening folder"));
        let picker = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let wanted = folder.clone();
            let places = gio::spawn_blocking(move || list_places(&folder))
                .await
                .unwrap_or_else(|_| Err("The folder could not be read".to_owned()));
            if let Some(picker) = picker.upgrade()
                && *picker.folder.borrow() == wanted
            {
                picker.show_places(&wanted, places);
            }
        });
    }

    fn show_places(&self, folder: &Path, places: Result<Vec<Place>, String>) {
        clear(&self.status);
        let places = places.unwrap_or_else(|reason| {
            self.status.append(&notice(Glyph::Folder, &reason));
            folder
                .parent()
                .map(|parent| Place::Parent(parent.to_owned()))
                .into_iter()
                .collect()
        });
        if self.status.first_child().is_none()
            && !places
                .iter()
                .any(|place| !matches!(place, Place::Parent(_)))
        {
            self.status
                .append(&notice(Glyph::Picture, "This folder has no images."));
        }
        let objects: Vec<BoxedAnyObject> = places.into_iter().map(BoxedAnyObject::new).collect();
        self.store.splice(0, self.store.n_items(), &objects);
        navigation::focus_item(&self.grid, 0);
    }
}

pub fn choose_image(context: &Rc<Context>, title: &str, chosen: impl Fn(PathBuf) + 'static) {
    let store = gio::ListStore::new::<BoxedAnyObject>();
    let grid = GridView::new(
        Some(SingleSelection::new(Some(store.clone()))),
        Some(build_factory()),
    );
    grid.set_max_columns(5);
    grid.set_min_columns(5);
    grid.add_css_class("entries");
    let picker = Rc::new(ImagePicker {
        context: context.clone(),
        location: label("", &["muted"]),
        status: column(0),
        store,
        grid,
        folder: RefCell::default(),
    });
    let panel = column(theme::SPACE_MEDIUM);
    panel.set_size_request(theme::REVIEW_WIDTH, -1);
    panel.append(&panel_header(title));
    panel.append(&picker.location);
    panel.append(&picker.status);
    let view = scroller(&picker.grid);
    view.set_size_request(-1, fitting_height(theme::PICKER_HEIGHT));
    panel.append(&view);
    let cancelled = Rc::downgrade(&context.overlay);
    let cancel = button("Cancel", &[], move || {
        if let Some(overlay) = cancelled.upgrade() {
            overlay.close(IMAGE_PANEL);
        }
    });
    cancel.set_halign(Align::End);
    panel.append(&cancel);

    let owner = Rc::downgrade(&picker);
    picker.grid.connect_activate(move |grid, position| {
        let place = grid
            .model()
            .and_then(|model| model.item(position))
            .and_downcast::<BoxedAnyObject>()
            .map(|object| object.borrow::<Place>().clone());
        let (Some(picker), Some(place)) = (owner.upgrade(), place) else {
            return;
        };
        match place {
            Place::Parent(path) | Place::Folder(path) => picker.show_folder(path),
            Place::Image(path) => {
                picker.context.overlay.close(IMAGE_PANEL);
                chosen(path);
            }
        }
    });
    let pictures = glib::user_special_dir(glib::UserDirectory::Pictures)
        .filter(|path| path.is_dir())
        .unwrap_or_else(glib::home_dir);
    picker.show_folder(pictures);
    context.overlay.open(IMAGE_PANEL, &panel, Placement::Center);
    let owned = RefCell::new(Some(picker));
    panel.connect_destroy(move |_| {
        owned.take();
    });
}

fn swatch(name: &str, content: &impl IsA<gtk4::Widget>, clicked: impl Fn() + 'static) -> Button {
    let choice = Button::builder().child(content).tooltip_text(name).build();
    choice.add_css_class("tile");
    choice.set_widget_name(name);
    name_control(&choice, name);
    choice.connect_clicked(move |_| clicked());
    choice
}

fn set_background(context: &Context, background: Background) {
    context.update_config(|config| config.appearance.background = background);
}

fn fill_backgrounds(choices: &gtk4::Box, context: &Rc<Context>) {
    let current = context.config.borrow().appearance.background.clone();
    choices.append(&label("Wallpapers", &["section-title"]));
    let wallpapers = line(theme::SPACE_MEDIUM);
    for (name, title) in BUNDLED {
        let (width, height) = theme::WALLPAPER_PREVIEW;
        let preview =
            crate::canvas::Canvas::new(width, height, move |snapshot, width, height, _| {
                terrace::paint_wallpaper(name, snapshot, width, height);
            });
        let frame = framed(&preview, width, height);
        let caption = line(theme::SPACE_SMALL);
        caption.add_css_class("plate");
        caption.append(&label(title, &["small"]));
        let background = Background::Bundled(name.to_owned());
        if background == current {
            caption.append(&small_glyph(Glyph::Check));
        }
        frame.append(&caption);
        let target = context.clone();
        wallpapers.append(&swatch(title, &frame, move || {
            set_background(&target, background.clone());
        }));
    }
    choices.append(&wallpapers);
    choices.append(&label("Solid colors", &["section-title"]));
    let colors = line(theme::SPACE_MEDIUM);
    for color in theme::SOLID_COLORS {
        let paint = parse_color(color).unwrap_or(theme::SURFACE_BASE);
        let sample = crate::canvas::Canvas::new(
            theme::SWATCH,
            theme::SWATCH,
            move |snapshot, width, height, _| {
                snapshot.append_color(
                    &theme::rgba(paint),
                    &gtk4::graphene::Rect::new(0.0, 0.0, width, height),
                );
            },
        );
        let frame = gtk4::Overlay::new();
        frame.add_css_class("swatch");
        frame.set_child(Some(&sample));
        let background = Background::Color(color.to_owned());
        if background == current {
            frame.add_overlay(&Glyph::Check.widget(theme::GLYPH_MEDIUM));
        }
        let target = context.clone();
        colors.append(&swatch(color, &frame, move || {
            set_background(&target, background.clone());
        }));
    }
    choices.append(&colors);
    let target = context.clone();
    let image = button("Choose an image", &[], move || {
        let owner = target.clone();
        choose_image(&target, "Background image", move |path| {
            set_background(&owner, Background::Image(path));
        });
    });
    image.set_halign(Align::Start);
    choices.append(&image);
}

pub struct BackgroundPicker {
    context: Rc<Context>,
    panel: gtk4::Box,
}

impl BackgroundPicker {
    pub fn new(context: &Rc<Context>) -> Self {
        let panel = column(theme::SPACE_MEDIUM);
        panel.append(&panel_header("Background"));
        let choices = column(theme::SPACE_MEDIUM);
        fill_backgrounds(&choices, context);
        panel.append(&choices);
        let source = Rc::downgrade(context);
        context.subscribe(move |topic| {
            if let (crate::context::Topic::Config, Some(context)) = (topic, source.upgrade()) {
                navigation::rebuild_keeping_focus(&choices, || {
                    clear(&choices);
                    fill_backgrounds(&choices, &context);
                });
            }
        });
        Self {
            context: context.clone(),
            panel,
        }
    }

    pub fn open(&self) {
        self.context
            .overlay
            .open(BACKGROUND_PANEL, &self.panel, Placement::Center);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_before_images_and_other_files_are_left_out() {
        let folder = std::env::temp_dir().join(format!("onerice-picker-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("album")).unwrap();
        for name in ["b.PNG", "a.jpg", "notes.txt", ".hidden.png"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let titles: Vec<String> = list_places(&folder)
            .unwrap()
            .iter()
            .map(Place::title)
            .collect();
        assert_eq!(titles, ["Up one folder", "album", "a.jpg", "b.PNG"]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(list_places(&folder).is_err());
    }
}
