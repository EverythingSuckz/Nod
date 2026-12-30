use super::{Theme, BAR_HEIGHT};
use crate::ui::controls::logo;
use crate::ui::hello::{hwnd_of, set_dark_title_bar};
use gpui_kit::{div, prelude::*, px, rgb, Div, TitlebarOptions, Window, WindowControlArea};
use gpui_kit_winui::FontIcon;

// The title is still set: the taskbar shows it and a second `nod` finds the window by it.
pub fn titlebar_options(title: &'static str) -> TitlebarOptions {
    TitlebarOptions { title: Some(title.into()), appears_transparent: true, ..Default::default() }
}

// The prompt's bar and its picture's: the library's own always has all three buttons.
pub fn title_bar(title: &'static str, active: bool, t: Theme) -> Div {
    // Occluding keeps the window's focus handler from swallowing the press that starts the drag.
    let name = div()
        .flex()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .items_center()
        .occlude()
        .window_control_area(WindowControlArea::Drag)
        .gap_2()
        .pl_4()
        .text_size(px(12.))
        .text_color(if active { t.text } else { t.text_secondary })
        .child(logo(16.))
        .child(div().truncate().child(title));
    let close = div()
        .id("cap-close")
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .occlude()
        .window_control_area(WindowControlArea::Close)
        .w(px(46.))
        .h_full()
        .text_color(t.text)
        .hover(|close| close.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff)))
        .child(FontIcon::new("\u{E8BB}").font_size(px(10.)));
    div().flex().flex_shrink_0().items_center().w_full().h(px(BAR_HEIGHT)).child(name).child(close)
}

pub fn inert(bar: Div) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .child(bar)
        .child(div().absolute().inset_0().block_mouse_except_scroll())
}

pub fn apply(window: &Window, t: Theme) {
    if let Some(hwnd) = hwnd_of(window) {
        set_dark_title_bar(hwnd, t.dark);
    }
}
