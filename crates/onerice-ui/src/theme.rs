use gtk4::{CssProvider, gdk};
use onerice_core::config::{Appearance, parse_color};

pub type Rgb = [u8; 3];

pub const SPACE_TINY: i32 = 4;
pub const SPACE_SMALL: i32 = 8;
pub const SPACE_MEDIUM: i32 = 16;
pub const SPACE_LARGE: i32 = 32;
pub const SPACE_PAGE: i32 = 56;
pub const RAIL_WIDTH: i32 = 288;
pub const PAGE_TRANSITION_MS: u32 = 220;

pub const HOME_COLUMNS: i32 = 6;
pub const HOME_ROW_HEIGHT: i32 = 188;
pub const HOME_ICON: i32 = 64;
pub const HERO_ICON: i32 = 128;
pub const HERO_ARTWORK: (i32, i32) = (960, 540);
pub const RECENT_SLOTS: usize = 8;
pub const RECENT_HEIGHT: i32 = 132;
pub const RECENT_ICON: i32 = 48;
pub const LIBRARY_TILE_WIDTH: i32 = 180;
pub const LIBRARY_TILE_HEIGHT: i32 = 172;
pub const LIBRARY_ICON: i32 = 72;
pub const ROW_ICON: i32 = 32;
pub const GLYPH_SMALL: i32 = 18;
pub const GLYPH_MEDIUM: i32 = 24;
pub const GLYPH_LARGE: i32 = 40;
pub const AVATAR_LARGE: i32 = 168;
pub const AVATAR_SMALL: i32 = 40;
pub const THUMBNAIL: i32 = 128;
pub const SIDE_PANEL_WIDTH: i32 = 480;
pub const DIALOG_WIDTH: i32 = 560;
pub const MENU_WIDTH: i32 = 280;
pub const MENU_ROW_HEIGHT: i32 = 50;
pub const SEARCH_WIDTH: i32 = 860;
pub const REVIEW_WIDTH: i32 = 1120;
pub const REVIEW_HEIGHT: i32 = 620;
pub const DIALOG_CHROME: i32 = 340;
pub const PICKER_HEIGHT: i32 = 560;
pub const STORE_DETAIL_WIDTH: i32 = 520;
pub const FIELD_WIDTH: i32 = 520;
pub const TOAST_WIDTH: i32 = 420;
pub const KEY_WIDTH: i32 = 76;
pub const KEY_HEIGHT: i32 = 56;
pub const SWATCH: i32 = 64;
pub const WALLPAPER_PREVIEW: (i32, i32) = (232, 130);

pub const TOAST_DEFAULT_MS: u32 = 6000;
pub const SEARCH_DELAY_MS: u64 = 300;

pub const SURFACE_BASE: Rgb = [0x17, 0x19, 0x1a];
pub const SURFACE_RAIL: Rgb = [0x10, 0x12, 0x12];
pub const SURFACE_RAISED: Rgb = [0x29, 0x2c, 0x2d];
pub const SURFACE_HOVER: Rgb = [0x37, 0x3b, 0x3c];
pub const TEXT_PRIMARY: Rgb = [0xf0, 0xf2, 0xf0];
pub const TEXT_MUTED: Rgb = [0xb4, 0xbb, 0xb7];
pub const DANGER: Rgb = [0xff, 0x9a, 0x8c];
pub const TILE_TONES: [Rgb; 5] = [
    [0x2b, 0x36, 0x30],
    [0x2c, 0x33, 0x38],
    [0x36, 0x33, 0x2c],
    [0x30, 0x30, 0x38],
    [0x2c, 0x37, 0x37],
];
pub const WALLPAPER_COLORS: [Rgb; 6] = [
    [0x14, 0x17, 0x17],
    [0x18, 0x1d, 0x1b],
    [0x1c, 0x23, 0x1f],
    [0x20, 0x2a, 0x24],
    [0x24, 0x31, 0x29],
    [0x2c, 0x3b, 0x32],
];
pub const SOLID_COLORS: [&str; 8] = [
    "#17191a", "#1d2320", "#1b2226", "#26211c", "#231f28", "#14282a", "#2a1f1f", "#2d3030",
];

const DEFAULT_ACCENT: Rgb = [63, 155, 70];
const WHITE: Rgb = [255; 3];
const BLACK: Rgb = [0; 3];

const STYLE: &str = r#"
window.onerice { color: @text_primary; font-family: "Noto Sans", sans-serif; font-size: 18px; }
window.dashboard { background: @surface_base; }
window.panels, window.toasts, window.switcher { background: transparent; }
window.onerice * { border-radius: 0; box-shadow: none; text-shadow: none; -gtk-icon-shadow: none; }
window.onerice button { background: @surface_raised; background-image: none; border: none; color: @text_primary; padding: 12px 18px; min-height: 24px; font-weight: 400; outline: 3px solid transparent; outline-offset: 2px; transition: background-color 140ms ease-out, outline-color 140ms ease-out; }
window.onerice button:hover { background: @surface_hover; }
window.onerice button:focus { outline-color: @accent_focus; }
window.onerice button:active { background: @accent; color: @accent_text; }
window.onerice button:disabled { color: @text_muted; background: @surface_rail; }
window.onerice button.key { padding: 4px; }
.keyboard-preview { background: @surface_rail; font-size: 22px; padding: 12px 16px; min-height: 28px; }
window.onerice button.primary { background: @accent; color: @accent_text; }
window.onerice button.primary:hover { background: @accent_hover; color: @accent_text; }
window.onerice button.primary:disabled { background: @surface_rail; color: @text_muted; }
window.onerice button.danger { color: @danger; }
window.onerice button.chip.selected { background: @text_primary; color: @surface_base; }
window.onerice button.row { padding: 10px 14px; outline-offset: -3px; }
window.onerice button.plain { background: transparent; }
window.onerice button.plain:hover { background: @surface_hover; }
.rail { background: @surface_rail; padding: 36px 16px 24px 16px; }
.wordmark { font-size: 30px; font-weight: 300; }
.wordmark-mark { color: @accent_focus; }
window.onerice .rail button { background: transparent; padding: 12px 16px; outline-offset: -3px; border-left: 4px solid transparent; }
window.onerice .rail button:hover { background: @surface_raised; }
window.onerice .rail button.current { background: @surface_raised; border-left-color: @accent; }
.page-title { font-size: 46px; font-weight: 300; }
.clock { font-size: 28px; font-weight: 300; }
.section-title { font-size: 24px; font-weight: 300; }
.panel-title { font-size: 34px; font-weight: 300; }
.body { font-size: 18px; }
.muted { color: @text_muted; }
.small { font-size: 15px; }
.danger-text { color: @danger; }
.key { background: @surface_raised; color: @text_primary; font-size: 14px; padding: 2px 8px; }
.hint { background: alpha(@surface_rail, 0.88); padding: 8px 12px; }
.notice { background: @surface_raised; padding: 20px 24px; }
window.onerice button.tile { padding: 0; outline-offset: 3px; background: @surface_raised; }
window.onerice button.tile.moving { outline: 5px dashed @text_primary; }
.tile .plate { background: alpha(@surface_rail, 0.86); padding: 10px 14px; }
.tile.hero .plate { padding: 18px 22px; }
.tile.hero .tile-name { font-size: 32px; font-weight: 300; }
.tile-art { color: @tile_line; }
.tile.hero .tile-art { color: @accent; }
.swatch { border: 2px solid @surface_hover; }
.avatar { background: @surface_raised; color: @text_muted; }
gridview.entries { background: transparent; padding-right: 12px; color: @text_primary; }
gridview.entries > child { background: transparent; color: @text_primary; padding: 7px; border: none; outline: 3px solid transparent; outline-offset: -5px; transition: outline-color 140ms ease-out; }
gridview.entries > child:hover, gridview.entries > child:selected { background: transparent; color: @text_primary; }
gridview.entries > child:focus, gridview.entries > child:focus-within { outline-color: @accent_focus; }
.cell { background: @surface_raised; padding: 14px; }
gridview.entries > child:hover .cell { background: @surface_hover; }
gridview.lines > child { padding: 3px 4px; outline-offset: -3px; }
gridview.lines .cell { padding: 12px 16px; }
.detail { background: @surface_rail; padding: 28px; }
.scrim { background: alpha(#000000, 0.55); animation: appear 180ms ease-out; }
.panel { background: @surface_base; padding: 32px; }
.panel.side { border-left: 4px solid @accent_focus; animation: enter-right 200ms cubic-bezier(0.2, 0.7, 0.2, 1); }
.panel.center { border-top: 4px solid @accent_focus; animation: enter-up 200ms cubic-bezier(0.2, 0.7, 0.2, 1); }
.panel.menu { padding: 8px; background: @surface_raised; border-top: 4px solid @accent; animation: appear 140ms ease-out; }
.switcher-panel { background: alpha(@surface_base, 0.96); border-top: 4px solid @accent_focus; padding: 32px; animation: appear 120ms ease-out; }
.switcher-tile { background: @surface_raised; padding: 12px; outline: 4px solid transparent; outline-offset: 2px; transition: background-color 100ms ease-out, outline-color 100ms ease-out; }
.switcher-tile:hover { background: @surface_hover; }
.switcher-tile.selected { background: @accent; color: @accent_text; outline-color: @text_primary; }
.switcher-preview { background: @surface_rail; color: @text_muted; }
.toast { background: @surface_raised; border-left: 4px solid @accent; padding: 18px 20px; animation: enter-right 200ms cubic-bezier(0.2, 0.7, 0.2, 1); }
.toast.critical { border-left-color: @danger; }
window.onerice .toast button { background: @surface_hover; padding: 8px 14px; }
.card { background: @surface_raised; padding: 16px 18px; }
window.onerice .card button { background: @surface_hover; padding: 8px 14px; }
window.onerice entry, window.onerice passwordentry { background: @surface_rail; color: @text_primary; caret-color: @text_primary; border: none; padding: 12px 14px; min-height: 26px; outline: 3px solid @surface_hover; outline-offset: -3px; transition: outline-color 140ms ease-out; }
window.onerice entry:focus-within, window.onerice passwordentry:focus-within { outline-color: @accent_focus; }
window.onerice entry placeholder { color: @text_muted; }
window.onerice entry selection { background: @accent; color: @accent_text; }
window.onerice scale { padding: 10px 4px; outline: 3px solid transparent; transition: outline-color 140ms ease-out; }
window.onerice scale:focus { outline-color: @accent_focus; }
window.onerice scale trough { background: @surface_hover; min-height: 8px; border: none; outline: none; }
window.onerice scale highlight { background: @accent_focus; min-height: 8px; margin: 0; border: none; }
window.onerice scale slider { background: @text_primary; min-width: 12px; min-height: 26px; margin: -9px 0; border: none; }
window.onerice scrollbar { background: transparent; border: none; }
window.onerice scrollbar slider { background: @text_muted; min-width: 6px; min-height: 40px; margin: 0; border: none; }
window.onerice undershoot, window.onerice overshoot { background: none; }
scrolledwindow.script { background: @surface_rail; outline: 3px solid transparent; outline-offset: -3px; }
scrolledwindow.script:focus { outline-color: @accent_focus; }
.script-text { font-family: "Noto Sans Mono", monospace; font-size: 15px; padding: 18px; }
.activity > * { background: @accent_focus; animation: step 900ms ease-in-out infinite; }
.activity > .second { animation-delay: 150ms; }
.activity > .third { animation-delay: 300ms; }
@keyframes step { 0% { opacity: 0.25; } 40% { opacity: 1; } 80% { opacity: 0.25; } 100% { opacity: 0.25; } }
@keyframes appear { from { opacity: 0; } to { opacity: 1; } }
@keyframes enter-right { from { opacity: 0; transform: translateX(48px); } to { opacity: 1; transform: none; } }
@keyframes enter-up { from { opacity: 0; transform: translateY(24px); } to { opacity: 1; transform: none; } }
"#;

pub fn mix(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    std::array::from_fn(|channel| {
        let start = f32::from(from[channel]);
        let end = f32::from(to[channel]);
        (start + (end - start) * amount.clamp(0.0, 1.0)).round() as u8
    })
}

pub fn rgba(color: Rgb) -> gdk::RGBA {
    let [red, green, blue] = color.map(|channel| f32::from(channel) / 255.0);
    gdk::RGBA::new(red, green, blue, 1.0)
}

fn luminance(color: Rgb) -> f32 {
    let [red, green, blue] = color.map(|channel| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

pub fn contrast(first: Rgb, second: Rgb) -> f32 {
    let (first, second) = (luminance(first), luminance(second));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

fn mix_until(color: Rgb, target: Rgb, accepted: impl Fn(Rgb) -> bool) -> Rgb {
    (0..=20)
        .map(|step| mix(color, target, step as f32 / 20.0))
        .find(|candidate| accepted(*candidate))
        .unwrap_or(target)
}

pub fn readable_background(color: Rgb) -> Rgb {
    mix_until(color, BLACK, |candidate| {
        contrast(candidate, TEXT_MUTED) >= 4.5
    })
}

pub fn image_scrim() -> gdk::RGBA {
    gdk::RGBA::new(0.05, 0.06, 0.06, 0.8)
}

pub fn accent(appearance: &Appearance) -> Rgb {
    parse_color(&appearance.accent).unwrap_or(DEFAULT_ACCENT)
}

fn focus_color(accent: Rgb) -> Rgb {
    mix_until(accent, WHITE, |candidate| {
        contrast(candidate, SURFACE_RAISED) >= 4.5
    })
}

fn text_on(background: Rgb) -> Rgb {
    if contrast(background, WHITE) >= contrast(background, SURFACE_RAIL) {
        WHITE
    } else {
        SURFACE_RAIL
    }
}

pub fn stylesheet(appearance: &Appearance) -> String {
    let accent = accent(appearance);
    let accent_text = text_on(accent);
    let hover_target = if accent_text == WHITE { BLACK } else { WHITE };
    let definitions = [
        ("surface_base", SURFACE_BASE),
        ("surface_rail", SURFACE_RAIL),
        ("surface_raised", SURFACE_RAISED),
        ("surface_hover", SURFACE_HOVER),
        ("text_primary", TEXT_PRIMARY),
        ("text_muted", TEXT_MUTED),
        ("danger", DANGER),
        ("tile_line", TEXT_MUTED),
        ("accent", accent),
        ("accent_text", accent_text),
        ("accent_hover", mix(accent, hover_target, 0.15)),
        ("accent_focus", focus_color(accent)),
    ];
    let mut css = String::with_capacity(STYLE.len() + 640);
    for (name, [red, green, blue]) in definitions {
        css.push_str(&format!(
            "@define-color {name} rgb({red}, {green}, {blue});\n"
        ));
    }
    css.push_str(STYLE);
    css
}

pub struct Theme {
    provider: CssProvider,
}

impl Theme {
    pub fn install(display: &gdk::Display, appearance: &Appearance) -> Self {
        let provider = CssProvider::new();
        gtk4::style_context_add_provider_for_display(
            display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
        let theme = Self { provider };
        theme.apply(appearance);
        theme
    }

    pub fn apply(&self, appearance: &Appearance) {
        self.provider.load_from_string(&stylesheet(appearance));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_accent_falls_back() {
        let appearance = Appearance {
            accent: "red; }".to_owned(),
            ..Appearance::default()
        };
        let css = stylesheet(&appearance);
        assert!(css.contains("accent rgb(63, 155, 70)"));
        assert!(!css.contains("red; }"));
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        for surface in [SURFACE_BASE, SURFACE_RAIL, SURFACE_RAISED, SURFACE_HOVER]
            .into_iter()
            .chain(TILE_TONES)
            .chain(WALLPAPER_COLORS)
        {
            assert!(contrast(TEXT_PRIMARY, surface) >= 7.0, "{surface:?}");
            assert!(contrast(TEXT_MUTED, surface) >= 4.5, "{surface:?}");
        }
        assert!(contrast(DANGER, SURFACE_RAISED) >= 4.5);
    }

    #[test]
    fn any_accent_keeps_focus_and_labels_visible() {
        for accent in [DEFAULT_ACCENT, WHITE, BLACK, [255, 240, 0], [20, 20, 160]] {
            assert!(contrast(focus_color(accent), SURFACE_RAISED) >= 4.5);
            assert!(contrast(text_on(accent), accent) >= 4.5, "{accent:?}");
        }
    }

    #[test]
    fn bright_backgrounds_are_darkened() {
        assert_eq!(readable_background(SURFACE_BASE), SURFACE_BASE);
        assert!(contrast(readable_background(WHITE), TEXT_MUTED) >= 4.5);
        let image_white = mix(WHITE, [13, 15, 15], 0.8);
        assert!(contrast(image_white, TEXT_MUTED) >= 4.5);
    }
}
