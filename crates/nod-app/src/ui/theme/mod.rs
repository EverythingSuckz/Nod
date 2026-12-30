pub mod frame;

use super::winui;
use gpui_kit::{div, hsla, prelude::*, px, App, Div, Rgba, WindowAppearance};
use gpui_kit_winui::tokens::keys;
use gpui_kit_winui::{ActiveWinUiTheme as _, ThemeVariant, WinUiTheme};
use nod_core::settings::Settings;

pub const BODY_FONT: &str = "Segoe UI Variable Text";
pub const DISPLAY_FONT: &str = "Segoe UI Variable Display";
pub const BAR_HEIGHT: f32 = 32.;
// Hues away from the green and red of added and removed lines.
const TINTS: [f32; 6] = [210., 185., 245., 280., 325., 35.];

#[derive(Clone, Copy)]
pub struct Tone {
    pub fg: Rgba,
    pub bg: Rgba,
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub contrast: bool,
    pub background: Rgba,
    pub layer: Rgba,
    pub layer_stroke: Rgba,
    pub card: Rgba,
    pub card_stroke: Rgba,
    pub control: Rgba,
    pub control_hover: Rgba,
    pub control_stroke: Rgba,
    pub subtle_hover: Rgba,
    pub divider: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub success: Tone,
    pub caution: Tone,
    pub critical: Tone,
}

impl Theme {
    pub fn for_config(config: &Settings, appearance: WindowAppearance) -> Self {
        Self::of(&winui::look(config.dark_mode, appearance))
    }

    // What `winui::dress` has set.
    pub fn current(cx: &App) -> Self {
        Self::of(cx.winui())
    }

    fn of(look: &WinUiTheme) -> Self {
        let colour = |key: &str| Rgba::from(look.color(key));
        let tone = |fg: &str, bg: &str| Tone { fg: colour(fg), bg: colour(bg) };
        Self {
            dark: look.is_dark(),
            contrast: look.variant == ThemeVariant::HighContrast,
            background: colour(keys::SOLID_BACKGROUND_FILL_COLOR_BASE),
            layer: colour(keys::LAYER_FILL_COLOR_DEFAULT),
            layer_stroke: colour(keys::CARD_STROKE_COLOR_DEFAULT),
            card: colour(keys::CARD_BACKGROUND_FILL_COLOR_DEFAULT),
            card_stroke: colour(keys::CARD_STROKE_COLOR_DEFAULT),
            control: colour(keys::CONTROL_FILL_COLOR_DEFAULT),
            control_hover: colour(keys::CONTROL_FILL_COLOR_SECONDARY),
            control_stroke: colour(keys::CONTROL_STROKE_COLOR_DEFAULT),
            subtle_hover: colour(keys::SUBTLE_FILL_COLOR_SECONDARY),
            divider: colour(keys::DIVIDER_STROKE_COLOR_DEFAULT),
            text: colour(keys::TEXT_FILL_COLOR_PRIMARY),
            text_secondary: colour(keys::TEXT_FILL_COLOR_SECONDARY),
            accent: colour(keys::ACCENT_FILL_COLOR_DEFAULT_BRUSH),
            on_accent: colour(keys::TEXT_ON_ACCENT_FILL_COLOR_PRIMARY),
            success: tone(keys::SYSTEM_FILL_COLOR_SUCCESS, keys::SYSTEM_FILL_COLOR_SUCCESS_BACKGROUND),
            caution: tone(keys::SYSTEM_FILL_COLOR_CAUTION, keys::SYSTEM_FILL_COLOR_CAUTION_BACKGROUND),
            critical: tone(keys::SYSTEM_FILL_COLOR_CRITICAL, keys::SYSTEM_FILL_COLOR_CRITICAL_BACKGROUND),
        }
    }

    pub fn window(&self) -> Div {
        div().bg(self.background).text_color(self.text).font_family(BODY_FONT).text_size(px(14.)).line_height(px(20.))
    }

    // A colour of its own for each kind of file, always the same one.
    pub fn tint(&self, kind: &str) -> Tone {
        if self.contrast || kind.is_empty() {
            return Tone { fg: self.text_secondary, bg: self.divider };
        }
        let pick =
            kind.bytes().fold(0, |sum: usize, byte| sum.wrapping_mul(31).wrapping_add(byte as usize)) % TINTS.len();
        let hue = TINTS[pick] / 360.;
        let ink = hsla(hue, 0.7, if self.dark { 0.78 } else { 0.27 }, 1.);
        Tone { fg: ink.into(), bg: hsla(hue, 0.7, 0.5, if self.dark { 0.22 } else { 0.14 }).into() }
    }

    pub fn panel(&self) -> Div {
        div().rounded(px(4.)).bg(self.card).border_1().border_color(self.card_stroke)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{rgb, rgba};
    use nod_core::settings::DarkMode;

    fn over(top: Rgba, under: [f32; 3]) -> [f32; 3] {
        let mix = |t: f32, u: f32| t * top.a + u * (1. - top.a);
        [mix(top.r, under[0]), mix(top.g, under[1]), mix(top.b, under[2])]
    }

    fn luminance(colour: [f32; 3]) -> f32 {
        let linear = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(colour[0]) + 0.7152 * linear(colour[1]) + 0.0722 * linear(colour[2])
    }

    fn contrast(fg: Rgba, bg: Rgba) -> f32 {
        let base = if luminance([bg.r, bg.g, bg.b]) < 0.5 { [0.; 3] } else { [1.; 3] };
        let ground = over(bg, base);
        let (a, b) = (luminance(over(fg, ground)), luminance(ground));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn theme(dark_mode: DarkMode) -> Theme {
        Theme::for_config(&Settings { dark_mode, ..Settings::default() }, WindowAppearance::Light)
    }

    #[test]
    fn text_is_readable_in_both_modes() {
        for dark_mode in [DarkMode::Off, DarkMode::On] {
            let t = theme(dark_mode);
            assert!(contrast(t.text, t.background) >= 4.5, "{dark_mode:?} text");
            assert!(contrast(t.text_secondary, t.background) >= 4.5, "{dark_mode:?} secondary");
        }
    }

    #[test]
    fn every_kind_of_file_is_readable_on_its_colour() {
        for dark_mode in [DarkMode::Off, DarkMode::On] {
            let t = theme(dark_mode);
            for kind in ["", "RS", "MD", "TOML", "KT", "JSON", "PNG", "TS", "PY", "CSS", "\u{1F600}\u{1F600}"] {
                let tint = t.tint(kind);
                let [r, g, b] = over(tint.bg, [t.background.r, t.background.g, t.background.b]);
                assert!(contrast(tint.fg, Rgba { r, g, b, a: 1. }) >= 4.5, "{dark_mode:?} {kind}");
            }
        }
    }

    #[test]
    fn contrast_is_the_wcag_ratio() {
        assert!((contrast(rgb(0x000000), rgb(0xffffff)) - 21.).abs() < 0.01);
        assert!((contrast(rgb(0x777777), rgb(0xffffff)) - 4.48).abs() < 0.02);
        assert!((contrast(rgba(0x00000080), rgb(0xffffff)) - 3.95).abs() < 0.1);
    }

    #[test]
    fn dark_mode_changes_the_colours() {
        let (light, dark) = (theme(DarkMode::Off), theme(DarkMode::On));
        assert!(dark.dark && !light.dark);
        assert_eq!(dark.background, rgb(0x202020));
        assert_ne!(light.background, dark.background);
    }
}
