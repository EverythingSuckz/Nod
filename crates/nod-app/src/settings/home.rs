use super::devices::{pc_standing, phone_standing};
use super::wording::local_now;
use super::{activity, github, record, update, Page, SettingsView};
use crate::ui::controls::{
    accent_button, click, disc, group_header, icon, icons, link, opening_card, section, settings_card, standing,
    Severity,
};
use crate::ui::theme::{Theme, Tone, DISPLAY_FONT};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, Div, FontWeight, SharedString};
use gpui_kit_winui::SettingsCard;
use nod_core::devices::{Devices, Phone};
use nod_core::install::Health;

const RECENT: usize = 5;

#[derive(Debug, PartialEq)]
pub(super) enum State<'a> {
    Checking,
    SettingUp { can_sign: bool },
    Off,
    NoGit,
    KeyGone,
    GitChanged(&'a [String]),
    Untested(&'a Phone),
    Fine,
}

pub(super) fn state<'a>(
    devices: &'a Devices,
    key_gone: bool,
    was_on: bool,
    health: Option<&'a Option<Health>>,
) -> State<'a> {
    let Some(health) = health else { return State::Checking };
    let can_sign = !devices.phones.is_empty() || (devices.pc.is_some() && !key_gone);
    match health {
        None => State::NoGit,
        Some(Health::NotInstalled) if can_sign && was_on => State::Off,
        Some(Health::NotInstalled) => State::SettingUp { can_sign },
        _ if devices.main_key().is_none() => State::SettingUp { can_sign },
        _ if key_gone => State::KeyGone,
        Some(Health::Changed(names)) => State::GitChanged(names),
        Some(Health::Fine) => match devices.phones.iter().find(|phone| !phone.works) {
            Some(phone) => State::Untested(phone),
            None => State::Fine,
        },
    }
}

pub(super) fn finishing(state: &State, devices: &Devices) -> bool {
    matches!(state, State::Fine | State::Untested(_)) && !devices.any_on_github() && !devices.skip_github
}

fn hero(
    mark: Option<(&'static str, Tone)>,
    title: &'static str,
    words: String,
    action: Option<AnyElement>,
    t: Theme,
) -> Div {
    let mark = mark.map(|(mark, tone)| disc(icon(mark, 24., tone.fg), tone, 56.));
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .gap_1()
        .child(
            div()
                .font_family(DISPLAY_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(24.))
                .line_height(px(32.))
                .child(title),
        )
        .child(div().text_color(t.text_secondary).child(SharedString::from(words)));
    div().flex().flex_shrink_0().items_center().gap_5().pt_1().pb_4().children(mark).child(words).children(action)
}

fn devices(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let tile = |mark: &'static str, name: &str, state: (Severity, &'static str)| {
        let card = SettingsCard::new("card").icon(mark).header(SharedString::from(name.to_string()));
        (name.to_string(), card.description(standing(state.0, state.1, t)))
    };
    let pc = view.devices.pc.iter().map(|pc| tile(icons::PC, &pc.name, pc_standing(view)));
    let phones = view.devices.phones.iter().map(|phone| tile(icons::PHONE, &phone.name, phone_standing(phone)));
    let tiles: Vec<_> = pc.chain(phones).collect();
    let beside = |card, name, go| opening_card(card, name, go, t).flex_1().min_w(px(240.));
    let open = click(cx.listener(|this, _, window, cx| this.go(Page::Devices, window, cx)));
    let link = view.devices.phones.is_empty().then(|| {
        let link = click(cx.listener(|this, _, window, cx| this.link_a_phone(window, cx)));
        beside(settings_card(icons::PHONE, "Link your phone", "Say yes from anywhere"), "Link your phone".into(), link)
    });
    let tiles = tiles.into_iter().map(|(name, card)| beside(card, name, open.clone()));
    div().flex().flex_wrap().flex_shrink_0().gap_2().children(tiles).children(link)
}

fn recent(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let now = local_now();
    let commits = view.records.iter().filter(|record| record.event.is_none()).take(RECENT);
    let cards: Vec<_> = commits.map(|commit| record::card(commit, now, true, t, cx)).collect();
    let none = cards
        .is_empty()
        .then(|| settings_card(icons::HISTORY, "No commits yet", "The next one git signs shows up here."));
    div().flex().flex_col().gap_1().children(cards).children(none)
}

pub fn render(view: &mut SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let page = div().flex().flex_col().gap_1();
    let shown = |severity: Severity| Some(severity.shown(t));
    let state = view.state();
    let settled = !matches!(state, State::Checking | State::SettingUp { .. });
    let offered = settled && !view.key_gone && !view.devices.skip_github;
    let hero = match state {
        State::Checking => hero(None, "Nod", "Looking at how git is set up.".into(), None, t),
        State::SettingUp { .. } => {
            let action = accent_button("set-up", "Set up").on_click(cx.listener(|this, _, _, cx| {
                this.setup_later = false;
                cx.notify();
            }));
            hero(
                shown(Severity::Caution),
                "Nod is not set up yet",
                "Git does not ask you before it commits.".into(),
                Some(action.into_any_element()),
                t,
            )
        }
        State::Off => {
            let action = accent_button("turn-on", "Turn on").on_click(cx.listener(|this, _, _, cx| this.turn_on(cx)));
            hero(
                shown(Severity::Caution),
                "Nod is off",
                "Git does not ask you before it commits.".into(),
                Some(action.into_any_element()),
                t,
            )
        }
        State::NoGit => hero(
            shown(Severity::Critical),
            "Git did not answer",
            "Nod could not read git's settings. Check that git runs in a terminal, then open Nod again.".into(),
            None,
            t,
        ),
        State::KeyGone => {
            let words = match view.devices.phones.is_empty() {
                true => "Windows Hello no longer has its key, so no commit can be signed until you make a new one.",
                false => "Windows Hello no longer has its key. Your phone still can.",
            };
            let action = accent_button("make-key", "Make a new key")
                .on_click(cx.listener(|this, _, window, cx| this.make_key(window, cx)));
            hero(shown(Severity::Critical), "This PC can't sign", words.into(), Some(action.into_any_element()), t)
        }
        State::GitChanged(names) => {
            let words =
                format!("Something changed {} since Nod was turned on, so commits may go unsigned.", names.join(", "));
            let action = accent_button("turn-on", "Repair").on_click(cx.listener(|this, _, _, cx| this.turn_on(cx)));
            hero(shown(Severity::Caution), "Git may not ask you", words, Some(action.into_any_element()), t)
        }
        State::Untested(phone) => {
            let id = phone.id.clone();
            let action = accent_button("test", "Send a test").on_click(cx.listener(move |this, _, window, cx| {
                this.go(Page::Devices, window, cx);
                this.start_test(id.clone(), cx);
            }));
            let words = format!("{} is linked, but has not signed a test commit yet.", phone.name);
            hero(shown(Severity::Caution), "Try your phone once", words, Some(action.into_any_element()), t)
        }
        State::Fine => hero(
            Some((icons::ACCEPT, t.success)),
            "Nod is on",
            "Every commit and tag is signed only after you say yes.".into(),
            None,
            t,
        ),
    };
    let all =
        link("see-all", "See all").on_click(cx.listener(|this, _, window, cx| this.go(Page::Activity, window, cx)));
    let page = page.child(hero).children(update::news(view, t, cx)).children(activity::batch_card(view, cx));
    page.children(offered.then(|| github::offer(view, false, t, cx)).flatten())
        .child(group_header("Who can say yes"))
        .child(devices(view, t, cx))
        .child(section("Latest commits", Some(all)))
        .child(recent(view, t, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nod_core::devices::Pc;
    use nod_core::testing::hello;

    #[test]
    fn the_page_leads_with_the_most_pressing_thing() {
        let phone = |works| Phone { works, ..Phone::from_hello(&hello("My phone"), 1).unwrap() };
        let pc =
            Devices { pc: Some(Pc { name: "PC".into(), sign: "a key".into(), ..Pc::default() }), ..Devices::default() };
        let both = |works| Devices { phones: vec![phone(works)], ..pc.clone() };
        let (fine, off) = (Some(Health::Fine), Some(Health::NotInstalled));
        let changed = Some(Health::Changed(vec!["gpg.format".into()]));

        assert_eq!(state(&pc, false, false, None), State::Checking);
        assert_eq!(state(&pc, false, false, Some(&None)), State::NoGit);
        assert_eq!(state(&Devices::default(), false, false, Some(&off)), State::SettingUp { can_sign: false });
        assert_eq!(state(&Devices::default(), false, false, Some(&fine)), State::SettingUp { can_sign: false });
        assert_eq!(state(&pc, false, false, Some(&off)), State::SettingUp { can_sign: true });
        assert_eq!(state(&pc, true, false, Some(&off)), State::SettingUp { can_sign: false });
        assert_eq!(state(&pc, false, true, Some(&off)), State::Off);
        assert_eq!(state(&pc, true, true, Some(&off)), State::SettingUp { can_sign: false });
        assert_eq!(state(&both(true), true, false, Some(&off)), State::SettingUp { can_sign: true });
        assert_eq!(state(&pc, true, false, Some(&changed)), State::KeyGone);
        assert_eq!(state(&pc, false, false, Some(&changed)), State::GitChanged(&["gpg.format".to_string()]));
        assert!(matches!(state(&both(false), false, false, Some(&fine)), State::Untested(_)));
        assert_eq!(state(&both(true), false, false, Some(&fine)), State::Fine);
    }

    #[test]
    fn the_setup_goes_on_until_github_knows_a_key_or_is_skipped() {
        let phone = Phone::from_hello(&hello("My phone"), 1).unwrap();
        let mut devices = Devices { phones: vec![phone.clone()], ..Devices::default() };
        assert!(finishing(&State::Fine, &devices));
        assert!(!finishing(&State::Off, &devices) && !finishing(&State::KeyGone, &devices));
        devices.skip_github = true;
        assert!(!finishing(&State::Fine, &devices));
        devices.skip_github = false;
        devices.on_github.push("a key from before it all started over".into());
        assert!(finishing(&State::Fine, &devices));
        devices.put_on_github(&phone.sign);
        assert!(!finishing(&State::Fine, &devices));
    }
}
