mod activity;
mod appearance;
mod devices;
mod github;
mod guide;
mod home;
mod opened;
mod options;
mod phone;
mod record;
pub(crate) mod samples;
mod setup;
mod steps;
mod update;
mod wording;

use crate::ui::controls::{icons, info_bar, logo, title, Reveal, Severity};
use crate::ui::theme::{frame, Theme, BAR_HEIGHT};
use crate::ui::winui;
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::{
    div, prelude::*, px, size, App, Bounds, Context, Div, Entity, FocusHandle, KeyDownEvent, MouseButton,
    NavigationDirection, ScrollHandle, SharedString, Window, WindowBounds, WindowOptions,
};
use gpui_kit_winui::{
    ContentDialog, ContentDialogButton, ContentDialogClosed, ContentDialogResult, ContentDialogState, Date, Frame,
    FrameState, NavItem, NavigationTransition, NavigationView, NumberBoxChanged, NumberBoxState, ScrollViewer, TextBox,
    TitleBar,
};
use nod_core::audit::{AuditLog, Record, Stamp};
use nod_core::batch::{Batches, Open};
use nod_core::devices::Devices;
use nod_core::install::Health;
use nod_core::net::github::GitHub;
use nod_core::net::releases::Releases;
use nod_core::now;
use nod_core::paths::Paths;
use nod_core::settings::{Settings, LIMIT_RANGE};
use nod_windows::hello;
use opened::Depth;
use std::cmp::Ordering;
use std::path::Path;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};

const WINDOW_TITLE: &str = "Nod";
const DIALOG_ARM_MS: u128 = 400;
const FOLLOW: Duration = Duration::from_secs(2);
// How long the window may wait for git, so that it opens with the answer in it.
const GIT_WAIT: Duration = Duration::from_millis(150);
const LIMIT_STEP: f64 = 10.;

// A click carried over from the button that opened the dialog must not confirm it.
fn dialog_armed(open_ms: u128) -> bool {
    open_ms >= DIALOG_ARM_MS
}

#[derive(Clone)]
pub(super) enum Pending {
    TurnOff,
    Unlink { id: String },
    StartOver,
}

pub(super) struct Ask {
    title: SharedString,
    body: SharedString,
    action: &'static str,
    pending: Pending,
    opened: Instant,
    answered: bool,
}

impl Ask {
    pub fn new(title: &'static str, body: impl Into<SharedString>, action: &'static str, pending: Pending) -> Self {
        Self { title: title.into(), body: body.into(), action, pending, opened: Instant::now(), answered: false }
    }
}

const COLUMN: f32 = 1064.;
const GUIDE_EDGE: f32 = 72.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Home,
    Devices,
    Activity,
    Settings,
}

// Settings comes last: Windows 11 puts it at the foot of the menu.
const PAGES: [(Page, &str); 4] = [
    (Page::Home, icons::HOME),
    (Page::Devices, icons::DEVICES),
    (Page::Activity, icons::HISTORY),
    (Page::Settings, icons::SETTINGS),
];

impl Page {
    fn parse(name: &str) -> Page {
        match name {
            "devices" => Page::Devices,
            "activity" => Page::Activity,
            "settings" => Page::Settings,
            _ => Page::Home,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Page::Home => "home",
            Page::Devices => "devices",
            Page::Activity => "activity",
            Page::Settings => "settings",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Devices => "Devices",
            Page::Activity => "Activity",
            Page::Settings => "Settings",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Page(Page),
    Guide(guide::Stage),
    Commit,
    Changes,
}

impl Place {
    fn depth(self) -> usize {
        match self {
            Place::Guide(_) | Place::Page(_) => 0,
            Place::Commit => 1,
            Place::Changes => 2,
        }
    }
}

#[derive(Clone)]
struct Shown {
    place: Place,
    scroll: ScrollHandle,
}

impl Shown {
    fn new(place: Place) -> Self {
        Self { place, scroll: ScrollHandle::new() }
    }
}

pub(super) type Knock = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub(super) type Install = Arc<dyn Fn(&Path) -> anyhow::Result<()> + Send + Sync>;

pub struct SettingsView {
    paths: Paths,
    page: Page,
    settings: Settings,
    devices: Devices,
    hello: bool,
    key_gone: bool,
    message: Option<(Severity, SharedString)>,
    // Still read while the message slides away.
    last_message: Option<(Severity, SharedString)>,
    busy: bool,
    dialog: Option<Ask>,
    dialog_state: Entity<ContentDialogState>,
    pop_up: Entity<ContentDialogState>,
    asked: Option<steps::Step>,
    focus: FocusHandle,
    records: Vec<Rc<Record>>,
    opened: Option<opened::Opened>,
    depth: Option<opened::Depth>,
    records_at: Option<Stamp>,
    log: activity::Log,
    log_view: usize,
    log_day: Option<Date>,
    search: Entity<InputState>,
    batch: Option<Open>,
    checked: bool,
    health: Option<Health>,
    email: Option<String>,
    framed: Option<bool>,
    pane_open: bool,
    frame: Entity<FrameState<Shown>>,
    phone: phone::PhoneState,
    relay_box: Entity<InputState>,
    limit_box: Entity<NumberBoxState>,
    copied: Option<String>,
    unfold: bool,
    knock: Knock,
    github: Arc<GitHub>,
    signing: Option<github::Signing>,
    releases: Arc<Releases>,
    install: Install,
    can_replace: bool,
    update: update::Update,
    guided: bool,
    phone_later: bool,
    setup_later: bool,
    preview: bool,
}

impl SettingsView {
    fn new(paths: Paths, page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let relay_box = cx.new(|cx| {
            TextBox::state(window, cx)
                .placeholder("wss://relay.example.com")
                .validate(|text, _| text.chars().count() <= phone::MAX_RELAY_CHARS)
        });
        cx.subscribe_in(&relay_box, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => this.save_relays(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        let limit_box = cx.new(|cx| {
            let (from, to) = (*LIMIT_RANGE.start() as f64, *LIMIT_RANGE.end() as f64);
            NumberBoxState::new(window, cx).range(from, to).small_change(LIMIT_STEP).rounding(1., 0)
        });
        cx.subscribe_in(&limit_box, window, |this, _, event: &NumberBoxChanged, window, cx| {
            if event.0.is_nan() {
                this.fill_boxes(window, cx);
            } else if event.0 as u64 != this.settings.limit_secs {
                this.choose("limit_secs", (event.0 as u64).to_string(), cx);
            }
        })
        .detach();
        let dialog_state = cx.new(ContentDialogState::new);
        cx.subscribe_in(&dialog_state, window, |this, _, event: &ContentDialogClosed, _, cx| {
            this.answer(event.result == ContentDialogResult::Primary, cx);
        })
        .detach();
        let pop_up = cx.new(ContentDialogState::new);
        cx.subscribe_in(&pop_up, window, |this, _, event: &ContentDialogClosed, window, cx| {
            this.answer_step(event.result == ContentDialogResult::Primary, window, cx);
        })
        .detach();
        let mut view = Self {
            paths,
            page,
            settings: Settings::default(),
            devices: Devices::default(),
            hello: hello::is_set_up(),
            key_gone: false,
            message: None,
            last_message: None,
            busy: false,
            dialog: None,
            dialog_state,
            pop_up,
            asked: None,
            focus: cx.focus_handle(),
            records: Vec::new(),
            opened: None,
            depth: None,
            records_at: None,
            log: activity::Log::default(),
            log_view: 0,
            log_day: None,
            search: cx.new(|cx| TextBox::state(window, cx).placeholder("Search")),
            batch: None,
            checked: false,
            health: None,
            email: None,
            framed: None,
            pane_open: true,
            frame: cx.new(|_| FrameState::new(Shown::new(Place::Page(page)))),
            phone: phone::PhoneState::Idle,
            relay_box,
            limit_box,
            copied: None,
            unfold: false,
            knock: Arc::new(nod_core::net::answers),
            github: Arc::new(GitHub::nod()),
            signing: None,
            releases: Arc::new(Releases::nod()),
            install: Arc::new(update::install),
            can_replace: update::installed(),
            update: update::Update::default(),
            guided: false,
            phone_later: false,
            setup_later: false,
            preview: false,
        };
        view.reload();
        view.fill_boxes(window, cx);
        view.load_health(cx);
        view.follow_files(cx);
        view.show_sample();
        view
    }

    fn reload(&mut self) {
        let loaded = Settings::load(&self.paths).and_then(|settings| Ok((settings, Devices::load(&self.paths)?)));
        match loaded {
            Ok((settings, devices)) => (self.settings, self.devices) = (settings, devices),
            Err(e) => self.say(Severity::Critical, format!("{e:#}.")),
        }
        let log = AuditLog::new(&self.paths);
        let at = Some(log.stamp());
        if self.records_at != at {
            self.records = log.recent(usize::MAX).into_iter().map(Rc::new).collect();
            self.records_at = at;
        }
        self.batch = self.batches().active(now());
    }

    fn batches(&self) -> Batches {
        Batches::new(self.paths.batch_file())
    }

    fn fill_boxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (relays, limit) = (self.settings.relays.join(" "), self.settings.limit_secs as f64);
        self.relay_box.update(cx, |input, cx| input.set_value(relays, window, cx));
        self.limit_box.update(cx, |number, cx| number.set_value(limit, window, cx));
    }

    fn say(&mut self, severity: Severity, text: impl Into<SharedString>) {
        self.message = Some((severity, text.into()));
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        // A link that was not confirmed must not outlive the page it was started on.
        self.stop_phone_work();
        self.page = page;
        self.depth = None;
        (self.message, self.last_message) = (None, None);
        self.dialog = None;
        self.copied = None;
        self.log_day = None;
        self.reload();
        self.fill_boxes(window, cx);
        self.search.update(cx, |input, cx| input.set_value("", window, cx));
        self.load_health(cx);
        cx.notify();
    }

    fn ask(&mut self, ask: Ask, cx: &mut Context<Self>) {
        self.dialog = Some(ask);
        cx.notify();
    }

    fn answer(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some(ask) = self.dialog.as_mut().filter(|ask| !ask.answered) else { return };
        if accept && !dialog_armed(ask.opened.elapsed().as_millis()) {
            // Still unanswered, so `render` opens a dialog that has closed itself again.
            cx.notify();
            return;
        }
        ask.answered = true;
        let pending = ask.pending.clone();
        if accept {
            match pending {
                Pending::TurnOff => self.turn_off(cx),
                Pending::Unlink { id } => self.unlink_phone(id, cx),
                Pending::StartOver => self.start_over(cx),
            }
        }
        cx.notify();
    }

    // Commits are signed by other programs, so what they write is looked at again when it changes.
    fn follow_files(&mut self, cx: &mut Context<Self>) {
        let files = [self.paths.activity_file(), self.paths.devices_file(), self.paths.batch_file()];
        let look = move || {
            files.clone().map(|file| std::fs::metadata(file).ok().map(|file| (file.modified().ok(), file.len())))
        };
        let mut seen = look();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FOLLOW).await;
            let look = look.clone();
            let now = cx.background_executor().spawn(async move { look() }).await;
            let changed = now != seen;
            seen = now;
            let alive = this.update(cx, |this, cx| {
                if changed || this.batch.is_some() {
                    this.reload();
                    cx.notify();
                }
            });
            if alive.is_err() {
                return;
            }
        })
        .detach();
    }
}

impl SettingsView {
    fn page(&mut self, shown: &Shown, t: Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = match shown.place {
            Place::Guide(stage) => {
                let room = f32::from(window.viewport_size().height) - BAR_HEIGHT - GUIDE_EDGE;
                guide::render(self, stage, room, t, cx)
            }
            Place::Page(Page::Home) => home::render(self, t, cx),
            Place::Page(Page::Devices) => devices::render(self, t, cx),
            Place::Page(Page::Activity) => activity::render(self, t, cx),
            Place::Page(Page::Settings) => options::render(self, t, cx),
            Place::Commit => opened::render(self, t, cx),
            Place::Changes => opened::changes(self, t, cx),
        };
        if self.message.is_some() {
            self.last_message.clone_from(&self.message);
        }
        let message = self.last_message.as_ref().map(|(severity, text)| {
            let bar = info_bar("message", *severity, text).closable(true);
            div().pt_1().child(bar.on_close(cx.listener(|this, _, _, cx| {
                this.message = None;
                cx.notify();
            })))
        });
        let message = Reveal::new("message", self.message.is_some(), message);
        let heading = match shown.place {
            Place::Guide(_) | Place::Page(Page::Home) => None,
            Place::Page(page) => Some(title(page.title()).pb_3()),
            Place::Commit => Some(div().pb_3().child(opened::trail(self, Depth::Commit, cx))),
            Place::Changes => Some(div().pb_1().child(opened::trail(self, Depth::Changes, cx))),
        };
        let sticky = (shown.place == Place::Page(Page::Activity)).then(|| activity::header(self, cx));
        let column = || div().w_full().max_w(px(COLUMN)).mx_auto();
        let sticky = sticky.map(|sticky| div().pt_1().child(sticky));
        let header = column().flex().flex_col().children(heading).child(message).children(sticky);
        let whole = shown.place == Place::Changes;
        let body = div().px(px(36.)).pb(px(36.)).child(column().when(whole, |page| page.h_full()).child(page));
        let body = match whole {
            true => body.size_full().into_any_element(),
            false => ScrollViewer::new("scroll").track_scroll(&shown.scroll).size_full().child(body).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(div().flex_shrink_0().w_full().px(px(36.)).pt_6().pb_1().child(header))
            .child(div().flex_1().min_h(px(0.)).child(body))
    }

    fn layout(&mut self, t: Theme, first: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let deep = self.depth.map_or(Place::Page(self.page), opened::place);
        let place = self.guide().map_or(deep, Place::Guide);
        self.frame.update(cx, |frame, cx| {
            let from = frame.page().place;
            if from == place {
                return;
            }
            // Going back leads to the page as it was left, scrolled as far as it was.
            let left = frame.back_stack().rev().find(|shown| shown.place.depth() == place.depth());
            let left = left.filter(|shown| shown.place == place).cloned();
            let (shown, how) = match (place.depth().cmp(&from.depth()), left) {
                (Ordering::Greater, _) => (Shown::new(place), NavigationTransition::SlideFromRight),
                (Ordering::Less, Some(left)) => (left, NavigationTransition::SlideFromLeft),
                _ => (Shown::new(place), NavigationTransition::Entrance),
            };
            frame.navigate(shown, if first { NavigationTransition::Suppress } else { how }, cx);
        });
        let view = cx.entity();
        let frame = Frame::new("frame", &self.frame, move |shown: &Shown, _, window, cx| {
            view.update(cx, |this, cx| this.page(shown, t, window, cx))
        });
        let toggle = cx.listener(|this: &mut Self, (): &(), _, cx| {
            this.pane_open = !this.pane_open;
            cx.notify();
        });
        let (settings, items) = PAGES.split_last().unwrap();
        let nav = NavigationView::new("nav")
            .menu_items(items.iter().map(|(page, icon)| {
                let item = NavItem::item(page.name(), page.title()).icon(*icon);
                let look = *page == Page::Devices && !self.devices.left_behind().is_empty();
                if look {
                    item.info_badge(Severity::Caution.badge())
                } else {
                    item
                }
            }))
            .footer_items([NavItem::settings(settings.0.name(), settings.0.title())])
            .selected(Some(self.page.name()))
            .pane_open(self.pane_open)
            .on_pane_change(cx.listener(|this, open: &bool, _, cx| {
                this.pane_open = *open;
                cx.notify();
            }))
            .on_select(cx.listener(|this, name: &SharedString, window, cx| this.go(Page::parse(name), window, cx)));
        let question = self.dialog.as_ref().is_some_and(|ask| !ask.answered);
        open_when(question, &self.dialog_state, window, cx);
        let asked = if self.guided { None } else { self.step() };
        open_when(asked.is_some(), &self.pop_up, window, cx);
        // The last one stays, to be there while the pop-up fades away.
        self.asked = asked.or(self.asked.take());
        let pop_up = self.asked.clone().map(|step| step.pop_up(&self.pop_up, t, window, cx));
        let bar = TitleBar::new(WINDOW_TITLE).icon(logo(16.));
        let (bar, body) = match place {
            Place::Guide(_) => (bar, frame.into_any_element()),
            _ => {
                let back = cx.listener(|this: &mut Self, (): &(), window, cx| this.go_back(window, cx));
                let bar = bar.when(place.depth() > 0, |bar| bar.on_back(move |window, cx| back(&(), window, cx)));
                let bar = bar.on_pane_toggle(move |window, cx| toggle(&(), window, cx));
                (bar, nav.child(frame).into_any_element())
            }
        };
        let body = div().child(bar).child(div().flex_1().min_h(px(0.)).child(body)).children(pop_up);
        body.children(self.dialog.as_ref().map(|ask| {
            // Nothing here is undone by itself, so Enter lands on Cancel.
            ContentDialog::new(&self.dialog_state)
                .title(ask.title.clone())
                .primary_button_text(ask.action)
                .close_button_text("Cancel")
                .default_button(ContentDialogButton::Close)
                .child(ask.body.clone())
        }))
    }
}

fn open_when(wanted: bool, state: &Entity<ContentDialogState>, window: &mut Window, cx: &mut App) {
    if wanted == state.read(cx).is_open() {
        return;
    }
    let state = state.clone();
    window.defer(cx, move |window, cx| {
        state.update(cx, |state, cx| if wanted { state.show(window, cx) } else { state.hide(window, cx) })
    });
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        winui::dress(&self.settings, window.appearance(), cx);
        let t = Theme::for_config(&self.settings, window.appearance());
        let first = self.framed.is_none();
        if self.framed != Some(t.dark) {
            frame::apply(window, t);
            self.framed = Some(t.dark);
        }
        let inside = self.layout(t, first, window, cx);
        t.window()
            .bg(winui::ground(window, t))
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.go_back(window, cx)),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.key == "escape" || (key.key == "left" && key.modifiers.alt) {
                    this.go_back(window, cx);
                }
            }))
            .size_full()
            .child(inside.flex().flex_col().size_full())
    }
}

fn detach_own_console() {
    let mut pids = [0u32; 2];
    unsafe {
        if GetConsoleProcessList(&mut pids) <= 1 {
            let _ = FreeConsole();
        }
    }
}

fn first_instance() -> bool {
    let scope = std::env::var("NOD_HOME").unwrap_or_default();
    let tag: u32 = scope.bytes().fold(0, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte as u32));
    let name = HSTRING::from(format!("Local\\NodSettings{tag:08x}"));
    unsafe {
        let _ = CreateMutexW(None, true, PCWSTR(name.as_ptr()));
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        let title = HSTRING::from(WINDOW_TITLE);
        if let Ok(existing) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
        }
    }
    false
}

pub fn run(page: Option<&str>) -> i32 {
    detach_own_console();
    if !first_instance() {
        return 0;
    }
    let Ok(paths) = Paths::from_env() else {
        eprintln!("nod: APPDATA and LOCALAPPDATA are not set");
        return 1;
    };
    let page = Page::parse(page.unwrap_or_default());
    let (tell, git) = mpsc::channel();
    let asked = paths.clone();
    std::thread::spawn(move || tell.send(setup::ask_git(&asked)));
    gpui_kit::application().with_assets(crate::dialog::Assets).run(move |cx: &mut App| {
        winui::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(frame::titlebar_options(WINDOW_TITLE)),
            window_background: gpui_kit_winui::BACKDROP,
            window_min_size: Some(size(px(720.), px(480.))),
            inactive_frame_interval: None,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| {
                let mut view = SettingsView::new(paths, page, window, cx);
                if let Ok(git) = git.recv_timeout(GIT_WAIT) {
                    view.take_git(git);
                }
                view.after_update(cx);
                view.look_for_update(false, cx);
                view
            });
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view.update(cx, |_, cx| {
                cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.load_health(cx);
                    }
                    cx.notify()
                })
                .detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
            });
            view
        });
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::Root;
    use gpui_kit::{
        point, Focusable, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext,
    };
    use nod_core::asked::Asked;
    use nod_core::net::releases::Release;
    use nod_core::testing::FakeReleases;
    use std::sync::Mutex;
    use tempfile::TempDir;

    #[test]
    fn a_dialog_ignores_clicks_until_it_has_been_open_for_a_moment() {
        assert!(!dialog_armed(0));
        assert!(!dialog_armed(399));
        assert!(dialog_armed(400));
        assert!(dialog_armed(60_000));
    }

    #[test]
    fn every_page_is_found_by_its_name() {
        for (page, _) in PAGES {
            assert!(Page::parse(page.name()) == page);
        }
        assert_eq!(Page::parse("nonsense"), Page::Home);
    }

    pub fn settings(cx: &mut TestAppContext, page: Page) -> (Entity<SettingsView>, TempDir, &mut VisualTestContext) {
        cx.update(|cx| {
            winui::init(cx);
            cx.set_reduce_motion(true);
        });
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let settings = cx.new(|cx| SettingsView::new(paths, page, window, cx));
            view = Some(settings.clone());
            Root::new(settings, window, cx)
        });
        cx.run_until_parked();
        (view.unwrap(), dir, cx)
    }

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false });
        cx.simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
    }

    fn saved(dir: &TempDir) -> Settings {
        Settings::load(&Paths::in_dir(dir.path())).unwrap()
    }

    fn log_of(
        view: &Entity<SettingsView>,
        dir: &tempfile::TempDir,
        commits: &[(u64, &str)],
        cx: &mut VisualTestContext,
    ) {
        let log = AuditLog::new(&Paths::in_dir(dir.path()));
        for (at, repo) in commits {
            log.append(*at, Record { repo: Some((*repo).into()), ..Record::default() }).unwrap();
        }
        cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Activity, window, cx)));
        cx.run_until_parked();
    }

    fn card_of(at: u64, cx: &mut VisualTestContext) -> Option<Bounds<gpui_kit::Pixels>> {
        let name: &'static str = Box::leak(format!("{} A commit", nod_core::audit::timestamp(at)).into_boxed_str());
        cx.debug_bounds(name)
    }

    const HOUR: u64 = 3600;
    const LONG_AGO: u64 = 1_766_480_000;

    #[gpui_kit::test]
    fn a_long_log_is_all_there_and_only_what_is_in_sight_is_drawn(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let commits: Vec<_> = (0..1000).map(|at| (LONG_AGO + at * HOUR, "Nod")).collect();
        log_of(&view, &dir, &commits, cx);
        let (oldest, newest) = (LONG_AGO, LONG_AGO + 999 * HOUR);
        assert!(card_of(newest, cx).is_some() && card_of(oldest, cx).is_none());

        let list = shown(&view, cx).scroll;
        let end = list.max_offset().y;
        list.set_offset(point(px(0.), -end));
        cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let last = card_of(oldest, cx).unwrap();
        assert!(card_of(newest, cx).is_none());
        assert!(last.bottom() < list.bounds().bottom() && last.top() > list.bounds().top(), "{last:?}");
    }

    #[gpui_kit::test]
    fn a_card_is_as_tall_as_the_list_was_told(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let long = "a name that goes on and on ".repeat(20);
        let log = AuditLog::new(&Paths::in_dir(dir.path()));
        let some = |text: &str| Some(text.to_string());
        let kinds = [
            Record::default(),
            Record { repo: some("Nod"), ..Record::default() },
            Record { repo: some(&long), branch: some(&long), parent_unsigned: true, ..Record::default() },
        ];
        kinds.iter().enumerate().for_each(|(at, record)| log.append(at as u64, record.clone()).unwrap());
        for width in [720., 1100., 1600.] {
            cx.simulate_resize(size(px(width), px(900.)));
            cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Activity, window, cx)));
            cx.run_until_parked();
            for (at, record) in kinds.iter().enumerate() {
                let height = card_of(at as u64, cx).unwrap().size.height;
                assert_eq!(height, px(record::height(record)), "{at} at {width}");
            }
        }
    }

    #[gpui_kit::test]
    fn one_day_is_shown_until_every_day_is_asked_for(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let day = 24 * HOUR;
        log_of(&view, &dir, &[(LONG_AGO, "Nod"), (LONG_AGO + day, "Nod"), (LONG_AGO + 2 * day, "Nod")], cx);
        let there = |cx: &mut VisualTestContext| [0, 1, 2].map(|at| card_of(LONG_AGO + at * day, cx).is_some());
        assert_eq!(there(cx), [true; 3]);
        assert!(cx.debug_bounds("any-day").is_none());

        let chosen = wording::on_day(&nod_core::audit::timestamp(LONG_AGO + day), wording::local_now());
        view.update(cx, |view, cx| view.show_day(chosen, cx));
        cx.run_until_parked();
        assert_eq!(there(cx), [false, true, false]);
        let any = cx.debug_bounds("any-day").unwrap().center();
        cx.simulate_click(any, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(there(cx), [true; 3]);
    }

    fn shown(view: &Entity<SettingsView>, cx: &mut VisualTestContext) -> Shown {
        view.read_with(cx, |view, cx| view.frame.read(cx).page().clone())
    }

    #[gpui_kit::test]
    fn an_opened_commit_leads_back_to_the_list_as_it_was_left(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let log = AuditLog::new(&Paths::in_dir(dir.path()));
        (0..40).for_each(|at| log.append(1_766_480_000 + at, Record::default()).unwrap());
        cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Activity, window, cx)));
        cx.run_until_parked();
        let list = point(px(0.), px(-300.));
        shown(&view, cx).scroll.set_offset(list);
        let open = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| view.open_commit(view.records[5].clone(), window, cx));
            });
            cx.run_until_parked();
            assert_eq!(shown(&view, cx).place, Place::Commit);
        };

        open(cx);
        press(cx, "escape");
        let back = shown(&view, cx);
        assert_eq!((back.place, back.scroll.offset()), (Place::Page(Page::Activity), list));

        open(cx);
        press(cx, "alt-left");
        assert_eq!(shown(&view, cx).place, Place::Page(Page::Activity));

        open(cx);
        cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Settings, window, cx)));
        cx.run_until_parked();
        let other = shown(&view, cx);
        assert_eq!((other.place, other.scroll.offset().y), (Place::Page(Page::Settings), px(0.)));
    }

    #[gpui_kit::test]
    fn a_search_narrows_the_list_until_the_page_is_left(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        log_of(&view, &dir, &[(LONG_AGO, "Nod"), (LONG_AGO + HOUR, "other")], cx);
        let there = |cx: &mut VisualTestContext| [0, 1].map(|at| card_of(LONG_AGO + at * HOUR, cx).is_some());
        assert_eq!(there(cx), [true, true]);
        cx.update(|window, cx| view.read(cx).search.focus_handle(cx).focus(window, cx));
        cx.simulate_input("other");
        cx.run_until_parked();
        assert_eq!(there(cx), [false, true]);
        cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Activity, window, cx)));
        cx.run_until_parked();
        assert_eq!(there(cx), [true, true]);
    }

    // Clicks where the cross of a text box is: somewhere before its right end.
    fn click_cross(
        input: impl Fn(&SettingsView) -> Entity<InputState>,
        name: &'static str,
        cx: &mut VisualTestContext,
        view: &Entity<SettingsView>,
    ) -> bool {
        let field = cx.debug_bounds(name).unwrap();
        for back in [14., 24., 34., 44., 54., 64.] {
            let at = point(field.right() - px(back), field.center().y);
            cx.simulate_mouse_move(at, None, Modifiers::none());
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
            if cx.update(|_, cx| input(view.read(cx)).read(cx).value().is_empty()) {
                return true;
            }
            cx.update(|window, cx| input(view.read(cx)).focus_handle(cx).focus(window, cx));
            cx.run_until_parked();
        }
        false
    }

    #[gpui_kit::test]
    fn the_cross_in_the_search_box_empties_it(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Activity);
        cx.update(|window, cx| view.read(cx).search.focus_handle(cx).focus(window, cx));
        cx.simulate_input("other");
        cx.run_until_parked();
        assert!(click_cross(|view| view.search.clone(), "search", cx, &view));
        assert!(cx.update(|window, cx| view.read(cx).search.focus_handle(cx).is_focused(window)));
    }

    fn open_relays(
        view: &Entity<SettingsView>,
        knock: impl Fn(&str) -> bool + Send + Sync + 'static,
        cx: &mut VisualTestContext,
    ) {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                (view.knock, view.unfold) = (Arc::new(knock), true);
                view.go(Page::Settings, window, cx);
            })
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn relays_are_typed_and_saved(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        open_relays(&view, |_| true, cx);
        cx.update(|window, cx| view.read(cx).relay_box.focus_handle(cx).focus(window, cx));
        cx.run_until_parked();
        cx.simulate_input("wss://relay.test");
        press(cx, "enter");
        assert_eq!(saved(&dir).relays, ["wss://relay.test"]);
    }

    fn with_release(
        view: &Entity<SettingsView>,
        cx: &mut VisualTestContext,
    ) -> (FakeReleases, Arc<Mutex<Vec<Vec<u8>>>>) {
        let (fake, installed) = (FakeReleases::start(), Arc::<Mutex<Vec<_>>>::default());
        fake.publish("99.0.0", b"the setup");
        let kept = installed.clone();
        view.update(cx, |view, cx| {
            (view.releases, view.can_replace) = (Arc::new(fake.client()), true);
            view.install = Arc::new(move |setup: &Path| {
                kept.lock().unwrap().push(std::fs::read(setup)?);
                anyhow::bail!("The setup stopped before it was done")
            });
            view.look_for_update(false, cx);
        });
        cx.run_until_parked();
        (fake, installed)
    }

    fn told(view: &Entity<SettingsView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| view.message.clone()).map(|(_, text)| text.to_string()).unwrap_or_default()
    }

    #[gpui_kit::test]
    fn an_update_is_fetched_and_handed_to_the_setup(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Home);
        let (_fake, installed) = with_release(&view, cx);
        assert!(installed.lock().unwrap().is_empty(), "nothing is fetched before the owner asks");
        view.update(cx, |view, cx| view.get_update(cx));
        cx.run_until_parked();
        assert_eq!(*installed.lock().unwrap(), [b"the setup"]);
        assert_eq!(told(&view, cx), "Nod was not updated. The setup stopped before it was done.");
        assert!(view.read_with(cx, |view, _| matches!(view.update, update::Update::Found(_))), "it can be tried again");
    }

    #[gpui_kit::test]
    fn an_update_does_not_cut_off_a_commit_that_waits(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let (_fake, installed) = with_release(&view, cx);
        let waiting = Asked::keep(&Paths::in_dir(dir.path()), Vec::new()).unwrap();
        view.update(cx, |view, cx| view.get_update(cx));
        cx.run_until_parked();
        assert!(installed.lock().unwrap().is_empty());
        assert_eq!(told(&view, cx), "Nod was not updated. Answer the commit that is waiting first.");
        waiting.settle();
        view.update(cx, |view, cx| view.get_update(cx));
        cx.run_until_parked();
        assert_eq!(installed.lock().unwrap().len(), 1);
    }

    #[gpui_kit::test]
    fn a_file_that_is_not_the_release_is_never_run(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Home);
        let (fake, installed) = with_release(&view, cx);
        fake.serve(b"not setup");
        view.update(cx, |view, cx| view.get_update(cx));
        cx.run_until_parked();
        assert!(installed.lock().unwrap().is_empty());
        assert_eq!(told(&view, cx), "Nod was not updated. The download is not the file GitHub names.");
    }

    #[gpui_kit::test]
    fn after_an_update_nod_says_so_once(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let folder = Paths::in_dir(dir.path()).update_dir();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(Release::file_name(update::VERSION)), "setup").unwrap();
        view.update(cx, |view, cx| view.after_update(cx));
        cx.run_until_parked();
        assert_eq!(told(&view, cx), format!("Nod is now {}.", update::VERSION));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        view.update(cx, |view, cx| {
            view.message = None;
            view.after_update(cx);
        });
        assert_eq!(told(&view, cx), "");
    }

    #[gpui_kit::test]
    fn a_message_slides_in_and_out(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Settings);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        let heights = |message: Option<&str>, cx: &mut VisualTestContext| {
            view.update(cx, |view, cx| {
                view.message = message.map(|text| (Severity::Success, text.into()));
                cx.notify();
            });
            cx.run_until_parked();
            (0..16)
                .map(|_| {
                    std::thread::sleep(Duration::from_millis(25));
                    cx.update(|window, cx| window.simulate_next_frame(cx));
                    cx.run_until_parked();
                    f32::from(cx.debug_bounds("message").unwrap().size.height)
                })
                .collect::<Vec<_>>()
        };
        let between = |heights: &[f32], whole| heights.iter().any(|height| *height > 0. && *height < whole);
        let opening = heights(Some("Saved."), cx);
        let whole = *opening.last().unwrap();
        assert!(whole > 40. && between(&opening, whole), "{opening:?}");
        let closing = heights(None, cx);
        assert!(closing.last() == Some(&0.) && between(&closing, whole), "{closing:?}");
    }

    #[gpui_kit::test]
    fn a_damaged_settings_file_is_told_in_the_window(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        std::fs::write(Paths::in_dir(dir.path()).settings_file(), "ring = 5").unwrap();
        cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Settings, window, cx)));
        cx.run_until_parked();
        let (_, text) = view.read_with(cx, |view, _| view.message.clone()).unwrap();
        assert!(text.contains("settings.toml") && text.contains("line 1"), "{text}");
    }

    #[gpui_kit::test]
    fn saving_the_same_relays_says_nothing(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Home);
        open_relays(&view, |_| true, cx);
        let other = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.other_relays(cx));
        cx.update(|window, cx| view.read(cx).relay_box.focus_handle(cx).focus(window, cx));
        cx.run_until_parked();
        assert!(!other(cx));
        press(cx, "enter");
        assert!(view.read_with(cx, |view, _| view.message.is_none()));
        cx.simulate_input("wss://relay.test");
        cx.run_until_parked();
        assert!(other(cx));
        assert!(click_cross(|view| view.relay_box.clone(), "relay-field", cx, &view));
        assert!(!other(cx));
    }

    #[gpui_kit::test]
    fn the_time_to_answer_stays_within_its_bounds(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Settings);
        for (typed, kept) in [("200", 200), ("5", 30), ("9999", 600)] {
            cx.update(|window, cx| {
                let limit = view.read(cx).limit_box.clone();
                limit.update(cx, |limit, cx| limit.set_value(typed.parse().unwrap(), window, cx));
            });
            cx.run_until_parked();
            assert_eq!(saved(&dir).limit_secs, kept);
        }
    }

    #[gpui_kit::test]
    fn a_commit_signed_while_the_window_is_open_appears_by_itself(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let shown = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).records.len());
        let before = shown(cx);
        let signed = Record { subject: Some("One".into()), ..Record::default() };
        AuditLog::new(&Paths::in_dir(dir.path())).append(now(), signed).unwrap();
        cx.run_until_parked();
        assert_eq!(shown(cx), before);
        cx.executor().advance_clock(FOLLOW);
        cx.run_until_parked();
        assert_eq!(shown(cx), before + 1);
    }

    #[gpui_kit::test]
    fn a_key_the_owner_has_added_to_github_is_not_asked_about_again(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Devices);
        let paths = Paths::in_dir(dir.path());
        let phone = nod_core::devices::Phone::from_hello(&nod_core::testing::hello("My phone"), 1).unwrap();
        Devices::change(&paths, |devices| {
            devices.phones.push(phone.clone());
            Ok(())
        })
        .unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.put_on_github(&phone.sign, cx)));
        cx.run_until_parked();
        let left = cx.update(|_, cx| view.read(cx).devices.github_left().len());
        assert_eq!((left, Devices::load(&paths).unwrap().github_left().len()), (1, 1));
    }

    #[gpui_kit::test]
    fn signing_in_to_github_adds_every_key_that_is_missing(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Devices);
        let paths = Paths::in_dir(dir.path());
        let phone = nod_core::devices::Phone::from_hello(&nod_core::testing::hello("My phone"), 1).unwrap();
        Devices::change(&paths, |devices| {
            devices.phones.push(phone.clone());
            Ok(())
        })
        .unwrap();
        let fake = nod_core::testing::FakeGitHub::start();
        let mut sign_in = || {
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.github = Arc::new(fake.client());
                    view.sign_in(github::Task::Add, cx)
                })
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let view = view.read(cx);
                assert!(view.signing.is_none());
                (view.message.clone().unwrap(), view.devices.github_left().len())
            })
        };
        fake.say(&["access_denied"]);
        let ((severity, words), left) = sign_in();
        assert!(severity == Severity::Caution && left == 2, "{words}");
        let ((severity, words), left) = sign_in();
        assert!(severity == Severity::Success && left == 0, "{words}");
        assert_eq!(fake.added().iter().map(|(_, line)| line).collect::<Vec<_>>(), [&phone.sign, &phone.batch]);
        assert!(Devices::load(&paths).unwrap().github_left().is_empty());
    }

    #[gpui_kit::test]
    fn the_keys_of_an_unlinked_phone_can_be_removed_from_github(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Devices);
        let paths = Paths::in_dir(dir.path());
        let [phone, other] = ["My phone", "Other"]
            .map(|name| nod_core::devices::Phone::from_hello(&nod_core::testing::hello(name), 1).unwrap());
        let fake = nod_core::testing::FakeGitHub::start();
        for line in [&phone.sign, &phone.batch, &other.sign] {
            fake.has(line);
        }
        Devices::change(&paths, |devices| {
            devices.phones.extend([phone.clone(), other.clone()]);
            [&phone.sign, &phone.batch, &other.sign].into_iter().for_each(|line| devices.put_on_github(line));
            Ok(())
        })
        .unwrap();
        Devices::change(&paths, |devices| {
            devices.phones.retain(|linked| linked.id == other.id);
            Ok(())
        })
        .unwrap();
        let mut remove = || {
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.github = Arc::new(fake.client());
                    view.reload();
                    let left = view.devices.left_behind().remove(0);
                    view.sign_in(github::Task::Remove(left), cx)
                })
            });
            cx.run_until_parked();
            cx.update(|_, cx| view.read(cx).message.clone().unwrap())
        };
        fake.say(&["access_denied"]);
        let (severity, words) = remove();
        assert!(severity == Severity::Caution && fake.keys().len() == 3, "{words}");
        let (severity, words) = remove();
        assert!(
            severity == Severity::Success && words.as_ref() == "Removed 2 keys of My phone from GitHub.",
            "{words}"
        );
        assert_eq!(fake.keys(), std::slice::from_ref(&other.sign));
        let devices = Devices::load(&paths).unwrap();
        assert!(devices.left_behind().is_empty() && devices.is_on_github(&other.sign));
        assert!(!devices.is_on_github(&phone.sign), "linked again, it has to be added again");
    }

    #[gpui_kit::test]
    fn keys_left_on_github_are_not_brought_up_again_once_they_may_stay(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Devices);
        let paths = Paths::in_dir(dir.path());
        std::fs::write(paths.devices_file(), "on_github = [\"SHA256:one\"]\n").unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.leave_on_github("", cx)));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| view.read(cx).devices.left_behind().is_empty()));
        assert_eq!(Devices::load(&paths).unwrap().on_github, ["SHA256:one"]);
    }

    #[gpui_kit::test]
    fn relays_are_asked_for_an_answer_only_once_they_are_opened(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Settings);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let knock = |asked: &Arc<Mutex<Vec<String>>>| {
            let asked = asked.clone();
            move |url: &str| {
                asked.lock().unwrap().push(url.to_string());
                true
            }
        };
        let quiet = knock(&asked);
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.knock = Arc::new(quiet);
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert!(asked.lock().unwrap().is_empty());
        cx.update(|window, cx| view.update(cx, |view, cx| view.go(Page::Home, window, cx)));
        open_relays(&view, knock(&asked), cx);
        assert_eq!(asked.lock().unwrap().len(), 6, "five relays and Mozilla, once each");
    }

    #[gpui_kit::test]
    fn the_setup_can_be_walked_through_without_a_phone_or_github(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let paths = Paths::in_dir(dir.path());
        let shown = |cx: &mut VisualTestContext, change: fn(&mut SettingsView, &mut Context<SettingsView>)| {
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    change(view, cx);
                    // What git and Windows say on this PC is not part of the test.
                    if view.devices.pc.is_some() {
                        (view.health, view.key_gone) = (Some(Health::Fine), false);
                    }
                    view.guide()
                })
            })
        };
        assert_eq!(shown(cx, |_, _| {}), Some(guide::Stage::Sign));
        let sign = nod_core::devices::Phone::from_hello(&nod_core::testing::hello("PC"), 1).unwrap().sign;
        Devices::change(&paths, |devices| {
            devices.pc = Some(nod_core::devices::Pc { name: "PC".into(), sign, ..Default::default() });
            Ok(())
        })
        .unwrap();
        assert_eq!(shown(cx, |view, _| view.reload()), Some(guide::Stage::Phone));
        assert_eq!(shown(cx, |view, _| view.phone_later = true), Some(guide::Stage::GitHub));
        assert_eq!(shown(cx, |view, cx| view.skip_github(cx)), Some(guide::Stage::End));
        assert!(cx.update(|_, cx| view.read(cx).message.is_none()), "the setup says it itself");
        assert_eq!(shown(cx, |view, cx| view.leave_guide(cx)), None);
        assert_eq!(shown(cx, |view, _| view.setup_later = false), None, "it is not shown again");
    }

    #[gpui_kit::test]
    fn starting_over_shows_the_first_page_with_nothing_kept(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Settings);
        let paths = Paths::in_dir(dir.path());
        nod_core::settings::change(&paths, now(), "ring", "away").unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.start_over(cx)));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let view = view.read(cx);
            assert!(view.page == Page::Home && view.guided && view.records.is_empty() && view.message.is_none());
            assert_eq!(view.settings, Settings::default());
        });
        assert!(!paths.settings_file().exists() && !paths.activity_file().exists());
    }

    #[gpui_kit::test]
    fn github_can_be_skipped_until_a_key_is_added_there(cx: &mut TestAppContext) {
        let (view, dir, cx) = settings(cx, Page::Home);
        let paths = Paths::in_dir(dir.path());
        let phone = nod_core::devices::Phone::from_hello(&nod_core::testing::hello("My phone"), 1).unwrap();
        Devices::change(&paths, |devices| {
            devices.phones.push(phone.clone());
            Ok(())
        })
        .unwrap();
        cx.update(|_, cx| view.update(cx, |view, cx| view.skip_github(cx)));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| view.read(cx).devices.skip_github));
        assert!(Devices::load(&paths).unwrap().skip_github);
        cx.update(|_, cx| view.update(cx, |view, cx| view.put_on_github(&phone.sign, cx)));
        assert!(!Devices::load(&paths).unwrap().skip_github);
    }

    #[gpui_kit::test]
    fn the_last_step_of_linking_is_gone_with_the_page(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Devices);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.phone = phone::PhoneState::Linked { name: "My phone".into() };
                view.go(Page::Home, window, cx);
                assert!(matches!(view.phone, phone::PhoneState::Idle));
            })
        });
    }

    fn phone_at(view: &Entity<SettingsView>, phone: phone::PhoneState, cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.phone = phone;
                cx.notify();
            })
        });
        cx.run_until_parked();
        // The pop-up takes the keys once it has been drawn.
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }

    fn asks(view: &Entity<SettingsView>, cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| view.read(cx).pop_up.read(cx).is_open())
    }

    #[gpui_kit::test]
    fn a_phone_is_linked_in_a_pop_up_over_the_page(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Devices);
        let linking = nod_core::link::SharedLinking::default;
        let offer = || phone::PhoneState::Offering { code: "nod2:A".into(), relays: 1, linking: linking() };
        let idle = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| matches!(view.read(cx).phone, phone::PhoneState::Idle)) && !asks(&view, cx)
        };
        phone_at(&view, offer(), cx);
        assert!(asks(&view, cx));
        assert_eq!(shown(&view, cx).place, Place::Page(Page::Devices));
        press(cx, "escape");
        assert!(idle(cx));

        phone_at(&view, offer(), cx);
        let compare = phone::PhoneState::Comparing { name: "P".into(), number: "042917".into(), linking: linking() };
        phone_at(&view, compare, cx);
        press(cx, "enter");
        assert!(idle(cx), "a number is not waved through with Enter");
        assert!(tried(&view, cx));
    }

    #[gpui_kit::test]
    fn signing_in_to_github_can_be_cancelled_until_the_keys_are_changed(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Devices);
        let at = |step, cx: &mut VisualTestContext| {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.signing = Some(github::Signing { task: github::Task::Add, stop: stop.clone(), step });
                    cx.notify();
                })
            });
            cx.run_until_parked();
            assert!(asks(&view, cx));
            press(cx, "escape");
            (stop.load(std::sync::atomic::Ordering::SeqCst), asks(&view, cx))
        };
        assert_eq!(at(github::Step::Code { code: "WDJB-MJHT".into(), opened: true }, cx), (true, false));
        assert_eq!(at(github::Step::Working, cx), (false, true));
    }

    fn unlink_nobody(view: &Entity<SettingsView>, opened: Instant, cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.message = None;
                let mut ask = Ask::new("Unlink?", "", "Unlink", Pending::Unlink { id: "nobody".into() });
                ask.opened = opened;
                view.ask(ask, cx);
            })
        });
        cx.run_until_parked();
    }

    fn tried(view: &Entity<SettingsView>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        cx.update(|_, cx| view.read(cx).message.is_some())
    }

    #[gpui_kit::test]
    fn enter_and_escape_in_a_dialog_cancel_and_only_its_own_button_accepts(cx: &mut TestAppContext) {
        let (view, _dir, cx) = settings(cx, Page::Devices);
        let long_ago = Instant::now() - Duration::from_secs(1);
        for key in ["enter", "escape"] {
            unlink_nobody(&view, long_ago, cx);
            press(cx, key);
            assert!(!tried(&view, cx), "{key}");
            assert!(!cx.update(|_, cx| view.read(cx).dialog_state.read(cx).is_open()), "{key}");
        }

        unlink_nobody(&view, long_ago, cx);
        press(cx, "tab");
        press(cx, "enter");
        assert!(tried(&view, cx));

        unlink_nobody(&view, Instant::now(), cx);
        press(cx, "tab");
        press(cx, "enter");
        assert!(!tried(&view, cx));
        assert!(cx.update(|_, cx| view.read(cx).dialog_state.read(cx).is_open()));
    }
}
