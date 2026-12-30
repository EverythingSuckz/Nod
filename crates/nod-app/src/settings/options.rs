use super::github::github_button;
use super::setup::{start_over_question, turn_off_question};
use super::wording::{tidy_path, RING};
use super::{appearance, update, Knock, SettingsView};
use crate::ui::controls::{
    accent_button, busy_label, button, caption, click, danger_button, group_header, icons, logo, opening_card,
    settings_card, side, standing, title, typed_in, Severity,
};
use crate::ui::theme::Theme;
use gpui_kit::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, AnyElement, App, Context, Div, Hsla, SharedString,
    Window,
};
use gpui_kit_winui::{ComboBox, NumberBox, SettingsCard, SettingsExpander, TextBox, ToggleSwitch};
use nod_core::install::Health;
use nod_core::net::mozilla::SERVICE as MOZILLA;
use nod_core::net::releases::REPOSITORY;
use nod_core::now;
use nod_core::settings;
use nod_protocol::nostr::relay_short;
use std::path::PathBuf;

const RULES: &str = "Refuse unsigned commits on GitHub";
const GITHUB_RULES: &str = "https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-signed-commits";

impl SettingsView {
    pub(super) fn apply(&mut self, name: &str, value: &str) {
        let result = settings::change(&self.paths, now(), name, value);
        self.reload();
        match result {
            Ok(_) => self.message = None,
            Err(e) => self.say(Severity::Critical, format!("That setting was not saved. {e:#}")),
        }
    }

    pub(super) fn choose(&mut self, name: &'static str, value: String, cx: &mut Context<Self>) {
        self.apply(name, &value);
        cx.notify();
    }

    pub(super) fn combo(
        &self,
        id: &'static str,
        name: &'static str,
        options: &'static [(&'static str, &'static str)],
        cx: &mut Context<Self>,
    ) -> ComboBox {
        let current = self.settings.get(name).unwrap_or_default();
        let selected = options.iter().position(|(value, _)| *value == current);
        ComboBox::new(id)
            .items(options.iter().map(|(_, label)| *label))
            .selected_index(selected)
            .min_w(px(200.))
            .on_change(
                cx.listener(move |this, index: &usize, _, cx| this.choose(name, options[*index].0.to_string(), cx)),
            )
    }
}

fn asking(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> AnyElement {
    if view.busy {
        return busy_label("Working", t).into_any_element();
    }
    let can_sign = view.devices.main_key().is_some();
    match &view.health {
        Some(Health::Changed(_)) => accent_button("turn-on", "Repair")
            .on_click(cx.listener(|this, _, _, cx| this.turn_on(cx)))
            .into_any_element(),
        Some(Health::NotInstalled) if !can_sign => {
            standing(Severity::Caution, "Needs a key first", t).into_any_element()
        }
        None => div().into_any_element(),
        Some(health) => {
            let on = *health == Health::Fine;
            ToggleSwitch::new("asking")
                .checked(on)
                .min_w(px(0.))
                .on_click(cx.listener(
                    move |this, _: &bool, _, cx| {
                        if on {
                            this.ask(turn_off_question(), cx)
                        } else {
                            this.turn_on(cx)
                        }
                    },
                ))
                .into_any_element()
        }
    }
}

// Asks as soon as it is on show, which is when the relays are opened.
#[derive(IntoElement)]
struct Answer {
    url: String,
    knock: Knock,
}

impl RenderOnce for Answer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = Theme::current(cx);
        let id = SharedString::from(self.url.clone());
        let answer = window.use_keyed_state(id, cx, |_, cx| {
            let asked = cx.background_executor().spawn(async move { (self.knock)(&self.url) });
            cx.spawn(async move |this, cx| {
                let up = asked.await;
                this.update(cx, |answer, cx| {
                    *answer = Some(up);
                    cx.notify();
                })
            })
            .detach();
            None
        });
        match *answer.read(cx) {
            None => busy_label("Trying", t),
            Some(true) => standing(Severity::Success, "Answers", t),
            Some(false) => standing(Severity::Caution, "No answer", t),
        }
    }
}

fn relays(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> SettingsExpander {
    let urls = view.settings.relays();
    let count = match view.settings.relays.len() {
        0 => format!("{} built in", urls.len()),
        1 => "1 of your own".into(),
        many => format!("{many} of your own"),
    };
    let service = |url: String| {
        let name = relay_short(&url).trim_end_matches('/').to_string();
        SettingsCard::new(SharedString::from(url.clone()))
            .header(SharedString::from(name))
            .child(Answer { url, knock: view.knock.clone() })
    };
    let save = button("relay-save", "Save")
        .disabled(!view.other_relays(cx))
        .on_click(cx.listener(|this, _, window, cx| this.save_relays(window, cx)));
    let field = typed_in(TextBox::new(&view.relay_box).w_full()).debug_selector(|| "relay-field".into());
    let other = SettingsCard::new("other-relays")
        .header("Use other relays")
        .description("Up to eight. Empty means the built-in ones.")
        .child(side().child(field.w(px(280.))).child(save));
    SettingsExpander::new("relays")
        .icon(icons::GLOBE)
        .header("Relays")
        .description("They carry your phone's answers back, sealed.")
        .child(div().text_color(t.text_secondary).child(SharedString::from(count)))
        .items(urls.into_iter().map(service))
        .item(service(MOZILLA.into()).description("Mozilla's push service, always used too"))
        .item(other)
        .default_expanded(view.unfold)
}

fn about(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let tint = |strength| Hsla::from(rgb(0x4F63D9)).opacity(if t.contrast { 0. } else { strength });
    let links = [
        github_button("source", "Source code", false, t).navigate_uri(REPOSITORY),
        button("releases", "Releases").icon(icons::DOWNLOAD).navigate_uri(format!("{REPOSITORY}/releases")),
        button("problem", "Report a problem").icon(icons::COMMENT).navigate_uri(format!("{REPOSITORY}/issues")),
    ];
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .child(title("Nod"))
        .child(caption(format!("Version {}", update::VERSION), t))
        .child(div().pt_2().child("Signs commits only when you say yes."))
        .child(div().pt_4().flex().flex_wrap().gap_2().children(links));
    let shade = linear_gradient(100., linear_color_stop(tint(0.28), 0.), linear_color_stop(tint(0.02), 0.8));
    let card = div().flex().items_center().gap_6().p_6().rounded(px(4.)).bg(shade).child(logo(72.)).child(words);
    let folder = |id: &'static str, holds: &'static str, file: PathBuf| {
        let folder = file.parent().unwrap_or(&file).to_path_buf();
        let path = tidy_path(&folder.display().to_string());
        let open = button(id, "Open folder").on_click(move |_, _, cx| cx.open_with_system(&folder));
        SettingsCard::new(holds).header(holds).description(path).child(open)
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(group_header("About"))
        .child(t.panel().child(card))
        .child(update::card(view, t, cx))
        .child(
            SettingsExpander::new("files")
                .icon(icons::FOLDER)
                .header("Your files")
                .description("Where Nod keeps its settings and history.")
                .item(folder("open-settings", "Settings and devices", view.paths.settings_file()))
                .item(folder("open-activity", "Activity", view.paths.activity_file()))
                .default_expanded(view.unfold),
        )
}

pub fn render(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let ring = view.combo("ring", "ring", RING, cx);
    let start_over = if view.busy {
        busy_label("Working", t).into_any_element()
    } else {
        danger_button("start-over", "Start over", t)
            .on_click(cx.listener(|this, _, _, cx| this.ask(start_over_question(), cx)))
            .into_any_element()
    };
    let limit = NumberBox::new("limit", &view.limit_box).inline_spin_buttons().w(px(160.));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            settings_card(icons::POWER, "Turn Nod on or off", "When it is off, git commits without asking you.")
                .child(asking(view, t, cx)),
        )
        .child(
            settings_card(
                icons::HOURGLASS,
                "Time to answer, in seconds",
                "Then the commit fails. Coding agents often give up after 120 seconds.",
            )
            .child(limit),
        )
        .children((!view.devices.phones.is_empty()).then(|| {
            settings_card(icons::PHONE, "Ring my phone", "Away means locked, or not used for two minutes.").child(ring)
        }))
        .child(opening_card(
            settings_card(icons::KEY, RULES, "A GitHub rule that keeps them out of your branches."),
            RULES,
            click(|_, _, cx| cx.open_url(GITHUB_RULES)),
            t,
        ))
        .child(group_header("Appearance"))
        .child(appearance::render(view, t, cx))
        .child(group_header("Advanced"))
        .child(relays(view, t, cx))
        .child(settings_card(icons::RESET, "Start over", "Erases everything Nod keeps on this PC.").child(start_over))
        .child(about(view, t, cx))
}
