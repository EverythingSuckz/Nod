use super::wording::DARK;
use super::SettingsView;
use crate::dialog;
use crate::ui::controls::{button, icons, settings_card};
use crate::ui::theme::Theme;
use gpui_kit::{div, prelude::*, Context, Div};

pub fn render(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let show = button("preview", if view.preview { "Hide" } else { "Show" }).on_click(cx.listener(|this, _, _, cx| {
        this.preview = !this.preview;
        cx.notify();
    }));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            settings_card(icons::THEME, "Dark mode", "Applies to this window and the approval prompt.")
                .child(view.combo("mode", "dark_mode", DARK, cx)),
        )
        .child(settings_card(icons::LOCK, "The approval prompt", "See how it looks.").child(show))
        .children(
            view.preview
                .then(|| div().flex().flex_shrink_0().justify_center().pt_3().pb_2().child(dialog::preview(t, cx))),
        )
}
