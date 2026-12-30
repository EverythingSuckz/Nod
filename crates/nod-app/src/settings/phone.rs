use super::github::Task;
use super::steps::{Picture, Step};
use super::wording::short_month;
use super::SettingsView;
use crate::cli;
use crate::ui::controls::Severity;
use crate::ui::hello::{hwnd_of, request_hello};
use gpui_kit::{App, Context, Window};
use nod_core::install::{self, Health, SystemRunner};
use nod_core::link::{test_phone, LinkNews, Linking, SharedLinking};
use nod_core::prompt::{PhoneState as Reached, Status};
use nod_core::settings::relay_list;
use nod_windows::cred::CredentialManagerStore;
use nod_windows::pc_name;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use time::OffsetDateTime;
use windows::Security::Credentials::UI::UserConsentVerificationResult;

pub(super) const MAX_RELAY_CHARS: usize = 900;
const TURN: Duration = Duration::from_millis(300);

pub(super) struct Testing {
    pub id: String,
    pub fresh: bool,
    pub stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<Status>>,
}

impl Testing {
    pub fn is(&self, id: &str) -> bool {
        self.id == id
    }

    pub fn words(&self) -> &'static str {
        reached(&self.status.lock().unwrap())
    }
}

pub(super) enum PhoneState {
    Idle,
    Offering { code: String, relays: usize, linking: SharedLinking },
    Comparing { name: String, number: String, linking: SharedLinking },
    Confirming { name: String },
    Testing(Testing),
    Linked { name: String },
}

pub(super) fn spaced(code: &str) -> String {
    if code.len() == 6 && code.is_ascii() {
        format!("{} {}", &code[..3], &code[3..])
    } else {
        code.to_string()
    }
}

pub(super) fn linked_on(unix: u64) -> String {
    match OffsetDateTime::from_unix_timestamp(unix as i64) {
        Ok(when) => format!("{} {} {}", when.day(), short_month(when.month()), when.year()),
        Err(_) => String::new(),
    }
}

fn reached(status: &Status) -> &'static str {
    match status.phones.first() {
        Some((_, Reached::Seen)) => "On your phone. Approve it there",
        Some((_, Reached::Unreached)) => "Not reached yet. Is the phone online?",
        _ => "Ringing your phone",
    }
}

impl SettingsView {
    pub(super) fn other_relays(&self, cx: &App) -> bool {
        relay_list(&self.relay_box.read(cx).value()).map_or(true, |typed| typed != self.settings.relays)
    }

    pub(super) fn save_relays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.other_relays(cx) {
            return;
        }
        let typed = self.relay_box.read(cx).value();
        match relay_list(&typed) {
            Ok(relays) => {
                self.apply("relays", &relays.join(" "));
                if self.message.is_none() {
                    self.fill_boxes(window, cx);
                    self.say(
                        Severity::Success,
                        if relays.is_empty() {
                            "Using the relays Nod comes with."
                        } else {
                            "Saved. Linked phones learn the new list with the next request."
                        },
                    );
                }
            }
            Err(e) => self.say(Severity::Caution, format!("{e:#}.")),
        }
        cx.notify();
    }

    pub(super) fn start_linking(&mut self, cx: &mut Context<Self>) {
        let linking = Linking::start(&self.settings, &pc_name());
        let code = linking.invite.text();
        let shared = SharedLinking::new(linking);
        self.message = None;
        self.phone = PhoneState::Offering { code, relays: 0, linking: shared.clone() };
        cx.notify();
        cx.spawn(async move |this, cx| loop {
            let task = shared.clone();
            let news = cx.background_executor().spawn(async move { task.news(TURN) }).await;
            let Some(news) = news else { return };
            let carry_on = this.update(cx, |this, cx| {
                if !this.is_linking(&shared) {
                    return false;
                }
                if let Some(news) = news {
                    this.linking_news(news, cx);
                }
                true
            });
            if !matches!(carry_on, Ok(true)) {
                return;
            }
        })
        .detach();
    }

    fn is_linking(&self, shared: &SharedLinking) -> bool {
        matches!(&self.phone, PhoneState::Offering { linking, .. } | PhoneState::Comparing { linking, .. } if linking.is(shared))
    }

    fn linking_news(&mut self, news: LinkNews, cx: &mut Context<Self>) {
        match news {
            LinkNews::Relays(count) => {
                if let PhoneState::Offering { relays, .. } = &mut self.phone {
                    *relays = count;
                }
            }
            LinkNews::Answered { hello, number } => {
                if let PhoneState::Offering { linking, .. } = &self.phone {
                    self.phone = PhoneState::Comparing { name: hello.name, number, linking: linking.clone() };
                }
            }
            LinkNews::TwoPhones => {
                self.phone = PhoneState::Idle;
                self.say(
                    Severity::Critical,
                    "Two phones answered the same code, so neither was linked. Start again, and keep the code out of anyone else's sight.",
                );
            }
            LinkNews::Expired => {
                self.phone = PhoneState::Idle;
                self.say(Severity::Caution, "No phone answered within five minutes. Start again when you are ready.");
            }
        }
        cx.notify();
    }

    pub(super) fn stop_phone_work(&mut self) {
        match std::mem::replace(&mut self.phone, PhoneState::Idle) {
            PhoneState::Testing(testing) => testing.stop.store(true, Ordering::SeqCst),
            PhoneState::Offering { .. } | PhoneState::Comparing { .. } | PhoneState::Linked { .. } => {}
            other => self.phone = other,
        }
    }

    pub(super) fn answer_linking(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let next = next(self);
        match (&self.phone, yes) {
            (PhoneState::Comparing { .. }, true) => self.numbers_match(window, cx),
            (PhoneState::Comparing { .. }, false) => self.numbers_differ(),
            (PhoneState::Linked { .. }, true) => {
                self.stop_phone_work();
                match next {
                    Some(Next::TurnOn) => self.turn_on(cx),
                    Some(Next::GitHub) => self.sign_in(Task::Add, cx),
                    None => {}
                }
            }
            _ => self.stop_phone_work(),
        }
    }

    fn numbers_differ(&mut self) {
        self.stop_phone_work();
        self.say(
            Severity::Caution,
            "Nothing was linked, because the numbers did not match. Start again, and keep the code out of anyone else's sight.",
        );
    }

    // Linking a phone adds a way to approve commits, so Windows checks who is asking.
    fn numbers_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let PhoneState::Comparing { name, linking, .. } = &self.phone else { return };
        let (name, linking) = (name.clone(), linking.clone());
        let asked = match self.hello {
            false => None,
            true => {
                let asked = hwnd_of(window).and_then(|hwnd| request_hello(hwnd, "Let this phone approve commits").ok());
                if asked.is_none() {
                    self.stop_phone_work();
                    self.say(Severity::Critical, "Windows Hello could not start, so the phone was not linked.");
                    return;
                }
                asked
            }
        };
        self.phone = PhoneState::Confirming { name };
        self.message = None;
        cx.notify();
        let paths = self.paths.clone();
        cx.spawn(async move |this, cx| {
            let linked = cx
                .background_executor()
                .spawn(async move {
                    let sure =
                        asked.is_none_or(|asked| matches!(asked.join(), Ok(UserConsentVerificationResult::Verified)));
                    anyhow::ensure!(sure, "Windows Hello was not confirmed, so the phone was not linked");
                    let phone = linking.accept(&paths, &CredentialManagerStore, &pc_name())?;
                    install::refresh(&SystemRunner, &paths)?;
                    Ok(phone)
                })
                .await;
            this.update(cx, |this, cx| {
                this.phone = PhoneState::Idle;
                this.reload();
                match linked {
                    Ok(phone) => this.test(phone.id, true, cx),
                    Err(e) => this.say(Severity::Critical, format!("{e:#}.")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn start_test(&mut self, id: String, cx: &mut Context<Self>) {
        self.test(id, false, cx);
    }

    fn test(&mut self, id: String, fresh: bool, cx: &mut Context<Self>) {
        let (stop, status) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Status::default())));
        self.phone = PhoneState::Testing(Testing { id: id.clone(), fresh, stop: stop.clone(), status: status.clone() });
        self.message = None;
        cx.notify();
        let paths = self.paths.clone();
        let name = self.devices.phone(&id).map(|phone| phone.name.clone()).unwrap_or_default();
        let flag = stop.clone();
        let test = cx.background_executor().spawn(async move {
            let watch = move |now: &Status| *status.lock().unwrap() = now.clone();
            test_phone(&paths, &CredentialManagerStore, &id, &pc_name(), Some(&flag), Some(&watch), None)
        });
        cx.spawn(async move |this, cx| {
            let result = test.await;
            this.update(cx, |this, cx| {
                let mine = matches!(&this.phone, PhoneState::Testing(testing) if Arc::ptr_eq(&testing.stop, &stop));
                if mine {
                    this.phone = PhoneState::Idle;
                    match result {
                        Ok(()) if fresh && this.guided => {
                            if matches!(this.health, Some(Health::NotInstalled)) {
                                this.turn_on(cx);
                            }
                        }
                        Ok(()) if fresh => this.phone = PhoneState::Linked { name },
                        Ok(()) => {
                            this.say(Severity::Success, "Your phone signed the test commit, and the signature is good.")
                        }
                        Err(e) => this.say(Severity::Caution, format!("The test did not finish: {e:#}.")),
                    }
                }
                this.reload();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TURN).await;
            let testing = this.update(cx, |this, cx| {
                cx.notify();
                matches!(this.phone, PhoneState::Testing(_))
            });
            if !matches!(testing, Ok(true)) {
                return;
            }
        })
        .detach();
    }

    pub(super) fn unlink_phone(&mut self, id: String, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        self.work(
            cx,
            move || cli::unlink(&paths, &id),
            |this, phone, _| this.say(Severity::Success, format!("{} can no longer approve commits here.", phone.name)),
        );
    }
}

enum Next {
    TurnOn,
    GitHub,
}

fn next(view: &SettingsView) -> Option<Next> {
    if matches!(view.health, Some(Health::NotInstalled)) {
        return Some(Next::TurnOn);
    }
    let elsewhere = view.devices.skip_github && view.devices.on_github.is_empty();
    (!elsewhere && !view.devices.github_left().is_empty()).then_some(Next::GitHub)
}

pub(super) fn step(view: &SettingsView) -> Option<Step> {
    Some(match &view.phone {
        PhoneState::Offering { code, relays, .. } => Step::new("Scan this with the Nod app")
            .about("The code works once, for five minutes.")
            .picture(Picture::Scan(code.clone()))
            .busy(if *relays == 0 { "Connecting to the relays" } else { "Waiting for your phone" })
            .no("Cancel"),
        PhoneState::Comparing { name, number, .. } => Step::new("Is this the number on your phone?")
            .about(format!("Continue only if {name} shows exactly this."))
            .picture(Picture::Compare(number.clone()))
            .yes("Same number")
            .no("Different"),
        // Windows asks now, in a window of its own.
        PhoneState::Confirming { name } if view.guided => {
            Step::new(format!("Linking {name}")).busy("Waiting for Windows Hello")
        }
        PhoneState::Testing(testing) if testing.fresh => Step::new("Approve the test on your phone")
            .about("One test commit, to see that it works.")
            .busy(testing.words())
            .no("Not now"),
        PhoneState::Linked { name } => {
            let step = Step::new(format!("{name} can say yes now"));
            match next(view) {
                Some(Next::TurnOn) => {
                    step.about("Next, let git ask you before every commit.").yes("Turn on").no("Later")
                }
                Some(Next::GitHub) => step
                    .about("Sign in to GitHub, so its commits show as Verified too.")
                    .yes("Sign in to GitHub")
                    .no("Later"),
                None => step.about("The test commit came back signed.").no("Done"),
            }
        }
        PhoneState::Idle | PhoneState::Confirming { .. } | PhoneState::Testing(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_is_shown_in_two_groups() {
        assert_eq!(spaced("042917"), "042 917");
        assert_eq!(spaced("12"), "12");
    }

    #[test]
    fn the_day_it_was_linked_is_readable() {
        assert_eq!(linked_on(1_790_899_200), "2 Oct 2026");
    }

    #[test]
    fn a_test_says_how_far_it_got() {
        let at = |state| reached(&Status { phones: vec![("P".into(), state)], note: None });
        assert_eq!(at(Reached::Ringing), "Ringing your phone");
        assert_eq!(at(Reached::Seen), "On your phone. Approve it there");
        assert_eq!(reached(&Status::default()), "Ringing your phone");
    }
}
