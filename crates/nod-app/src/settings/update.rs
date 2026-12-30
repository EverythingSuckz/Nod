use super::SettingsView;
use crate::ui::controls::{accent_button, busy_label, button, icons, settings_card, side, Severity};
use crate::ui::theme::Theme;
use anyhow::{ensure, Context as _, Result};
use gpui_kit::{prelude::*, px, AnyElement, Context};
use gpui_kit_winui::{ProgressBar, SettingsCard};
use nod_core::asked;
use nod_core::net::releases::{Release, REPOSITORY};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");
const DRAW: Duration = Duration::from_millis(100);
const LET_GO: Duration = Duration::from_millis(500);
const TRIES: usize = 20;

#[derive(Clone, Debug, Default)]
pub(super) enum Update {
    #[default]
    Unknown,
    Looking,
    Newest,
    Found(Release),
    Fetching(Release, Arc<AtomicU8>),
    Installing(Release),
}

// Only a copy that the setup installed can be replaced by it.
pub(super) fn installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("unins000.exe").exists())
}

pub(super) fn install(setup: &Path) -> Result<()> {
    let mut setup = Command::new(setup);
    // This program let go of its console, so it has none to pass on.
    setup.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let started = setup.args(["/SILENT", "/NORESTART", "/reopen=yes"]).spawn();
    // The setup closes this program, so it only gets past here when that did not work.
    started.and_then(|mut setup| setup.wait()).context("Windows did not start the setup")?;
    anyhow::bail!("The setup stopped before it was done")
}

impl SettingsView {
    pub(super) fn look_for_update(&mut self, asked: bool, cx: &mut Context<Self>) {
        if !matches!(self.update, Update::Unknown | Update::Newest) {
            return;
        }
        self.update = Update::Looking;
        cx.notify();
        let releases = self.releases.clone();
        let look = cx.background_executor().spawn(async move { releases.newer(VERSION) });
        cx.spawn(async move |this, cx| {
            let found = look.await;
            this.update(cx, |this, cx| {
                this.update = match found {
                    Ok(Some(release)) => Update::Found(release),
                    Ok(None) => Update::Newest,
                    Err(e) => {
                        if asked {
                            this.say(Severity::Caution, format!("{e:#}."));
                        }
                        Update::Unknown
                    }
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn get_update(&mut self, cx: &mut Context<Self>) {
        let Update::Found(release) = &self.update else { return };
        if !self.can_replace {
            cx.open_url(&format!("{REPOSITORY}/releases/latest"));
            return;
        }
        let (release, percent) = (release.clone(), Arc::new(AtomicU8::new(0)));
        self.update = Update::Fetching(release.clone(), percent.clone());
        self.message = None;
        cx.notify();
        self.draw_while_fetching(cx);
        let (releases, paths, wanted) = (self.releases.clone(), self.paths.clone(), release.clone());
        let fetch = cx.background_executor().spawn(async move {
            let setup = releases.fetch(&wanted, &paths.update_dir(), |done| percent.store(done, Ordering::Relaxed))?;
            ensure!(!asked::waiting(&paths), "Answer the commit that is waiting first");
            anyhow::Ok(setup)
        });
        let install = self.install.clone();
        cx.spawn(async move |this, cx| {
            let work = async {
                let setup = fetch.await?;
                this.update(cx, |this, cx| {
                    this.update = Update::Installing(release.clone());
                    cx.notify();
                })?;
                cx.background_executor().spawn(async move { install(&setup) }).await
            };
            let Err(e) = work.await else { return };
            this.update(cx, |this, cx| {
                this.update = Update::Found(release);
                this.say(Severity::Critical, format!("Nod was not updated. {e:#}."));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn draw_while_fetching(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(DRAW).await;
            let going = this.update(cx, |this, cx| {
                cx.notify();
                matches!(this.update, Update::Fetching(..))
            });
            if !going.unwrap_or(false) {
                return;
            }
        })
        .detach();
    }

    // The setup stays behind after an update, and is still in use for a moment when it opens Nod.
    pub(super) fn after_update(&mut self, cx: &mut Context<Self>) {
        let files = std::fs::read_dir(self.paths.update_dir()).into_iter().flatten().flatten();
        let left: Vec<PathBuf> = files.map(|file| file.path()).collect();
        if left.iter().any(|file| file.ends_with(Release::file_name(VERSION))) {
            self.say(Severity::Success, format!("Nod is now {VERSION}."));
        }
        cx.background_executor()
            .spawn(async move {
                for file in left {
                    for _ in 0..TRIES {
                        if std::fs::remove_file(&file).is_ok() {
                            break;
                        }
                        std::thread::sleep(LET_GO);
                    }
                }
            })
            .detach();
    }
}

fn action(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> AnyElement {
    let get = if view.can_replace { "Update" } else { "Open GitHub" };
    match &view.update {
        Update::Unknown | Update::Newest => button("look", "Check now")
            .on_click(cx.listener(|this, _, _, cx| this.look_for_update(true, cx)))
            .into_any_element(),
        Update::Looking => busy_label("Looking", t).into_any_element(),
        Update::Found(_) => {
            accent_button("get", get).on_click(cx.listener(|this, _, _, cx| this.get_update(cx))).into_any_element()
        }
        Update::Fetching(_, percent) => {
            let bar = ProgressBar::new("percent").value(percent.load(Ordering::Relaxed).into());
            side().w(px(160.)).child(bar).into_any_element()
        }
        Update::Installing(_) => busy_label("Installing", t).into_any_element(),
    }
}

fn words(update: &Update) -> String {
    match update {
        Update::Unknown | Update::Looking => format!("You have Nod {VERSION}."),
        Update::Newest => "You have the newest Nod.".into(),
        Update::Found(release) => format!("Nod {} is out", release.version),
        Update::Fetching(release, _) => format!("Downloading Nod {}", release.version),
        Update::Installing(release) => format!("Installing Nod {}", release.version),
    }
}

pub(super) fn card(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> SettingsCard {
    settings_card(icons::UPDATE, "Updates", words(&view.update)).child(action(view, t, cx))
}

pub(super) fn news(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Option<SettingsCard> {
    let quiet = matches!(view.update, Update::Unknown | Update::Looking | Update::Newest);
    let card = || settings_card(icons::UPDATE, words(&view.update), format!("You have {VERSION}."));
    (!quiet).then(|| card().child(action(view, t, cx)))
}
