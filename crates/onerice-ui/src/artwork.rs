use crate::glyph::Glyph;
use gtk4::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk4::prelude::*;
use gtk4::{ContentFit, IconTheme, Image, Picture, gdk, gio, glib};
use onerice_core::library::{Icon, Kind, LibraryEntry};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const CACHE_LIMIT: usize = 512;
const LARGEST_SOURCE: i32 = 16_384;

type CacheKey = (PathBuf, i32, i32);

thread_local! {
    static TEXTURES: RefCell<HashMap<CacheKey, gdk::Texture>> = RefCell::default();
}

fn covering_size(source: (i32, i32), target: (i32, i32)) -> (i32, i32) {
    let scale = (f64::from(target.0) / f64::from(source.0))
        .max(f64::from(target.1) / f64::from(source.1))
        .min(1.0);
    let scaled = |length: i32| ((f64::from(length) * scale).round() as i32).max(1);
    (scaled(source.0), scaled(source.1))
}

fn decode(path: &Path, width: i32, height: i32) -> Result<gdk::Texture, String> {
    let (_, source_width, source_height) =
        Pixbuf::file_info(path).ok_or("This file is not a supported image")?;
    if source_width > LARGEST_SOURCE || source_height > LARGEST_SOURCE {
        return Err("This image is too large".to_owned());
    }
    let vector = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    let (scaled_width, scaled_height) = if source_width < 1 || source_height < 1 || vector {
        (width, height)
    } else {
        covering_size((source_width, source_height), (width, height))
    };
    let pixbuf = Pixbuf::from_file_at_scale(path, scaled_width, scaled_height, true)
        .map_err(|error| error.message().to_owned())?;
    let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
    if pixbuf.colorspace() != Colorspace::Rgb || pixbuf.bits_per_sample() != 8 {
        return Err("This image format is not supported".to_owned());
    }
    let format = if pixbuf.has_alpha() {
        gdk::MemoryFormat::R8g8b8a8
    } else {
        gdk::MemoryFormat::R8g8b8
    };
    let stride = usize::try_from(pixbuf.rowstride()).map_err(|error| error.to_string())?;
    Ok(gdk::MemoryTexture::new(
        pixbuf.width(),
        pixbuf.height(),
        format,
        &pixbuf.read_pixel_bytes(),
        stride,
    )
    .upcast())
}

pub fn load(
    path: &Path,
    width: i32,
    height: i32,
    finished: impl FnOnce(Result<gdk::Texture, String>) + 'static,
) {
    let key = (path.to_owned(), width, height);
    if let Some(texture) = TEXTURES.with_borrow(|textures| textures.get(&key).cloned()) {
        finished(Ok(texture));
        return;
    }
    glib::spawn_future_local(async move {
        let source = key.0.clone();
        let result = gio::spawn_blocking(move || decode(&source, width, height))
            .await
            .unwrap_or_else(|_| Err("The image could not be decoded".to_owned()));
        if let Ok(texture) = &result {
            TEXTURES.with_borrow_mut(|textures| {
                if textures.len() >= CACHE_LIMIT {
                    textures.clear();
                }
                textures.insert(key, texture.clone());
            });
        }
        finished(result);
    });
}

pub fn show_file(image: &Image, path: &Path, size: i32, fallback: Glyph) {
    let wanted = path.to_string_lossy().into_owned();
    image.set_widget_name(&wanted);
    image.set_pixel_size(size);
    image.set_paintable(fallback.paintable(size).as_ref());
    let image = image.downgrade();
    load(path, size * 2, size * 2, move |result| {
        if let Some(image) = image.upgrade()
            && image.widget_name() == wanted
            && let Ok(texture) = result
        {
            image.set_paintable(Some(&texture));
        }
    });
}

pub fn show_entry(image: &Image, entry: &LibraryEntry, size: i32) {
    let fallback = match entry.kind {
        Kind::Game => Glyph::Game,
        Kind::App => Glyph::App,
    };
    image.set_pixel_size(size);
    match &entry.icon {
        Icon::File(path) => show_file(image, path, size, fallback),
        Icon::Named(name) if IconTheme::for_display(&image.display()).has_icon(name) => {
            image.set_widget_name("");
            image.set_icon_name(Some(name));
        }
        Icon::Named(_) | Icon::Missing => {
            image.set_widget_name("");
            image.set_paintable(fallback.paintable(size).as_ref());
        }
    }
}

pub fn entry_image(entry: &LibraryEntry, size: i32) -> Image {
    let image = Image::new();
    show_entry(&image, entry, size);
    image
}

pub fn cover(path: &Path, size: (i32, i32)) -> Picture {
    let picture = Picture::new();
    picture.set_content_fit(ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_can_target(false);
    let target = picture.downgrade();
    load(path, size.0, size.1, move |result| {
        if let (Some(picture), Ok(texture)) = (target.upgrade(), result) {
            picture.set_paintable(Some(&texture));
        }
    });
    picture
}

pub fn avatar(path: Option<&Path>, size: i32) -> gtk4::Widget {
    let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    frame.add_css_class("avatar");
    frame.set_size_request(size, size);
    frame.set_halign(gtk4::Align::Start);
    frame.set_valign(gtk4::Align::Center);
    frame.set_overflow(gtk4::Overflow::Hidden);
    frame.set_hexpand(false);
    frame.set_vexpand(false);
    match path {
        Some(path) => {
            let picture = cover(path, (size * 2, size * 2));
            picture.set_size_request(size, size);
            frame.append(&picture);
        }
        None => {
            let glyph = Glyph::Profile.widget(size / 2);
            glyph.set_hexpand(true);
            glyph.set_vexpand(true);
            frame.append(&glyph);
        }
    }
    frame.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_cover_their_target_without_growing() {
        assert_eq!(covering_size((4000, 2000), (400, 400)), (800, 400));
        assert_eq!(covering_size((100, 50), (400, 400)), (100, 50));
        assert_eq!(covering_size((10_000, 1), (10, 10)), (10_000, 1));
    }

    #[test]
    fn small_images_decode_to_their_own_size() {
        let path = std::env::temp_dir().join(format!("onerice-image-{}.png", std::process::id()));
        let pixbuf = Pixbuf::new(Colorspace::Rgb, true, 8, 6, 4).unwrap();
        pixbuf.fill(0x3f9b_46ff);
        pixbuf.savev(&path, "png", &[]).unwrap();
        let texture = decode(&path, 100, 100);
        std::fs::remove_file(&path).unwrap();
        let texture = texture.unwrap();
        assert_eq!((texture.width(), texture.height()), (6, 4));
    }

    #[test]
    fn files_that_are_not_images_are_rejected() {
        assert!(decode(Path::new("/proc/self/cmdline"), 10, 10).is_err());
    }
}
