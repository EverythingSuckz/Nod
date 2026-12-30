use super::theme::{Theme, Tone, DISPLAY_FONT};
use gpui_kit::{
    canvas, div, img, point, prelude::*, px, rgb, svg, AnyElement, App, BoxShadow, ClickEvent, Div, ElementId,
    FontWeight, Hsla, ImageSource, Img, MouseButton, RenderImage, Rgba, Role, SharedString, Stateful, Window,
};
use gpui_kit_winui::templates::Override;
use gpui_kit_winui::{
    Button, ButtonVariants as _, FontIcon, InfoBadge, InfoBadgeStyle, InfoBar, InfoBarSeverity, ProgressRing,
    ScalarTransition, SettingsCard,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const LOGO: &[u8] = include_bytes!("../../assets/icons/logo.svg");
const LOGO_SIZE: f32 = 20.;
const SLIDE: Duration = Duration::from_millis(250);

pub mod icons {
    pub const HOME: &str = "\u{E80F}";
    pub const LOCK: &str = "\u{E72E}";
    pub const KEY: &str = "\u{E8D7}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const PHONE: &str = "\u{E8EA}";
    pub const DEVICES: &str = "\u{E772}";
    pub const PC: &str = "\u{E977}";
    pub const POWER: &str = "\u{E7E8}";
    pub const FINGERPRINT: &str = "\u{E928}";
    pub const INFO: &str = "\u{E946}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const ERROR: &str = "\u{EA39}";
    pub const DONE: &str = "\u{E930}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
    pub const BACK: &str = "\u{E72B}";
    pub const DOCUMENT: &str = "\u{E8A5}";
    pub const COMMENT: &str = "\u{E90A}";
    pub const ADD: &str = "\u{E710}";
    pub const GLOBE: &str = "\u{E774}";
    pub const RESET: &str = "\u{E777}";
    pub const CANCEL: &str = "\u{E711}";
    pub const CLOCK: &str = "\u{E823}";
    pub const ACCEPT: &str = "\u{E73E}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const HOURGLASS: &str = "\u{E916}";
    pub const THEME: &str = "\u{E771}";
    pub const PROGRAM: &str = "\u{E756}";
    pub const TAG: &str = "\u{E8EC}";
    pub const SEARCH: &str = "\u{E721}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const UPDATE: &str = "\u{E895}";
    // These three fill a circle of their own size.
    pub const YES: &str = "\u{F13E}";
    pub const NO: &str = "\u{F13D}";
    pub const LOOK: &str = "\u{F13C}";
}

pub type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub fn click(handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Click {
    Rc::new(handler)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Severity {
    Success,
    Caution,
    Critical,
}

impl Severity {
    pub fn shown(self, t: Theme) -> (&'static str, Tone) {
        match self {
            Self::Success => (icons::DONE, t.success),
            Self::Caution => (icons::WARNING, t.caution),
            Self::Critical => (icons::ERROR, t.critical),
        }
    }

    pub fn badge(self) -> InfoBadge {
        let kind = match self {
            Self::Success => InfoBadgeStyle::Success,
            Self::Caution => InfoBadgeStyle::Caution,
            Self::Critical => InfoBadgeStyle::Critical,
        };
        InfoBadge::new().kind(kind).size(px(8.)).rounded(px(4.))
    }
}

pub fn icon(code: &'static str, size: f32, colour: Rgba) -> FontIcon {
    FontIcon::new(code).font_size(px(size)).text_color(colour)
}

pub fn logo(size: f32) -> Img {
    // gpui would load it after the window is shown, and always at one size.
    thread_local!(static DRAWN: RefCell<HashMap<u32, Arc<RenderImage>>> = RefCell::default());
    let draw = move |window: &mut Window, cx: &mut App| {
        let scale = size * window.scale_factor() / LOGO_SIZE;
        DRAWN.with_borrow_mut(|drawn| {
            if let Some(image) = drawn.get(&scale.to_bits()) {
                return Some(Ok(image.clone()));
            }
            let image = cx.svg_renderer().render_single_frame(LOGO, scale).ok()?;
            drawn.insert(scale.to_bits(), image.clone());
            Some(Ok(image))
        })
    };
    img(ImageSource::Custom(Arc::new(draw))).size(px(size)).flex_shrink_0()
}

// The picture has its lower right corner free for the badge.
pub fn badged(picture: &'static str, badge: &'static str, tone: Tone, size: f32, t: Theme) -> Div {
    let (round, out) = (size * 0.6, size * 0.1);
    let badge = div()
        .absolute()
        .right(px(-out))
        .bottom(px(-out))
        .flex()
        .items_center()
        .justify_center()
        .size(px(round))
        .rounded(px(round / 2.))
        .bg(tone.fg)
        .child(icon(badge, round, t.on_accent));
    div()
        .relative()
        .flex_shrink_0()
        .size(px(size))
        .child(svg().path(picture).size(px(size)).text_color(t.text))
        .child(badge)
}

pub fn disc(mark: impl IntoElement, tone: Tone, size: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(size / 2.))
        .bg(tone.bg)
        .child(mark)
}

pub fn busy_label(text: &'static str, t: Theme) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .text_color(t.text_secondary)
        .child(ProgressRing::new().size(px(16.)).flex_shrink_0())
        .child(text)
}

pub fn title(text: impl Into<SharedString>) -> Div {
    div()
        .flex_shrink_0()
        .font_family(DISPLAY_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(28.))
        .line_height(px(36.))
        .child(text.into())
}

pub fn group_header(text: impl Into<SharedString>) -> Div {
    div().flex_shrink_0().pt(px(26.)).pb(px(2.)).pl(px(1.)).font_weight(FontWeight::SEMIBOLD).child(text.into())
}

// `end` is a link: its own margins are taken back, so that its text lines up.
pub fn section(text: impl Into<SharedString>, end: Option<Button>) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_end()
        .justify_between()
        .gap_4()
        .child(group_header(text))
        .children(end.map(|end| div().mr(px(-12.)).mb(px(-4.)).child(end)))
}

pub fn standing(severity: Severity, text: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(t.text_secondary)
        .child(severity.badge())
        .child(text.into())
}

pub fn caption(text: impl Into<SharedString>, t: Theme) -> Div {
    div().text_size(px(12.)).line_height(px(16.)).text_color(t.text_secondary).child(text.into())
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).flex_none().label(label)
}

pub fn accent_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).accent()
}

// The library has no button for what cannot be undone. This is the red of a window's own close button.
pub fn danger_button(id: impl Into<ElementId>, label: impl Into<SharedString>, t: Theme) -> Button {
    if t.contrast {
        return button(id, label);
    }
    let shades = [(None, 1.), (Some("PointerOver"), 0.9), (Some("Pressed"), 0.8)];
    shades.into_iter().fold(accent_button(id, label), |button, (state, strength)| {
        let set = |button: Button, prop, colour| {
            button.override_part(state, "ContentPresenter", prop, Override::Color(colour))
        };
        let button = set(button, "Background", Hsla::from(rgb(0xC42B1C)).opacity(strength));
        set(button, "Foreground", Hsla::from(rgb(0xFFFFFF)).opacity(strength))
    })
}

pub fn subtle_button(id: impl Into<ElementId>, mark: &'static str, label: impl Into<SharedString>) -> Button {
    button(id, label).subtle().icon(mark)
}

pub fn link(id: &'static str, label: &'static str) -> Button {
    button(id, label).hyperlink()
}

// What stands at the end of a card, when it is more than one thing.
pub fn side() -> Div {
    div().flex().flex_shrink_0().items_center().gap_3()
}

// The cross of a text box is there only while the box has the focus, so a press on it must not take that away.
pub fn typed_in(field: impl IntoElement) -> Div {
    div().on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default()).child(field)
}

pub fn focus_ring(t: Theme) -> Vec<BoxShadow> {
    let line = |spread: f32, color: Rgba| BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: false,
    };
    vec![line(3., t.text), line(1., t.background)]
}

pub fn settings_card(
    mark: &'static str,
    header: impl Into<SharedString>,
    description: impl Into<SharedString>,
) -> SettingsCard {
    let header = header.into();
    SettingsCard::new(ElementId::Name(header.clone())).icon(mark).header(header).description(description.into())
}

// The library's card answers the mouse only, so the keyboard gets a stop around it.
pub fn opening_card(card: SettingsCard, name: impl Into<SharedString>, go: Click, t: Theme) -> Stateful<Div> {
    let (name, key) = (name.into(), go.clone());
    div()
        .id(ElementId::Name(name.clone()))
        .role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .rounded(px(4.))
        .focus_visible(|row| row.shadow(focus_ring(t)))
        .on_click(move |event, window, cx| {
            if matches!(event, ClickEvent::Keyboard(_)) {
                key(event, window, cx)
            }
        })
        .child(card.on_click(move |event, window, cx| go(event, window, cx)))
}

// Slides its content open and closed. It has to be there while it is closed, too.
#[derive(IntoElement)]
pub struct Reveal {
    id: &'static str,
    open: bool,
    content: Option<AnyElement>,
}

impl Reveal {
    pub fn new(id: &'static str, open: bool, content: Option<impl IntoElement>) -> Self {
        Self { id, open, content: content.map(IntoElement::into_any_element) }
    }
}

impl RenderOnce for Reveal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let part = |name: &'static str| ElementId::from((ElementId::from(self.id), name));
        let open = ScalarTransition { duration: SLIDE }.animate(part("open"), f32::from(self.open), window, cx);
        let height = window.use_keyed_state(part("height"), cx, |_, _| px(0.));
        let whole = *height.read(cx);
        let measure = canvas(
            move |bounds, window, cx| {
                if *height.read(cx) != bounds.size.height {
                    height.update(cx, |height, _| *height = bounds.size.height);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        );
        let content = self.content.filter(|_| self.open || open > 0.).map(|content| {
            div().relative().flex_none().w_full().opacity(open).child(measure.absolute().size_full()).child(content)
        });
        div()
            .debug_selector(|| self.id.into())
            .flex()
            .flex_col()
            .flex_none()
            .justify_end()
            .w_full()
            .when(open < 1., |this| this.h(whole * open).overflow_hidden())
            .children(content)
    }
}

pub fn info_bar(id: &'static str, severity: Severity, text: &str) -> InfoBar {
    let (title, message) = headline(text);
    InfoBar::new(id)
        .title(title)
        .severity(match severity {
            Severity::Success => InfoBarSeverity::Success,
            Severity::Caution => InfoBarSeverity::Warning,
            Severity::Critical => InfoBarSeverity::Error,
        })
        .when_some(message, |bar, message| bar.message(message))
}

// The info bar panics on a line break.
fn headline(text: &str) -> (SharedString, Option<SharedString>) {
    let text = &text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.split_once(". ") {
        Some((first, rest)) => (first.to_string().into(), Some(rest.to_string().into())),
        None => (text.strip_suffix('.').unwrap_or(text).to_string().into(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::super::winui;
    use super::*;
    use gpui_kit::base::Root;
    use gpui_kit::{
        canvas, Context, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Render, TestAppContext, WindowAppearance,
    };
    use gpui_kit_winui::SettingsExpander;
    use nod_core::settings::Settings;
    use std::cell::Cell;

    struct OneCard(Rc<Cell<u32>>);

    impl Render for OneCard {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            winui::dress(&Settings::default(), window.appearance(), cx);
            let t = Theme::for_config(&Settings::default(), WindowAppearance::Light);
            let opened = self.0.clone();
            let go = click(move |_, _, _| opened.set(opened.get() + 1));
            div().size_full().child(opening_card(settings_card(icons::KEY, "Keys", "Show them."), "Keys", go, t))
        }
    }

    #[gpui_kit::test]
    fn a_card_that_leads_somewhere_opens_once_by_mouse_and_by_key(cx: &mut TestAppContext) {
        cx.update(|cx| {
            winui::init(cx);
        });
        let opened = Rc::new(Cell::new(0));
        let card = OneCard(opened.clone());
        let (_, cx) = cx.add_window_view(|window, cx| {
            let card = cx.new(|_| card);
            Root::new(card, window, cx)
        });
        cx.run_until_parked();
        cx.simulate_click(point(px(60.), px(20.)), Modifiers::default());
        assert_eq!(opened.get(), 1);
        for key in ["tab", "enter"] {
            let keystroke = Keystroke::parse(key).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(KeyUpEvent { keystroke });
        }
        assert_eq!(opened.get(), 2);
    }

    struct OneExpander(Rc<Cell<u32>>);

    impl Render for OneExpander {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            winui::dress(&Settings::default(), window.appearance(), cx);
            let (pressed, shown) = (self.0.clone(), self.0.clone());
            let press = button("press", "Press").on_click(move |_, _, cx| {
                cx.stop_propagation();
                pressed.set(pressed.get() + 1);
            });
            let inside = canvas(move |_, _, _| shown.set(shown.get() + 100), |_, _, _, _| {});
            let inside = SettingsCard::new("inside").header(inside);
            div().w(px(600.)).child(SettingsExpander::new("one").header("Phone").child(press).item(inside))
        }
    }

    #[gpui_kit::test]
    fn an_expander_opens_from_its_row_but_not_from_a_button_on_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            winui::init(cx);
            cx.set_reduce_motion(true);
        });
        let count = Rc::new(Cell::new(0));
        let one = OneExpander(count.clone());
        let (_, cx) = cx.add_window_view(|window, cx| {
            let one = cx.new(|_| one);
            Root::new(one, window, cx)
        });
        let mut click = |x: f32| {
            cx.simulate_click(point(px(x), px(34.)), Modifiers::default());
            cx.run_until_parked();
            count.get()
        };
        assert_eq!(click(510.), 1, "only the button");
        assert!(click(60.) > 100, "what is inside is drawn");
    }

    #[test]
    fn an_info_bar_leads_with_its_first_sentence() {
        assert_eq!(headline("Saved."), ("Saved".into(), None));
        assert_eq!(headline("Not saved:\n  | here"), ("Not saved: | here".into(), None));
        assert_eq!(headline("It is gone. Make a new one."), ("It is gone".into(), Some("Make a new one.".into())));
    }
}
