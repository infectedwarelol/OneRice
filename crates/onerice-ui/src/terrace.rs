use crate::canvas::Canvas;
use crate::theme::{self, Rgb};
use gtk4::prelude::*;
use gtk4::{Snapshot, gdk, graphene, gsk};
use std::f32::consts::TAU;

pub const BUNDLED: [(&str, &str); 4] = [
    ("terrace", "Terrace"),
    ("paddies", "Paddies"),
    ("ridge", "Ridge"),
    ("grain", "Grain"),
];

fn fill_rect(snapshot: &Snapshot, x: f32, y: f32, width: f32, height: f32, color: Rgb) {
    snapshot.append_color(
        &theme::rgba(color),
        &graphene::Rect::new(x, y, width, height),
    );
}

fn stepped_heights(columns: usize, step: f32, height_at: impl Fn(f32) -> f32) -> Vec<f32> {
    (0..columns)
        .map(|column| {
            let position = (column as f32 + 0.5) / columns as f32;
            (height_at(position) / step).round() * step
        })
        .collect()
}

fn fill_steps(snapshot: &Snapshot, width: f32, height: f32, tops: &[f32], color: &gdk::RGBA) {
    let run = width / tops.len() as f32;
    let builder = gsk::PathBuilder::new();
    builder.move_to(0.0, height);
    for (index, top) in tops.iter().enumerate() {
        builder.line_to(index as f32 * run, *top);
        builder.line_to((index + 1) as f32 * run, *top);
    }
    builder.line_to(width, height);
    builder.close();
    snapshot.append_fill(&builder.to_path(), gsk::FillRule::Winding, color);
}

fn paint_terrace(snapshot: &Snapshot, width: f32, height: f32) {
    let colors = theme::WALLPAPER_COLORS;
    fill_rect(snapshot, 0.0, 0.0, width, height, colors[0]);
    let step = height / 54.0;
    for (layer, color) in colors.iter().enumerate().skip(1) {
        let depth = layer as f32;
        let tops = stepped_heights(48, step, |position| {
            let swell = (position * TAU * (0.55 + depth * 0.07) + depth * 0.9).sin();
            let slope = (1.0 - position) * 0.16;
            height * (0.18 + depth * 0.13 + slope + swell * 0.06)
        });
        let edge: Vec<f32> = tops.iter().map(|top| top - height / 270.0).collect();
        let highlight = theme::mix(*color, theme::WALLPAPER_COLORS[5], 0.55);
        fill_steps(snapshot, width, height, &edge, &theme::rgba(highlight));
        fill_steps(snapshot, width, height, &tops, &theme::rgba(*color));
    }
}

fn paint_paddies(snapshot: &Snapshot, width: f32, height: f32) {
    let colors = theme::WALLPAPER_COLORS;
    fill_rect(snapshot, 0.0, 0.0, width, height, colors[1]);
    let cell = height / 6.0;
    let gap = height / 180.0;
    let columns = (width / cell).ceil() as usize + 1;
    for row in 0..6 {
        let mut column = 0;
        while column < columns {
            let seed = row * 7 + column * 3;
            let span = 1 + seed % 3;
            let drop = ((column + row) % 2) as f32 * cell / 4.0;
            let nested = 2 + seed % 3;
            for ring in 0..nested {
                let inset = gap + ring as f32 * cell / 9.0;
                let field_width = span as f32 * cell - inset * 2.0;
                let field_height = cell - inset * 2.0;
                fill_rect(
                    snapshot,
                    column as f32 * cell + inset,
                    row as f32 * cell + inset - drop,
                    field_width,
                    field_height,
                    colors[(ring + seed) % 4 + 1],
                );
            }
            column += span;
        }
    }
}

fn paint_ridge(snapshot: &Snapshot, width: f32, height: f32) {
    let colors = theme::WALLPAPER_COLORS;
    fill_rect(snapshot, 0.0, 0.0, width, height, colors[0]);
    for (layer, color) in colors.iter().enumerate().skip(1) {
        let offset = layer as f32 * 0.16;
        let tops = stepped_heights(20, height / 24.0, |position| {
            height * (1.14 + offset - position * 1.15 - (position * TAU).sin() * 0.05)
        });
        fill_steps(snapshot, width, height, &tops, &theme::rgba(*color));
    }
}

fn paint_grain(snapshot: &Snapshot, width: f32, height: f32) {
    let colors = theme::WALLPAPER_COLORS;
    fill_rect(snapshot, 0.0, 0.0, width, height, colors[1]);
    let cell = height / 27.0;
    let columns = (width / cell).ceil() as usize;
    for row in 0..27 {
        for column in 0..columns {
            let wave = (column as f32 * 0.21 + row as f32 * 0.34).sin()
                + (column as f32 * 0.09 - row as f32 * 0.27).cos();
            let level = ((wave + 2.0) * 1.2) as usize;
            if level == 0 {
                continue;
            }
            let extent = cell * (0.2 + level as f32 * 0.12);
            fill_rect(
                snapshot,
                column as f32 * cell + (cell - extent) / 2.0,
                row as f32 * cell + (cell - extent) / 2.0,
                extent,
                extent,
                colors[(level + 1).min(5)],
            );
        }
    }
}

pub fn paint_wallpaper(name: &str, snapshot: &Snapshot, width: f32, height: f32) {
    match name {
        "paddies" => paint_paddies(snapshot, width, height),
        "ridge" => paint_ridge(snapshot, width, height),
        "grain" => paint_grain(snapshot, width, height),
        _ => paint_terrace(snapshot, width, height),
    }
}

fn seed_of(text: &str) -> usize {
    text.bytes().fold(7_usize, |seed, byte| {
        seed.wrapping_mul(31).wrapping_add(usize::from(byte))
    })
}

pub fn tile_art(id: &str, hero: bool) -> Canvas {
    let strength = if hero { 0.26 } else { 0.06 };
    let seed = seed_of(id);
    let tone = theme::TILE_TONES[seed % theme::TILE_TONES.len()];
    let art = Canvas::new(0, 0, move |snapshot, width, height, line| {
        fill_rect(snapshot, 0.0, 0.0, width, height, tone);
        let run = height / 8.0;
        let columns = (width / run).ceil().max(4.0) as usize;
        for layer in 0..3 {
            let depth = layer as f32;
            let phase = (seed % 9) as f32 * 0.6;
            let tops = stepped_heights(columns, run, |position| {
                let swell = (position * TAU * 0.7 + phase + depth * 0.5).sin();
                height * (0.86 - position * 0.62 + depth * 0.24 + swell * 0.07)
            });
            let color = line.with_alpha(strength + depth * 0.05);
            fill_steps(snapshot, width, height, &tops, &color);
        }
    });
    art.add_css_class("tile-art");
    art
}

pub fn mark(size: i32) -> Canvas {
    let canvas = Canvas::new(size, size, |snapshot, width, height, color| {
        let unit = (width / 7.0).floor().max(1.0);
        let base = height - unit;
        for (level, start) in [0.0, 2.0, 4.0].into_iter().enumerate() {
            let y = base - level as f32 * unit * 2.0;
            snapshot.append_color(
                &color.with_alpha(0.45 + level as f32 * 0.27),
                &graphene::Rect::new(start * unit, y, unit * 7.0 - start * unit, unit),
            );
            snapshot.append_color(
                &color.with_alpha(0.45 + level as f32 * 0.27),
                &graphene::Rect::new(start * unit, y - unit, unit, unit),
            );
        }
    });
    canvas.add_css_class("wordmark-mark");
    canvas.set_valign(gtk4::Align::Center);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use onerice_core::config::{Appearance, Background};

    #[test]
    fn default_background_is_bundled() {
        let Background::Bundled(name) = Appearance::default().background else {
            panic!("default background must be bundled");
        };
        assert!(BUNDLED.iter().any(|(bundled, _)| *bundled == name));
    }

    #[test]
    fn heights_snap_to_steps() {
        let heights = stepped_heights(12, 10.0, |position| position * 93.0);
        assert_eq!(heights.len(), 12);
        assert!(heights.iter().all(|height| height % 10.0 == 0.0));
    }
}
