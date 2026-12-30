use super::{steps, Page, SettingsView};
use crate::cli::fingerprint;
use crate::ui::controls::{button, icons, settings_card, side, Severity};
use crate::ui::theme::Theme;
use anyhow::Result;
use gpui_kit::{prelude::*, px, svg, ClipboardItem, Context, ElementId, SharedString, Svg};
use gpui_kit_winui::{Button, ButtonVariants as _, InfoBar, InfoBarSeverity, SettingsCard};
use nod_core::devices::{Devices, LeftBehind};
use nod_core::net::github::{GitHub, Token, PAGE};
use nod_core::paths::Paths;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const KEYS: &str = "https://github.com/settings/keys";
const OPEN: &str = "Copy and open GitHub";

#[derive(Clone)]
pub(super) enum Task {
    Add,
    Remove(LeftBehind),
}

impl Task {
    fn done(&self, count: usize) -> String {
        match (self, count) {
            (Task::Add, 0) => "Nothing had to be added. GitHub knew all your keys already.".into(),
            (Task::Add, 1) => "Added 1 key to GitHub. It now knows every device you sign with.".into(),
            (Task::Add, many) => format!("Added {many} keys to GitHub. It now knows every device you sign with."),
            (Task::Remove(left), 0) => format!("GitHub no longer had the keys of {}.", whose(left)),
            (Task::Remove(left), count) => format!("Removed {} of {} from GitHub.", keys(count), whose(left)),
        }
    }
}

fn keys(count: usize) -> String {
    if count == 1 {
        "1 key".into()
    } else {
        format!("{count} keys")
    }
}

fn whose(left: &LeftBehind) -> &str {
    if left.name.is_empty() {
        "an unlinked device"
    } else {
        &left.name
    }
}

pub(super) struct Signing {
    pub task: Task,
    pub stop: Arc<AtomicBool>,
    pub step: Step,
}

pub(super) enum Step {
    Starting,
    Code { code: String, opened: bool },
    Working,
}

fn add(github: &GitHub, token: &Token, paths: &Paths) -> Result<usize> {
    let devices = Devices::load(paths)?;
    let left: Vec<_> = devices.github_left().into_iter().map(|(name, line)| (name, line.to_string())).collect();
    let mut there = Vec::new();
    let result = github.add(token, &left, |line| there.push(line.to_string()));
    Devices::change(paths, |devices| {
        there.iter().for_each(|line| devices.put_on_github(line));
        Ok(())
    })?;
    result
}

fn remove(github: &GitHub, token: &Token, paths: &Paths, device: &str) -> Result<usize> {
    let left = Devices::load(paths)?.left_behind().into_iter().find(|left| left.device == device);
    let mut gone = Vec::new();
    let result =
        github.remove(token, &left.map(|left| left.keys).unwrap_or_default(), |key| gone.push(key.to_string()));
    Devices::change(paths, |devices| {
        gone.iter().for_each(|key| devices.take_off_github(key));
        Ok(())
    })?;
    result
}

impl SettingsView {
    pub(super) fn sign_in(&mut self, task: Task, cx: &mut Context<Self>) {
        if self.signing.is_some() {
            return;
        }
        let github = self.github.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.signing = Some(Signing { task: task.clone(), stop: stop.clone(), step: Step::Starting });
        self.message = None;
        self.copied = None;
        cx.notify();
        let paths = self.paths.clone();
        cx.spawn(async move |this, cx| {
            let work = async {
                let ask = github.clone();
                let sign_in = cx.background_executor().spawn(async move { ask.start() }).await?;
                let step = Step::Code { code: sign_in.code.clone(), opened: false };
                this.update(cx, |this, cx| this.signing_at(&stop, step, cx))?;
                let (ask, flag) = (github.clone(), stop.clone());
                let token = cx.background_executor().spawn(async move { ask.wait(sign_in, &flag) }).await?;
                let Some(token) = token else { return anyhow::Ok(None) };
                this.update(cx, |this, cx| this.signing_at(&stop, Step::Working, cx))?;
                let task = task.clone();
                let work = move || match &task {
                    Task::Add => add(&github, &token, &paths),
                    Task::Remove(left) => remove(&github, &token, &paths, &left.device),
                };
                cx.background_executor().spawn(async move { work().map(Some) }).await
            };
            let result = work.await;
            this.update(cx, |this, cx| {
                if this.signing.take_if(|signing| Arc::ptr_eq(&signing.stop, &stop)).is_none() {
                    return;
                }
                this.reload();
                match result {
                    Ok(Some(_)) if this.guided => {}
                    Ok(Some(count)) => this.say(Severity::Success, task.done(count)),
                    Ok(None) => {}
                    Err(e) => this.say(Severity::Caution, format!("{e:#}.")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn signing_at(&mut self, stop: &Arc<AtomicBool>, step: Step, cx: &mut Context<Self>) {
        if let Some(signing) = self.signing.as_mut().filter(|signing| Arc::ptr_eq(&signing.stop, stop)) {
            signing.step = step;
            cx.notify();
        }
    }

    pub(super) fn stop_signing_in(&mut self, cx: &mut Context<Self>) {
        if let Some(signing) = self.signing.take() {
            signing.stop.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    // Once GitHub is changing the keys there is nothing left to cancel.
    pub(super) fn cancel_signing_in(&mut self, cx: &mut Context<Self>) {
        if !matches!(&self.signing, Some(Signing { step: Step::Working, .. })) {
            self.stop_signing_in(cx);
        }
    }

    pub(super) fn skip_github(&mut self, cx: &mut Context<Self>) {
        let kept = Devices::change(&self.paths, |devices| {
            devices.skip_github = true;
            Ok(())
        });
        self.reload();
        match kept {
            Ok(()) if self.guided => self.message = None,
            Ok(()) => self.say(Severity::Success, "Left for later. Signing in to GitHub stays on the Devices page."),
            Err(e) => self.say(Severity::Critical, format!("That was not saved. {e:#}.")),
        }
        cx.notify();
    }

    pub(super) fn leave_on_github(&mut self, device: &str, cx: &mut Context<Self>) {
        let kept = Devices::change(&self.paths, |devices| {
            devices.leave_on_github(device);
            Ok(())
        });
        self.reload();
        if let Err(e) = kept {
            self.say(Severity::Critical, format!("That was not saved. {e:#}."));
        }
        cx.notify();
    }

    fn open_github(&mut self, cx: &mut Context<Self>) {
        let Some(Signing { step: Step::Code { code, opened }, .. }) = &mut self.signing else { return };
        *opened = true;
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
        cx.open_url(PAGE);
        cx.notify();
    }
}

fn mark(main: bool, t: Theme) -> Svg {
    svg().path("github").size(px(16.)).flex_shrink_0().text_color(if main { t.on_accent } else { t.text })
}

// GitHub has one page for all keys. The browser goes to the text named here and marks it.
fn page_of(line: &str) -> String {
    let mut page = format!("{KEYS}#:~:text=");
    for byte in fingerprint(line).bytes() {
        match byte.is_ascii_alphanumeric() {
            true => page.push(byte.into()),
            false => page.push_str(&format!("%{byte:02X}")),
        }
    }
    page
}

pub(super) fn show_button(id: impl Into<ElementId>, line: &str, t: Theme) -> Button {
    Button::new(id)
        .flex_none()
        .child(mark(false, t))
        .tooltip("Show on GitHub")
        .accessibility_label("Show on GitHub")
        .navigate_uri(page_of(line))
}

pub(super) fn github_button(id: impl Into<ElementId>, label: &'static str, main: bool, t: Theme) -> Button {
    let button = Button::new(id).flex_none().accessibility_label(label).child(mark(main, t)).child(label);
    if main {
        button.accent()
    } else {
        button
    }
}

pub(super) fn sign_in_button(main: bool, t: Theme, cx: &mut Context<SettingsView>) -> Button {
    github_button("sign-in", "Sign in to GitHub", main, t)
        .on_click(cx.listener(|this, _, _, cx| this.sign_in(Task::Add, cx)))
}

pub(super) fn left_behind(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Vec<InfoBar> {
    let left = view.devices.left_behind();
    let bars = left.into_iter().enumerate().map(|(index, left)| {
        let one = left.keys.len() == 1;
        let them = if one { "it" } else { "them" };
        let count = keys(left.keys.len());
        let (title, words) = if left.is_pc() {
            let old = if one { "an old key".to_string() } else { format!("{} old keys", left.keys.len()) };
            let title = format!("{} has {old} on GitHub", left.name);
            (title, format!("Nothing signs with {them} any more. You can remove {them}."))
        } else {
            let title = match left.name.is_empty() {
                true => format!("An unlinked device still has {count} on GitHub"),
                false => format!("{} still has {count} on GitHub", left.name),
            };
            (title, format!("Remove {them}, unless you will link the phone again."))
        };
        let device = left.device.clone();
        let leave = cx.listener(move |this, _, _, cx| this.leave_on_github(&device, cx));
        let remove = github_button(("remove", index), "Remove from GitHub", false, t)
            .on_click(cx.listener(move |this, _, _, cx| this.sign_in(Task::Remove(left.clone()), cx)));
        InfoBar::new(("left", index))
            .severity(InfoBarSeverity::Warning)
            .title(title)
            .message(words)
            .action(remove)
            .on_close(leave)
    });
    bars.collect()
}

pub(super) fn offer(view: &SettingsView, main: bool, t: Theme, cx: &mut Context<SettingsView>) -> Option<SettingsCard> {
    let left = view.devices.github_left();
    let (title, words): (_, SharedString) = match &left[..] {
        [] => return None,
        [(name, _)] => (format!("The key of {name} is not on GitHub yet"), "Sign in once and Nod adds it.".into()),
        many => (format!("{} keys are not on GitHub yet", many.len()), "Sign in once and Nod adds them.".into()),
    };
    let skip = (view.page == Page::Home)
        .then(|| button("skip-github", "Not now").on_click(cx.listener(|this, _, _, cx| this.skip_github(cx))));
    let start = sign_in_button(main, t, cx);
    Some(settings_card(icons::KEY, title, words).child(side().children(skip).child(start)))
}

pub(super) fn open_button(label: &'static str, t: Theme, cx: &mut Context<SettingsView>) -> Button {
    github_button("sign-in-open", label, label == OPEN, t).on_click(cx.listener(|this, _, _, cx| this.open_github(cx)))
}

pub(super) fn step(view: &SettingsView) -> Option<steps::Step> {
    let Signing { task, step, .. } = view.signing.as_ref()?;
    Some(match step {
        Step::Starting => steps::Step::new("Signing in to GitHub").busy("Asking GitHub for a code").no("Cancel"),
        Step::Code { code, opened } => {
            let about = match task {
                Task::Add => "Nod then adds your keys and forgets the sign-in.".to_string(),
                Task::Remove(left) => {
                    format!("Nod then removes {} of {} and forgets the sign-in.", keys(left.keys.len()), whose(left))
                }
            };
            let step = steps::Step::new("Enter this code on GitHub").about(about).no("Cancel");
            let step = step.picture(steps::Picture::Enter(code.clone()));
            match opened {
                true => steps::Step { open_github: Some("Open GitHub again"), ..step }
                    .busy("Copied. Waiting for you on GitHub"),
                false => steps::Step { open_github: Some(OPEN), ..step },
            }
        }
        Step::Working => {
            let words = if matches!(task, Task::Add) { "Adding your keys" } else { "Removing the keys" };
            steps::Step::new("Signed in to GitHub").busy(words)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_found_on_the_page_by_its_fingerprint() {
        let line = nod_core::devices::Phone::from_hello(&nod_core::testing::hello("My phone"), 1).unwrap().sign;
        let page = page_of(&line);
        let text = page.strip_prefix("https://github.com/settings/keys#:~:text=").unwrap();
        assert!(text.starts_with("SHA256%3A") && !text.contains(['+', '/', ':']));
        assert_eq!(text.replace("%3A", ":").replace("%2B", "+").replace("%2F", "/"), fingerprint(&line));
    }
}
