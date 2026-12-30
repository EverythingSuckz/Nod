use super::home::{finishing, state, State};
use super::phone::PhoneState;
use super::{github, Page, SettingsView};
use crate::ui::controls::{
    accent_button, busy_label, button, caption, icon, icons, link, logo, standing, title, Severity,
};
use crate::ui::theme::Theme;
use gpui_kit::{div, prelude::*, px, svg, AnyElement, Context, Div, Role, SharedString};
use gpui_kit_winui::SettingsCard;
use nod_core::devices::Devices;

const COLUMN: f32 = 620.;
const HELLO_SETTINGS: &str = "ms-settings:signinoptions";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Stage {
    Sign,
    Phone,
    GitHub,
    End,
}

struct Seen {
    guided: bool,
    linking: bool,
    later: bool,
}

fn stage(state: &State, devices: &Devices, seen: Seen) -> Option<Stage> {
    match state {
        State::Checking if devices.main_key().is_none() => Some(Stage::Sign),
        State::SettingUp { .. } => Some(if seen.linking { Stage::Phone } else { Stage::Sign }),
        State::Fine | State::Untested(_) if seen.guided || finishing(state, devices) => {
            Some(if seen.linking || (devices.phones.is_empty() && !seen.later) {
                Stage::Phone
            } else if !devices.skip_github && !devices.github_left().is_empty() {
                Stage::GitHub
            } else {
                Stage::End
            })
        }
        _ => None,
    }
}

impl SettingsView {
    pub(super) fn state(&self) -> State<'_> {
        let was_on = self.records.iter().any(|record| record.event.as_deref() == Some("off"));
        state(&self.devices, self.key_gone, was_on, self.checked.then_some(&self.health))
    }

    pub(super) fn guide(&mut self) -> Option<Stage> {
        let linking = !matches!(self.phone, PhoneState::Idle | PhoneState::Linked { .. });
        let seen = Seen { guided: self.guided, linking, later: self.phone_later };
        let wanted = self.page == Page::Home && !self.setup_later;
        let stage = wanted.then(|| stage(&self.state(), &self.devices, seen)).flatten();
        self.guided = stage.is_some();
        stage
    }

    pub(super) fn leave_guide(&mut self, cx: &mut Context<Self>) {
        self.setup_later = true;
        self.message = None;
        cx.notify();
    }
}

pub(super) fn about(text: impl Into<SharedString>, t: Theme) -> Div {
    div().max_w(px(460.)).text_center().text_color(t.text_secondary).child(text.into())
}

pub(super) fn button_row() -> Div {
    div().flex().flex_shrink_0().flex_wrap().justify_center().gap_2()
}

fn progress(stage: Stage, t: Theme) -> impl IntoElement {
    let at = stage as usize;
    let bars = (0..3)
        .map(|bar| div().w(px(40.)).h(px(4.)).rounded(px(2.)).bg(if bar <= at { t.accent } else { t.control_stroke }));
    div()
        .id("progress")
        .role(Role::Group)
        .aria_label(format!("Step {} of 3", at + 1))
        .flex()
        .justify_center()
        .gap(px(6.))
        .children(bars)
}

fn picture(stage: Stage, t: Theme) -> AnyElement {
    let disc = |fill, inside: AnyElement| {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(72.))
            .rounded(px(36.))
            .bg(fill)
            .child(inside)
            .into_any_element()
    };
    match stage {
        Stage::Sign => logo(72.).into_any_element(),
        Stage::Phone => disc(t.subtle_hover, icon(icons::PHONE, 32., t.accent).into_any_element()),
        Stage::GitHub => disc(t.subtle_hover, svg().path("github").size(px(36.)).text_color(t.text).into_any_element()),
        Stage::End => disc(t.success.bg, icon(icons::ACCEPT, 32., t.success.fg).into_any_element()),
    }
}

struct Words {
    title: &'static str,
    about: &'static str,
    act: Div,
    note: Option<&'static str>,
}

fn sign(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Words {
    if matches!(view.state(), State::SettingUp { can_sign: true }) {
        let on = accent_button("turn-on", "Turn on").on_click(cx.listener(|this, _, _, cx| this.turn_on(cx)));
        return Words {
            title: "Let git ask you",
            about: "Nod is ready. Git is not asking it yet.",
            act: if view.busy { busy_label("Working", t) } else { button_row().child(on) },
            note: None,
        };
    }
    let phone = |label, main, cx: &mut Context<SettingsView>| {
        let link = if main { accent_button("link-phone", label) } else { button("link-phone", label) };
        link.on_click(cx.listener(|this, _, window, cx| this.link_a_phone(window, cx)))
    };
    let (act, note) = if view.busy {
        (busy_label("Waiting for Windows Hello", t), None)
    } else if view.hello {
        let set_up = accent_button("set-up", "Set up this PC")
            .on_click(cx.listener(|this, _, window, cx| this.set_up_pc(window, cx)));
        (button_row().child(set_up).child(phone("Only use my phone", false, cx)), None)
    } else {
        let settings =
            button("hello-settings", "Open Windows settings").on_click(|_, _, cx| cx.open_url(HELLO_SETTINGS));
        let note = "To say yes on this PC too, add a PIN in Windows settings.";
        (button_row().child(phone("Use my phone", true, cx)).child(settings), Some(note))
    };
    Words { title: "Welcome to Nod", about: "No commit is signed in your name until you say yes.", act, note }
}

fn phone_step(cx: &mut Context<SettingsView>) -> Words {
    let link = accent_button("link-phone", "Link a phone")
        .on_click(cx.listener(|this, _, window, cx| this.link_a_phone(window, cx)));
    let later = button("phone-later", "Not now").on_click(cx.listener(|this, _, _, cx| {
        this.phone_later = true;
        this.message = None;
        cx.notify();
    }));
    Words {
        title: "Say yes from your phone too",
        about: "From anywhere, on any network.",
        act: button_row().child(link).child(later),
        note: None,
    }
}

fn github_step(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Words {
    let skip = button("skip-github", "Not now").on_click(cx.listener(|this, _, _, cx| this.skip_github(cx)));
    Words {
        title: "Show your commits as Verified",
        about: "Sign in once and Nod adds your keys.",
        act: button_row().child(github::sign_in_button(true, t, cx)).child(skip),
        note: (view.checked && view.email.is_none())
            .then_some("Git has no email address set. GitHub needs one from your account there."),
    }
}

fn end(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Words {
    let card = |id: &'static str, name: &str| SettingsCard::new(id).header(SharedString::from(name.to_string()));
    let ready = || standing(Severity::Success, "Ready", t);
    let pc = view.devices.pc.iter().map(|pc| card("pc", &pc.name).icon(icons::PC).child(ready()));
    let phones = view.devices.phones.iter().map(|phone| {
        let state = if phone.works { ready() } else { standing(Severity::Caution, "Not tested yet", t) };
        card("phone", &phone.name).icon(icons::PHONE).child(state)
    });
    let github = view.devices.github_left().is_empty().then(|| {
        let mark = svg().path("github").size(px(20.)).text_color(t.text);
        card("github", "GitHub").icon_element(mark).child(ready())
    });
    let cards = pc.chain(phones).chain(github);
    let done = accent_button("setup-done", "Done").on_click(cx.listener(|this, _, _, cx| this.leave_guide(cx)));
    Words {
        title: "You're all set",
        about: "Nod asks you before the next commit.",
        act: div()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .w_full()
            .child(div().flex().flex_col().gap_1().w_full().max_w(px(480.)).children(cards))
            .child(button_row().child(done)),
        note: None,
    }
}

pub(super) fn render(view: &SettingsView, stage: Stage, room: f32, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let bars = (stage != Stage::End).then(|| progress(stage, t));
    let step = step(view, stage, t, cx).w_full().max_w(px(COLUMN)).mx_auto().my_auto();
    div().flex().flex_col().min_h(px(room)).pt_4().gap_6().children(bars).child(step)
}

fn step(view: &SettingsView, stage: Stage, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let page = div().flex().flex_col().items_center().gap_6().pb_8();
    let asked = matches!(stage, Stage::Phone | Stage::GitHub).then(|| view.step()).flatten();
    if let Some(asked) = asked {
        return page.child(asked.screen(t, cx).w_full());
    }
    let words = match stage {
        Stage::Sign => sign(view, t, cx),
        Stage::Phone => phone_step(cx),
        Stage::GitHub => github_step(view, t, cx),
        Stage::End => end(view, t, cx),
    };
    let leave = (stage == Stage::Sign && !view.busy)
        .then(|| link("setup-later", "Set up later").on_click(cx.listener(|this, _, _, cx| this.leave_guide(cx))));
    page.child(picture(stage, t))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(title(words.title).text_center())
                .child(about(words.about, t)),
        )
        .child(words.act)
        .children(words.note.map(|note| caption(note, t).max_w(px(460.)).text_center()))
        .children(leave)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nod_core::devices::{Pc, Phone};
    use nod_core::testing::hello;

    #[test]
    fn the_setup_goes_from_one_thing_to_the_next() {
        let [key, phone] = ["PC", "My phone"].map(|name| Phone::from_hello(&hello(name), 1).unwrap());
        let seen = |guided, linking, later| Seen { guided, linking, later };
        let new = Devices::default();
        assert_eq!(stage(&State::Checking, &new, seen(false, false, false)), Some(Stage::Sign));
        let setting_up = State::SettingUp { can_sign: false };
        assert_eq!(stage(&setting_up, &new, seen(false, false, false)), Some(Stage::Sign));
        assert_eq!(stage(&setting_up, &new, seen(true, true, false)), Some(Stage::Phone), "only a phone");

        let mut devices =
            Devices { pc: Some(Pc { name: "PC".into(), sign: key.sign.clone(), ..Pc::default() }), ..new };
        assert_eq!(stage(&State::Checking, &devices, seen(false, false, false)), None);
        assert_eq!(stage(&State::Fine, &devices, seen(false, false, false)), Some(Stage::Phone));
        assert_eq!(stage(&State::Fine, &devices, seen(true, false, true)), Some(Stage::GitHub));
        devices.phones.push(phone.clone());
        assert_eq!(stage(&State::Fine, &devices, seen(true, true, false)), Some(Stage::Phone), "still being tested");
        assert_eq!(stage(&State::Untested(&phone), &devices, seen(true, false, false)), Some(Stage::GitHub));

        for line in [&key.sign, &phone.sign, &phone.batch] {
            devices.put_on_github(line);
        }
        assert_eq!(stage(&State::Fine, &devices, seen(true, false, false)), Some(Stage::End));
        assert_eq!(stage(&State::Fine, &devices, seen(false, false, false)), None);
    }

    #[test]
    fn who_starts_over_with_the_same_phone_is_still_led_to_github_for_the_new_key() {
        let [key, phone] = ["PC", "My phone"].map(|name| Phone::from_hello(&hello(name), 1).unwrap());
        let pc = Some(Pc { name: "PC".into(), sign: key.sign.clone(), ..Pc::default() });
        let mut devices = Devices { pc, phones: vec![phone.clone()], ..Devices::default() };
        devices.put_on_github(&phone.sign);
        devices.put_on_github(&phone.batch);
        let seen = |guided| Seen { guided, linking: false, later: false };
        assert_eq!(stage(&State::Fine, &devices, seen(true)), Some(Stage::GitHub));
        assert_eq!(stage(&State::Fine, &devices, seen(false)), None, "a row on the pages says so instead");
        devices.skip_github = true;
        assert_eq!(stage(&State::Fine, &devices, seen(true)), Some(Stage::End));
    }

    #[test]
    fn trouble_with_git_or_the_key_is_not_part_of_the_setup() {
        let devices = Devices::default();
        let names = ["gpg.format".to_string()];
        for state in [State::Off, State::NoGit, State::KeyGone, State::GitChanged(&names)] {
            assert_eq!(stage(&state, &devices, Seen { guided: true, linking: false, later: false }), None, "{state:?}");
        }
    }
}
