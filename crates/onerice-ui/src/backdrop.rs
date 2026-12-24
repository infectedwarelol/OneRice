use crate::canvas::Canvas;
use crate::{artwork, terrace, theme};
use gtk4::prelude::*;
use gtk4::{Snapshot, gdk, graphene};
use onerice_core::config::{Background, parse_color};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
enum Paint {
    Bundled(String),
    Color(theme::Rgb),
    Image(gdk::Texture),
}

pub struct Backdrop {
    pub canvas: Canvas,
    paint: Rc<RefCell<Paint>>,
    shown: RefCell<Option<Background>>,
}

fn paint_image(snapshot: &Snapshot, texture: &gdk::Texture, width: f32, height: f32) {
    let (image_width, image_height) = (texture.width() as f32, texture.height() as f32);
    let scale = (width / image_width).max(height / image_height);
    let (scaled_width, scaled_height) = (image_width * scale, image_height * scale);
    snapshot.append_texture(
        texture,
        &graphene::Rect::new(
            (width - scaled_width) / 2.0,
            (height - scaled_height) / 2.0,
            scaled_width,
            scaled_height,
        ),
    );
    snapshot.append_color(
        &theme::image_scrim(),
        &graphene::Rect::new(0.0, 0.0, width, height),
    );
}

impl Backdrop {
    pub fn new() -> Rc<Self> {
        let paint = Rc::new(RefCell::new(Paint::Color(theme::SURFACE_BASE)));
        let source = paint.clone();
        let canvas = Canvas::new(0, 0, move |snapshot, width, height, _| {
            match &*source.borrow() {
                Paint::Bundled(name) => terrace::paint_wallpaper(name, snapshot, width, height),
                Paint::Color(color) => snapshot.append_color(
                    &theme::rgba(*color),
                    &graphene::Rect::new(0.0, 0.0, width, height),
                ),
                Paint::Image(texture) => paint_image(snapshot, texture, width, height),
            }
        });
        Rc::new(Self {
            canvas,
            paint,
            shown: RefCell::default(),
        })
    }

    fn set(&self, paint: Paint) {
        self.paint.replace(paint);
        self.canvas.queue_draw();
    }

    pub fn show(self: &Rc<Self>, background: &Background, failed: impl Fn(String) + 'static) {
        if self.shown.borrow().as_ref() == Some(background) {
            return;
        }
        self.shown.replace(Some(background.clone()));
        match background {
            Background::Bundled(name) => self.set(Paint::Bundled(name.clone())),
            Background::Color(text) => {
                let color = parse_color(text).unwrap_or(theme::SURFACE_BASE);
                self.set(Paint::Color(theme::readable_background(color)));
            }
            Background::Image(path) => {
                let (width, height) = screen_size(&self.canvas);
                let backdrop = Rc::downgrade(self);
                let wanted = background.clone();
                artwork::load(path, width, height, move |result| {
                    let Some(backdrop) = backdrop.upgrade() else {
                        return;
                    };
                    if backdrop.shown.borrow().as_ref() != Some(&wanted) {
                        return;
                    }
                    match result {
                        Ok(texture) => backdrop.set(Paint::Image(texture)),
                        Err(reason) => {
                            backdrop.set(Paint::Bundled(String::new()));
                            failed(format!("Background image: {reason}"));
                        }
                    }
                });
            }
        }
    }
}

fn screen_size(widget: &Canvas) -> (i32, i32) {
    widget
        .display()
        .monitors()
        .iter::<gdk::Monitor>()
        .filter_map(Result::ok)
        .map(|monitor| (monitor.geometry(), monitor.scale_factor()))
        .map(|(area, scale)| (area.width() * scale, area.height() * scale))
        .max()
        .unwrap_or((1920, 1080))
}
