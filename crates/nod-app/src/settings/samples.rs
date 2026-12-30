// Fixed states to take pictures of, named in NOD_SAMPLE with commas between them. Debug builds only.
use super::github::{Signing, Step, Task};
use super::phone::{PhoneState, Testing};
use super::update::Update;
use super::{setup, SettingsView};
use nod_core::devices::LeftBehind;
use nod_core::link::SharedLinking;
use nod_core::net::releases::Release;
use std::sync::Arc;

pub(crate) fn asked(name: &str) -> bool {
    cfg!(debug_assertions) && std::env::var("NOD_SAMPLE").is_ok_and(|names| names.split(',').any(|asked| asked == name))
}

fn signing() -> Option<Signing> {
    let code = |opened| Step::Code { code: "WDJB-MJHT".into(), opened };
    let remove = || {
        let keys = vec!["SHA256:one".into(), "SHA256:two".into()];
        Task::Remove(LeftBehind { device: "phone".into(), name: "Pixel 9".into(), keys })
    };
    let steps = [
        ("starting", Task::Add, Step::Starting),
        ("code", Task::Add, code(false)),
        ("opened", Task::Add, code(true)),
        ("adding", Task::Add, Step::Working),
        ("remove", remove(), code(false)),
        ("removing", remove(), Step::Working),
    ];
    let (_, task, step) = steps.into_iter().find(|(name, ..)| asked(name))?;
    Some(Signing { task, stop: Arc::default(), step })
}

fn linking() -> Option<PhoneState> {
    let (name, linking) = ("Pixel 9".to_string(), SharedLinking::default());
    let states = [
        (
            "linking",
            PhoneState::Offering { code: format!("nod2:{}", "A".repeat(360)), relays: 4, linking: linking.clone() },
        ),
        ("comparing", PhoneState::Comparing { name: name.clone(), number: "042917".into(), linking }),
        ("confirming", PhoneState::Confirming { name: name.clone() }),
        (
            "testing",
            PhoneState::Testing(Testing {
                id: String::new(),
                fresh: true,
                stop: Arc::default(),
                status: Arc::default(),
            }),
        ),
        ("linked", PhoneState::Linked { name }),
    ];
    states.into_iter().find(|(name, _)| asked(name)).map(|(_, state)| state)
}

fn update() -> Option<Update> {
    let release = Release { version: "0.2.0".into(), size: 0, sha256: String::new() };
    let states = [
        ("newest", Update::Newest),
        ("found", Update::Found(release.clone())),
        ("fetching", Update::Fetching(release.clone(), Arc::new(60.into()))),
        ("installing", Update::Installing(release)),
    ];
    states.into_iter().find(|(name, _)| asked(name)).map(|(_, state)| state)
}

impl SettingsView {
    pub(super) fn show_sample(&mut self) {
        if let Some(state) = update() {
            (self.update, self.can_replace) = (state, true);
        }
        self.signing = signing();
        if let Some(state) = linking() {
            self.phone = state;
        }
        self.guided = asked("end");
        self.phone_later = asked("later") || self.signing.is_some();
        self.setup_later = asked("put-off");
        self.preview = asked("preview");
        self.unfold = asked("open");
        if asked("turn-off") {
            self.dialog = Some(setup::turn_off_question());
        }
        if asked("erase") {
            self.dialog = Some(setup::start_over_question());
        }
    }
}
