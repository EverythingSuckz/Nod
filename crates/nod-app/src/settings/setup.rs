use super::{samples, Ask, Page, Pending, SettingsView};
use crate::cli;
use crate::ui::controls::Severity;
use crate::ui::hello::hwnd_of;
use gpui_kit::{Context, Window};
use nod_core::devices::{Devices, Pc};
use nod_core::install::{self, GitConfig, Health, SystemRunner};
use nod_core::paths::Paths;
use nod_protocol::{hex, unhex};
use nod_windows::hello::{self, HelloError};
use nod_windows::pc_name;

pub type GitState = (Option<Health>, Option<String>);

pub fn ask_git(paths: &Paths) -> GitState {
    let Ok(git) = GitConfig::read(&SystemRunner) else { return (None, None) };
    (install::health(&git, paths).ok(), git.email().map(String::from))
}

impl SettingsView {
    pub(super) fn load_health(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        let key = self.devices.pc.as_ref().map(|pc| unhex(&pc.passkey).unwrap_or_default());
        cx.spawn(async move |this, cx| {
            let git = cx.background_executor().spawn(async move { ask_git(&paths) }).await;
            this.update(cx, |this, cx| {
                this.take_git(git);
                cx.notify();
            })?;
            // Windows takes much longer to look up a key than git does to answer.
            let (hello, key_gone) = cx
                .background_executor()
                .spawn(async move {
                    let gone = key.is_some_and(|key| hello::find(&key) == Err(HelloError::Missing));
                    (hello::is_set_up(), gone && !samples::asked("has-key"))
                })
                .await;
            this.update(cx, |this, cx| {
                (this.hello, this.key_gone) = (hello, key_gone);
                cx.notify();
            })
        })
        .detach();
    }

    pub(super) fn take_git(&mut self, (health, email): GitState) {
        (self.checked, self.health, self.email) = (true, health, email);
    }

    pub(super) fn work<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.reload();
                match result {
                    Ok(value) => done(this, value, cx),
                    Err(e) => this.say(Severity::Critical, format!("{e:#}.")),
                }
                this.load_health(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn turn_on(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        self.work(cx, move || cli::turn_on(&paths), Self::turned_on);
    }

    fn turned_on(&mut self, _: (), _: &mut Context<Self>) {
        self.health = Some(Health::Fine);
    }

    pub(super) fn turn_off(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        self.work(
            cx,
            move || cli::turn_off(&paths),
            |this, left_alone, _| {
                let mut said = "Git is back to how it was before Nod.".to_string();
                if !left_alone.is_empty() {
                    said.push_str(&format!(" Left alone, because you changed them since: {}.", left_alone.join(", ")));
                }
                this.say(Severity::Success, said);
            },
        );
    }

    pub(super) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.stop_phone_work();
        self.stop_signing_in(cx);
        let paths = self.paths.clone();
        self.work(cx, move || cli::start_over(&paths), Self::started_over);
    }

    fn started_over(&mut self, left_alone: Vec<String>, _: &mut Context<Self>) {
        self.page = Page::Home;
        self.health = Some(Health::NotInstalled);
        (self.key_gone, self.preview, self.copied, self.log_view) = (false, false, None, 0);
        (self.phone_later, self.setup_later) = (false, false);
        if !left_alone.is_empty() {
            self.say(
                Severity::Caution,
                format!("Git still has these, because you changed them since: {}.", left_alone.join(", ")),
            );
        }
    }

    pub(super) fn make_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hwnd) = hwnd_of(window) else { return };
        let (paths, handle) = (self.paths.clone(), hwnd.0 as u64);
        self.work(
            cx,
            move || {
                new_key(&paths, handle)?;
                install::refresh(&SystemRunner, &paths)
            },
            |this, (), _| this.key_gone = false,
        );
    }

    pub(super) fn set_up_pc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hwnd) = hwnd_of(window) else { return };
        let (paths, handle) = (self.paths.clone(), hwnd.0 as u64);
        self.work(
            cx,
            move || {
                new_key(&paths, handle)?;
                cli::turn_on(&paths)
            },
            Self::turned_on,
        );
    }
}

fn new_key(paths: &Paths, window: u64) -> anyhow::Result<()> {
    let name = pc_name();
    let made = hello::create(window, &name)?;
    Devices::change(paths, |devices| {
        devices.pc = Some(Pc { name, sign: made.public.line(), passkey: hex(&made.id) });
        Ok(())
    })?;
    let _ = hello::keep_only(&made.id);
    Ok(())
}

pub fn start_over_question() -> Ask {
    Ask::new(
        "Erase everything and start over?",
        "This PC's key, the linked phones, the settings and the activity are gone for good. Git goes back to how it was before Nod. Keys on GitHub stay there.",
        "Erase everything",
        Pending::StartOver,
    )
}

pub fn turn_off_question() -> Ask {
    Ask::new(
        "Stop using Nod?",
        "Git goes back to how it was before Nod. Your keys and linked phones stay, so you can turn it on again.",
        "Turn off",
        Pending::TurnOff,
    )
}
