use super::github;
use super::phone::{linked_on, PhoneState};
use super::{Ask, Page, Pending, SettingsView};
use crate::cli::{fingerprint, key_line};
use crate::ui::controls::{
    accent_button, busy_label, button, caption, danger_button, icons, settings_card, side, standing, Severity,
};
use crate::ui::theme::Theme;
use gpui_kit::{div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, SharedString, Window};
use gpui_kit_winui::{SettingsCard, SettingsExpander};
use nod_core::devices::{Devices, Phone};

const GITHUB_KEYS: &str = "https://github.com/settings/ssh/new";

impl SettingsView {
    pub(super) fn link_a_phone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guided {
            self.go(Page::Devices, window, cx);
        }
        self.start_linking(cx);
    }

    fn copy_key(&mut self, line: &str, name: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(key_line(line, name)));
        self.copied = Some(line.to_string());
        cx.notify();
    }

    pub(super) fn put_on_github(&mut self, line: &str, cx: &mut Context<Self>) {
        let kept = Devices::change(&self.paths, |devices| {
            devices.put_on_github(line);
            Ok(())
        });
        self.copied = None;
        self.reload();
        if let Err(e) = kept {
            self.say(Severity::Critical, format!("That was not saved. {e:#}."));
        }
        cx.notify();
    }
}

pub fn pc_standing(view: &SettingsView) -> (Severity, &'static str) {
    if view.key_gone {
        (Severity::Critical, "Its key is gone")
    } else {
        (Severity::Success, "Ready, with Windows Hello")
    }
}

pub fn phone_standing(phone: &Phone) -> (Severity, &'static str) {
    if phone.works {
        (Severity::Success, "Ready")
    } else {
        (Severity::Caution, "Not tested yet")
    }
}

fn by_hand(view: &SettingsView, index: usize, name: &str, line: &str, cx: &mut Context<SettingsView>) -> Div {
    let (name, line) = (name.to_string(), line.to_string());
    let copied = view.copied.as_ref() == Some(&line);
    let there = {
        let line = line.clone();
        cx.listener(move |this: &mut SettingsView, _: &gpui_kit::ClickEvent, _, cx| this.put_on_github(&line, cx))
    };
    let add = cx.listener(move |this: &mut SettingsView, _: &gpui_kit::ClickEvent, _, cx| {
        this.copy_key(&line, &name, cx);
        cx.open_url(GITHUB_KEYS);
    });
    if copied {
        side()
            .child(button(("add", index), "Open GitHub again").on_click(add))
            .child(accent_button(("there", index), "I added it").on_click(there))
    } else {
        side().child(button(("add", index), "Add by hand").on_click(add))
    }
}

struct Key<'a> {
    index: usize,
    about: &'static str,
    name: String,
    line: &'a str,
}

fn key_card(view: &SettingsView, key: Key, t: Theme, cx: &mut Context<SettingsView>) -> SettingsCard {
    let Key { index, about, name, line } = key;
    let there = view.devices.is_on_github(line);
    let copied = view.copied.as_deref() == Some(line);
    let words: SharedString = if copied && !there {
        "Copied. On GitHub, choose Signing Key as the key type, paste it and save.".into()
    } else {
        fingerprint(line).into()
    };
    let key = SettingsCard::new(("key", index)).header(about).description(words);
    if !there {
        return key.child(by_hand(view, index, &name, line, cx));
    }
    let show = github::show_button(("show", index), line, t);
    let line = line.to_string();
    let copy = button(("copy", index), if copied { "Copied" } else { "Copy" })
        .on_click(cx.listener(move |this, _, _, cx| this.copy_key(&line, &name, cx)));
    let buttons = div().flex().gap_2().child(show).child(copy);
    key.child(side().child(standing(Severity::Success, "On GitHub", t)).child(buttons))
}

fn pc_card(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> AnyElement {
    let make = |label, cx: &mut Context<SettingsView>| {
        accent_button("make-key", label).on_click(cx.listener(|this, _, window, cx| this.make_key(window, cx)))
    };
    let Some(pc) = &view.devices.pc else {
        let words = "Make a key that stays inside this PC. Windows Hello asks each time it is used.";
        let end = match (view.busy, view.hello) {
            (true, _) => busy_label("Working", t).into_any_element(),
            (_, true) => make("Make a key", cx).into_any_element(),
            (_, false) => standing(Severity::Caution, "Windows Hello is not set up", t).into_any_element(),
        };
        return settings_card(icons::PC, "This PC", words).child(end).into_any_element();
    };
    let (severity, words) = pc_standing(view);
    let state = standing(severity, words, t);
    if view.key_gone {
        let end = if view.busy {
            busy_label("Working", t).into_any_element()
        } else {
            make("Make a new key", cx).into_any_element()
        };
        let card = settings_card(icons::PC, pc.name.clone(), "This PC");
        return card.child(side().child(state).child(end)).into_any_element();
    }
    let key = Key { index: 0, about: "Signing key", name: pc.name.clone(), line: &pc.sign };
    let email = view.email.as_ref().map(|email| {
        SettingsCard::new("email")
            .header(SharedString::from(format!("Your commits are from {email}")))
            .description("GitHub shows Verified only if your account there has this address.")
    });
    SettingsExpander::new("this-pc")
        .icon(icons::PC)
        .header(SharedString::from(pc.name.clone()))
        .description("This PC")
        .child(state)
        .item(key_card(view, key, t, cx))
        .items(email)
        .default_expanded(view.unfold)
        .into_any_element()
}

fn phone_card(
    view: &SettingsView,
    index: usize,
    phone: &Phone,
    t: Theme,
    cx: &mut Context<SettingsView>,
) -> SettingsExpander {
    let testing = match &view.phone {
        PhoneState::Testing(testing) if !testing.fresh => Some(testing),
        _ => None,
    };
    let send = |cx: &mut Context<SettingsView>| {
        let id = phone.id.clone();
        button(("test", index), "Send a test").on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.start_test(id.clone(), cx)
        }))
    };
    let (severity, words) = phone_standing(phone);
    let end = if view.busy {
        busy_label("Working", t)
    } else if let Some(testing) = testing.filter(|testing| testing.is(&phone.id)) {
        let stop = button("test-stop", "Stop").on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.stop_phone_work();
            cx.notify();
        }));
        side().child(busy_label(testing.words(), t)).child(stop)
    } else {
        let untested = (!phone.works && testing.is_none()).then(|| send(cx));
        side().child(standing(severity, words, t)).children(untested)
    };
    let at = index * 2 + 1;
    let single = Key { index: at, about: "Key for single commits", name: phone.name.clone(), line: &phone.sign };
    let batch =
        Key { index: at + 1, about: "Key for batches", name: format!("{} (batches)", phone.name), line: &phone.batch };
    let idle = testing.is_none() && !view.busy;
    let test = (phone.works && idle).then(|| {
        SettingsCard::new("try").header("Try it").description("Sends one test commit to the phone.").child(send(cx))
    });
    let unlink = {
        let (id, name) = (phone.id.clone(), phone.name.clone());
        let unlink = danger_button(("unlink", index), "Unlink", t).on_click(cx.listener(move |this, _, _, cx| {
            let ask = Ask::new(
                "Unlink this phone?",
                format!("{name} will no longer be able to approve commits on this PC. You can link it again later."),
                "Unlink",
                Pending::Unlink { id: id.clone() },
            );
            this.ask(ask, cx)
        }));
        let words = "It can then no longer say yes on this PC.";
        idle.then(|| SettingsCard::new("unlink").header("Unlink this phone").description(words).child(unlink))
    };
    SettingsExpander::new(SharedString::from(format!("phone-{}", phone.id)))
        .icon(icons::PHONE)
        .header(SharedString::from(phone.name.clone()))
        .description(SharedString::from(format!("Linked on {}", linked_on(phone.linked_at))))
        .child(end)
        .items([key_card(view, single, t, cx), key_card(view, batch, t, cx)])
        .items(test)
        .items(unlink)
        .default_expanded(view.unfold)
}

pub fn render(view: &mut SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let offer = github::offer(view, !view.devices.phones.is_empty(), t, cx);
    let left = github::left_behind(view, t, cx);
    let mut page = div()
        .flex()
        .flex_col()
        .gap_1()
        .children(left.into_iter().map(|bar| div().pb_1().child(bar)))
        .children(offer)
        .child(pc_card(view, t, cx));
    for (index, phone) in view.devices.phones.iter().enumerate() {
        page = page.child(phone_card(view, index, phone, t, cx));
    }
    let first = view.devices.phones.is_empty();
    let (title, about) = if first {
        ("Your phone", "Say yes from anywhere, on any network.")
    } else {
        ("Another phone", "Every linked phone rings, and the first answer counts.")
    };
    let start = cx.listener(|this: &mut SettingsView, _: &gpui_kit::ClickEvent, _, cx| this.start_linking(cx));
    let link = match &view.phone {
        PhoneState::Confirming { .. } => Some(busy_label("Waiting for Windows Hello", t).into_any_element()),
        PhoneState::Testing(testing) if !testing.fresh => None,
        _ if view.busy => None,
        _ if first => Some(accent_button("link", "Link a phone").on_click(start).into_any_element()),
        _ => Some(button("link", "Link a phone").on_click(start).into_any_element()),
    };
    let no_email = (view.checked && view.email.is_none()).then(|| {
        caption("Git has no email address set. GitHub shows Verified only for an address of your account there.", t)
    });
    page.child(settings_card(icons::ADD, title, about).children(link)).children(no_email.map(|words| words.pt(px(4.))))
}
