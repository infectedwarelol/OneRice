use gtk4::{CssProvider, gdk};
use onerice_core::config::{Appearance, parse_color};

pub const SPACE_SMALL: i32 = 8;
pub const SPACE_MEDIUM: i32 = 16;
pub const SPACE_LARGE: i32 = 32;
pub const SPACE_PAGE: i32 = 56;
pub const RAIL_WIDTH: i32 = 272;
pub const PAGE_TRANSITION_MS: u32 = 220;

const DEFAULT_ACCENT: [u8; 3] = [63, 155, 70];

const STYLE: &str = r#"
window.onerice { background: @surface_base; color: @text_primary; font-family: "Noto Sans"; font-size: 18px; }
window.onerice * { border-radius: 0; box-shadow: none; text-shadow: none; }
window.onerice button { background: @surface_raised; background-image: none; border: none; color: @text_primary; outline: 3px solid transparent; outline-offset: 2px; transition: background-color 140ms ease-out, outline-color 140ms ease-out; }
window.onerice button:hover { background: @surface_hover; }
window.onerice button:focus { outline-color: @accent; }
window.onerice button:active { background: @accent; }
window.onerice button:disabled { color: @text_muted; }
.rail { background: @surface_rail; padding: 40px 16px; }
.wordmark { font-size: 30px; font-weight: 300; padding: 0 16px 32px 16px; }
window.onerice .rail button { background: transparent; padding: 14px 16px; }
window.onerice .rail button:hover { background: @surface_raised; }
window.onerice .rail button.current { background: @surface_raised; border-left: 4px solid @accent; padding-left: 12px; }
.page-title { font-size: 46px; font-weight: 300; }
.muted { color: @text_muted; }
window.reduced-motion, window.reduced-motion * { transition: none; animation: none; }
"#;

pub fn stylesheet(appearance: &Appearance) -> String {
    let [red, green, blue] = parse_color(&appearance.accent).unwrap_or(DEFAULT_ACCENT);
    format!(
        "@define-color surface_base #17191a;\n\
         @define-color surface_rail #101212;\n\
         @define-color surface_raised #292c2d;\n\
         @define-color surface_hover #373b3c;\n\
         @define-color text_primary #f0f2f0;\n\
         @define-color text_muted #a3aaa6;\n\
         @define-color accent rgb({red}, {green}, {blue});\n{STYLE}"
    )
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
        assert!(css.contains("rgb(63, 155, 70)"));
        assert!(!css.contains("red; }"));
    }
}
