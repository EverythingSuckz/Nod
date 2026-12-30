use super::guide::{about, button_row};
use super::phone::spaced;
use super::{github, phone, SettingsView};
use crate::ui::controls::{accent_button, busy_label, button, title};
use crate::ui::qr::qr_code;
use crate::ui::theme::{Theme, DISPLAY_FONT};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Div, Entity, FontWeight, SharedString, Window};
use gpui_kit_winui::{ContentDialog, ContentDialogButton, ContentDialogState};

const POP_UP: f32 = 340.;
// What a pop-up holds besides the code to scan.
const AROUND_CODE: f32 = 236.;
const CODE: (f32, f32) = (170., 240.);

#[derive(Clone)]
pub(super) enum Picture {
    Scan(String),
    Compare(String),
    Enter(String),
}

// One step of linking a phone or of signing in to GitHub: a pop-up over the page, or a screen of its own in the first
// setup.
#[derive(Clone)]
pub(super) struct Step {
    pub title: SharedString,
    pub about: Option<SharedString>,
    pub picture: Option<Picture>,
    pub busy: Option<&'static str>,
    pub open_github: Option<&'static str>,
    pub yes: Option<&'static str>,
    pub no: Option<&'static str>,
}

impl Step {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), about: None, picture: None, busy: None, open_github: None, yes: None, no: None }
    }

    pub fn about(self, about: impl Into<SharedString>) -> Self {
        Self { about: Some(about.into()), ..self }
    }

    pub fn picture(self, picture: Picture) -> Self {
        Self { picture: Some(picture), ..self }
    }

    pub fn busy(self, words: &'static str) -> Self {
        Self { busy: Some(words), ..self }
    }

    pub fn yes(self, label: &'static str) -> Self {
        Self { yes: Some(label), ..self }
    }

    pub fn no(self, label: &'static str) -> Self {
        Self { no: Some(label), ..self }
    }

    fn drawn(&self, side: f32) -> Option<AnyElement> {
        let large = |text: SharedString| {
            div()
                .font_family(DISPLAY_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(40.))
                .line_height(px(52.))
                .child(text)
                .into_any_element()
        };
        Some(match self.picture.as_ref()? {
            Picture::Scan(code) => qr_code(code, side),
            Picture::Compare(number) => large(spaced(number).into()),
            Picture::Enter(code) => large(code.clone().into()),
        })
    }

    pub fn screen(self, t: Theme, cx: &mut Context<SettingsView>) -> Div {
        let picture = self.drawn(260.);
        let open = self.open_github.map(|label| github::open_button(label, t, cx));
        let yes = self.yes.map(|label| {
            accent_button("step-yes", label)
                .on_click(cx.listener(|this, _, window, cx| this.answer_step(true, window, cx)))
        });
        let no = self.no.map(|label| {
            button("step-no", label).on_click(cx.listener(|this, _, window, cx| this.answer_step(false, window, cx)))
        });
        let words = div().flex().flex_col().items_center().gap_2().child(title(self.title).text_center());
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .child(words.children(self.about.map(|words| about(words, t))))
            .children(picture)
            .children(self.busy.map(|words| busy_label(words, t)))
            .child(button_row().children(open).children(yes).children(no))
    }

    pub fn pop_up(
        self,
        state: &Entity<ContentDialogState>,
        t: Theme,
        window: &Window,
        cx: &mut Context<SettingsView>,
    ) -> ContentDialog {
        let room = window.viewport_size().height.as_f32() - AROUND_CODE;
        let picture = self.drawn(room.clamp(CODE.0, CODE.1));
        let open = self.open_github.map(|label| github::open_button(label, t, cx));
        // A number has to be compared, not waved through with Enter.
        let main = match (&self.picture, self.yes) {
            (Some(Picture::Compare(_)), _) => ContentDialogButton::None,
            (_, Some(_)) => ContentDialogButton::Primary,
            _ if self.busy.is_none() && self.open_github.is_none() => ContentDialogButton::Close,
            _ => ContentDialogButton::None,
        };
        let inside = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .w(px(POP_UP))
            .children(self.about.map(|words| div().w_full().text_color(t.text_secondary).child(words)))
            .children(picture)
            .children(open)
            .children(self.busy.map(|words| busy_label(words, t)));
        ContentDialog::new(state)
            .title(self.title)
            .when_some(self.yes, |pop_up, label| pop_up.primary_button_text(label))
            .when_some(self.no, |pop_up, label| pop_up.close_button_text(label))
            .default_button(main)
            .child(inside)
    }
}

impl SettingsView {
    pub(super) fn step(&self) -> Option<Step> {
        phone::step(self).or_else(|| github::step(self))
    }

    pub(super) fn answer_step(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if phone::step(self).is_some() {
            self.answer_linking(yes, window, cx);
        } else if !yes {
            self.cancel_signing_in(cx);
        }
        cx.notify();
    }
}
