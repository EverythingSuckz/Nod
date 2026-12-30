use super::hello::hwnd_of;
use super::theme::{Theme, BODY_FONT};
use gpui_kit::{App, Rgba, Window, WindowAppearance};
use gpui_kit_winui::tokens::{keys, AccentPalette, Paint, Resource, Source, SystemColors};
use gpui_kit_winui::{ThemeResources, ThemeVariant, WinUiTheme};
use nod_core::settings::{DarkMode, Settings};
use std::sync::OnceLock;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

// Read once: it is asked for on every frame.
fn windows_accent() -> AccentPalette {
    static ACCENT: OnceLock<AccentPalette> = OnceLock::new();
    *ACCENT.get_or_init(AccentPalette::system)
}

// Whether one of Windows' contrast themes is on. It outranks every colour a program picks.
fn contrast_theme() -> bool {
    let mut state = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            state.cbSize,
            Some(&mut state as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && state.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn variant(mode: DarkMode, appearance: WindowAppearance) -> ThemeVariant {
    if contrast_theme() {
        return ThemeVariant::HighContrast;
    }
    match mode {
        DarkMode::On => ThemeVariant::Dark,
        DarkMode::Off => ThemeVariant::Light,
        DarkMode::System => ThemeVariant::from_appearance(appearance),
    }
}

// The arrow of an expander would light up alone, as if only the arrow could be clicked.
fn resources() -> ThemeResources {
    let clear = Resource::Paint(Paint { source: Source::Argb(0), opacity: 1. });
    ThemeResources::default()
        .set(keys::EXPANDER_CHEVRON_POINTER_OVER_BACKGROUND, clear)
        .set(keys::EXPANDER_CHEVRON_PRESSED_BACKGROUND, clear)
}

pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    gpui_kit_winui::init(cx);
    WinUiTheme::set_resources(resources(), cx);
}

pub fn look(mode: DarkMode, appearance: WindowAppearance) -> WinUiTheme {
    WinUiTheme {
        variant: variant(mode, appearance),
        accent: windows_accent(),
        system: SystemColors::system(),
        font_family: BODY_FONT.into(),
        resources: resources(),
    }
}

pub fn dress(settings: &Settings, appearance: WindowAppearance, cx: &mut App) {
    let look = look(settings.dark_mode, appearance);
    let same = cx
        .try_global::<WinUiTheme>()
        .is_some_and(|now| (now.variant, now.accent, now.system) == (look.variant, look.accent, look.system));
    if !same {
        cx.set_global(look);
        // Setting the resources is what also hands the colours to the controls underneath.
        WinUiTheme::set_resources(resources(), cx);
    }
}

fn on_mica(window: &Window) -> bool {
    let mut kind = 0i32;
    let size = std::mem::size_of_val(&kind) as u32;
    let read = hwnd_of(window).is_some_and(|hwnd| unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &mut kind as *mut _ as *mut _, size).is_ok()
    });
    read && kind == 2
}

pub fn ground(window: &Window, t: Theme) -> Rgba {
    if !contrast_theme() && on_mica(window) {
        gpui_kit::transparent_black().into()
    } else {
        t.background
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn the_arrow_of_an_expander_never_lights_up_alone(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init(cx);
            let appearance = cx.window_appearance();
            for dark_mode in [DarkMode::System, DarkMode::On, DarkMode::Off, DarkMode::System] {
                dress(&Settings { dark_mode, ..Settings::default() }, appearance, cx);
                let arrow = cx.global::<WinUiTheme>().color(keys::EXPANDER_CHEVRON_POINTER_OVER_BACKGROUND);
                assert_eq!(arrow.a, 0., "{dark_mode:?}");
            }
        });
    }
}
