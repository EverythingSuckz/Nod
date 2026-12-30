use crate::settings::samples;
use crate::ui::commit::{self, chip, Changed, File, CHIP, SMALL};
use crate::ui::controls::{accent_button, busy_label, button, click, icon, icons, subtle_button, Click};
use crate::ui::diff;
use crate::ui::hello::{glide_to, hwnd_of, position_of, resize_inside, step_clear_of_hello};
use crate::ui::theme::{frame, Theme, BAR_HEIGHT, BODY_FONT, DISPLAY_FONT};
use crate::ui::winui;
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::{
    div, prelude::*, px, size, AnyElement, App, AssetSource, Bounds, ClickEvent, Context, Div, Entity, FocusHandle,
    FontWeight, KeyDownEvent, Rgba, ScrollHandle, SharedString, Window, WindowBounds, WindowOptions,
};
use gpui_kit_winui::{ProgressRing, ScrollViewer, TextBox};
use nod_core::devices::Devices;
use nod_core::diff::Diff;
use nod_core::paths::Paths;
use nod_core::prompt::{PhoneState, PromptAnswer, PromptRequest, Status};
use nod_core::settings::Settings;
use nod_protocol::chain::{BatchKind, Offer};
use nod_protocol::messages::{Facts, Flagged};
use nod_protocol::object::{self, visible, Kind, Object};
use nod_protocol::sshsig::to_sign;
use nod_protocol::{b64, unb64, unhex};
use nod_windows::hello;
use std::borrow::Cow;
use std::cell::Cell;
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SetForegroundWindow, SetWindowPos, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE,
};

const TICK_MS: u64 = 50;
const ARM_MS: u64 = 700;
const WIDTH: f32 = 540.;
const OVERTIME: Duration = Duration::from_secs(10);
const RING: f32 = 44.;
const GAP: f32 = 16.;
const BELOW_BAR: f32 = 12.;
const BUTTON: f32 = 32.;
const AUTHOR: f32 = 150.;
const TITLE: f32 = 20.;
const TITLE_LINE: f32 = 28.;
const TITLE_LINES: usize = 3;
const BODY: f32 = 14.;
const BODY_LINE: f32 = 20.;
const TITLE_CHARS: usize = 100;
const BODY_LINES: usize = 8;
const ODD_LINES: usize = 3;
const FILES_SHOWN: usize = 3;
const READ: &str = "Read the changes";
const WHY: &str = "Deny with a reason";
const APPROVE: &str = "Approve with Hello";
const CHANGES_SIZE: (f32, f32) = (900., 720.);
const SIDE: f32 = 24.;
const SMALL_GAP: f32 = 6.;
const REASON_ROW: f32 = 44.;
const FRAME: f32 = 2.;
// What stays free above and below the tallest prompt.
const AIR: f32 = 48.;
const REASON_CHARS: usize = 300;

static ANSWERED: AtomicBool = AtomicBool::new(false);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "github" => include_bytes!("../assets/icons/github.svg"),
            "repo" => include_bytes!("../assets/icons/folder-git-2.svg"),
            "branch" => include_bytes!("../assets/icons/git-branch.svg"),
            "author" => include_bytes!("../assets/icons/user.svg"),
            "commit" => include_bytes!("../assets/icons/commit.svg"),
            "merge" => include_bytes!("../assets/icons/merge.svg"),
            "revert" => include_bytes!("../assets/icons/revert.svg"),
            "tag" => include_bytes!("../assets/icons/tag.svg"),
            "phone" => include_bytes!("../assets/icons/phone.svg"),
            "power" => include_bytes!("../assets/icons/power.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, _path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

// A keypress or click meant for another window must not approve anything.
fn may_approve(elapsed_ms: u64, held: bool) -> bool {
    elapsed_ms >= ARM_MS && !held
}

fn emit(answer: &PromptAnswer) {
    if !ANSWERED.swap(true, Ordering::SeqCst) {
        println!("{}", serde_json::to_string(answer).expect("plain data"));
    }
}

fn finish(answer: PromptAnswer, cx: &mut App) {
    emit(&answer);
    cx.quit();
}

fn short(id: &str) -> &str {
    id.get(..7).unwrap_or(id)
}

#[derive(Debug, PartialEq)]
struct Shown {
    lead: String,
    title: String,
    body: String,
    by: String,
    author: String,
    note: Option<String>,
    odd: Vec<String>,
    repo: Option<String>,
    branch: Option<String>,
    changed: Option<Changed>,
    warnings: Vec<String>,
}

fn warnings(facts: &Facts) -> Vec<String> {
    let named = |flagged: &Flagged| {
        let name = visible(flagged.file.rsplit('/').next().unwrap_or(&flagged.file));
        if flagged.count > 1 {
            format!("{name} and {} more", flagged.count - 1)
        } else {
            name
        }
    };
    let plural = |flagged: &Flagged| if flagged.count > 1 { "s" } else { "" };
    let secret = facts.secret.as_ref().map(|it| format!("Possible secret{} in {}", plural(it), named(it)));
    let workflow = facts.workflow.as_ref().map(|it| {
        let a = if it.count > 1 { "" } else { "a " };
        format!("Changes {a}GitHub workflow{}: {}", plural(it), named(it))
    });
    let unsigned = facts.parent_unsigned.then(|| "The commit before this one is not signed.".to_string());
    [secret, workflow, unsigned].into_iter().flatten().collect()
}

fn shown(object: &Object, facts: &Facts, offer: Option<Offer>) -> Shown {
    let who = facts.program.as_deref().map(visible).unwrap_or_else(|| "A program".into());
    let lead = match (object.kind, &object.tag, offer) {
        (Kind::Tag, Some(tag), _) => format!("{who} wants to sign the tag {}", visible(tag)),
        (Kind::Tag, None, _) => format!("{who} wants to sign a tag"),
        (_, _, Some(Offer { kind: BatchKind::Rebase, step, total })) => {
            format!("{who} wants to sign commit {step} of {total}")
        }
        _ => format!("{who} wants to sign a commit"),
    };
    let mut subject = visible(object.subject()).trim().to_string();
    let mut rest = object.body();
    if subject.chars().count() > TITLE_CHARS {
        subject = subject.chars().take(TITLE_CHARS).collect::<String>() + "\u{2026}";
        rest = &object.message;
    }
    let mut odd: Vec<String> = object.extra.iter().map(|line| format!("Also in it: {}", visible(line))).collect();
    if odd.len() > ODD_LINES {
        let more = odd.len() - ODD_LINES + 1;
        odd.truncate(ODD_LINES - 1);
        odd.push(format!("And {more} more unusual lines"));
    }
    let author = visible(&object.author.name);
    let committer = (object.committer.name != object.author.name || object.committer.email != object.author.email)
        .then(|| format!("committed by {}", visible(&object.committer.name)));
    let place = match (object.kind, &object.parents[..]) {
        (Kind::Tag, _) => format!("on {} {}", object.target_type.as_deref().unwrap_or("commit"), short(&object.target)),
        (_, []) => "the first commit".to_string(),
        (_, [parent]) => format!("on top of {}", short(parent)),
        (_, parents) => format!("merging {}", parents.iter().map(|id| short(id)).collect::<Vec<_>>().join(" and ")),
    };
    let usual = object.kind == Kind::Commit && object.parents.len() == 1;
    let empty = matches!(facts.changed, Some((0, _, _))).then(|| "no files changed".to_string());
    let note = committer.clone().into_iter().chain((!usual).then(|| place.clone())).chain(empty);
    let note = note.collect::<Vec<_>>().join(", ");
    let by =
        [Some(format!("by {author}")), committer, Some(place)].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let files = facts.files.iter().take(FILES_SHOWN).enumerate();
    let files = files.map(|(at, path)| File { path: visible(path), lines: facts.lines.get(at).copied() }).collect();
    let changed = facts.changed.filter(|(count, _, _)| *count > 0);
    let changed = changed.map(|(count, added, removed)| Changed { count, added, removed, files });
    Shown {
        lead,
        title: if subject.is_empty() { format!("This {} has no message", object.kind.name()) } else { subject },
        body: visible(rest.trim()),
        by,
        author,
        note: capital(&note),
        odd,
        repo: facts.repo.as_deref().map(visible),
        branch: facts.branch.as_deref().map(visible),
        changed,
        warnings: warnings(facts),
    }
}

fn capital(text: &str) -> Option<String> {
    let first = text.chars().next()?;
    Some(first.to_uppercase().chain(text.chars().skip(1)).collect())
}

#[derive(Clone, Copy)]
struct Rows {
    title: usize,
    body: usize,
}

impl Shown {
    fn rows(&self, cx: &App) -> Rows {
        let room = WIDTH - 2. * SIDE;
        let title = commit::rows(&self.title, DISPLAY_FONT, FontWeight::SEMIBOLD, TITLE, room, cx);
        let body = match self.body.is_empty() {
            true => 0,
            false => commit::rows(&self.body, BODY_FONT, FontWeight::NORMAL, BODY, room, cx),
        };
        Rows { title: title.clamp(1, TITLE_LINES), body }
    }

    fn message_height(&self, rows: Rows) -> f32 {
        let small = usize::from(rows.body > BODY_LINES) + self.odd.len();
        let body = rows.body.min(BODY_LINES) as f32 * BODY_LINE;
        let gaps = small + usize::from(rows.body > 0);
        rows.title as f32 * TITLE_LINE + body + small as f32 * SMALL + gaps as f32 * SMALL_GAP
    }

    fn height(&self, cx: &App) -> f32 {
        let note = if self.note.is_some() { SMALL_GAP + SMALL } else { 0. };
        let mut parts = vec![self.message_height(self.rows(cx)), CHIP + note];
        parts.extend(self.changed.as_ref().map(Changed::height));
        parts.extend((!self.warnings.is_empty()).then(|| commit::warnings_height(self.warnings.len())));
        let parts = parts.iter().map(|part| GAP + part).sum::<f32>();
        BAR_HEIGHT + BELOW_BAR + RING + parts + GAP + 2. * SIDE + BUTTON + FRAME
    }
}

fn clock(left: Duration) -> String {
    let secs = left.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn phone_line(status: &Status) -> Option<String> {
    let mut parts: Vec<String> = status
        .phones
        .iter()
        .map(|(name, state)| match state {
            PhoneState::Ringing => format!("Ringing {name}"),
            PhoneState::Seen => format!("Also on {name}"),
            PhoneState::Unreached => format!("{name} not reached yet"),
            PhoneState::Failed(reason) => format!("{name}: {reason}"),
        })
        .collect();
    parts.extend(status.note.clone());
    (!parts.is_empty()).then(|| visible(&parts.join(". ")))
}

fn small(text: impl Into<SharedString>, colour: Rgba) -> Div {
    div().flex_shrink_0().text_size(px(12.)).line_height(px(SMALL)).text_color(colour).child(text.into())
}

// The line that says it goes on takes room, which must not by itself keep it there.
#[derive(Default)]
struct Reading {
    scroll: ScrollHandle,
    hinted: Cell<bool>,
    long: bool,
}

impl Reading {
    fn goes_on(&self) -> bool {
        let taken = if self.hinted.get() { SMALL + SMALL_GAP } else { 0. };
        self.scroll.max_offset().y > px(taken + 1.)
    }
}

struct Top {
    lead: String,
    line: Option<(String, Rgba)>,
    left: Duration,
    limit: Duration,
}

impl Top {
    fn view(self, p: Theme) -> Div {
        let full = (self.left.as_secs_f32() / self.limit.as_secs_f32().max(1.)).clamp(0., 1.);
        let ring = div()
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(RING))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(ProgressRing::new().value(f64::from(full) * 100.).background(p.divider).absolute().size(px(RING)))
            .child(clock(self.left));
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(self.lead))
            .children(self.line.map(|(text, ink)| small(text, ink).line_height(px(16.))));
        div().flex().flex_shrink_0().items_center().gap(px(14.)).min_h(px(RING)).child(ring).child(words)
    }
}

fn message(shown: &Shown, reading: &Reading, p: Theme) -> Div {
    let scroll = &reading.scroll;
    let title = div()
        .flex_shrink_0()
        .max_h(px(TITLE_LINE * TITLE_LINES as f32))
        .overflow_hidden()
        .font_family(DISPLAY_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(TITLE))
        .line_height(px(TITLE_LINE))
        .child(commit::title(&shown.title, p));
    let text = div().flex().flex_col().text_size(px(BODY)).line_height(px(BODY_LINE)).children(
        shown
            .body
            .lines()
            .map(|text| div().flex_shrink_0().min_h(px(BODY_LINE)).child(SharedString::from(text.to_string()))),
    );
    let body = ScrollViewer::new("message").track_scroll(scroll).flex_1().min_h(px(0.)).child(text);
    let goes_on = reading.long || reading.goes_on();
    reading.hinted.set(goes_on);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .gap(px(SMALL_GAP))
        .child(title)
        .children((!shown.body.is_empty()).then_some(body))
        .children(goes_on.then(|| small("The message goes on. Scroll to read the rest.", p.caution.fg)))
        .children(shown.odd.iter().map(|line| small(line.clone(), p.caution.fg).truncate()))
}

fn origin(shown: &Shown, p: Theme) -> Div {
    let chips = div()
        .flex()
        .items_center()
        .h(px(CHIP))
        .gap_2()
        .children(shown.repo.as_deref().map(|repo| chip(commit::mark("repo", p), repo, p)))
        .children(shown.branch.as_deref().map(|branch| chip(commit::mark("branch", p), branch, p)))
        .child(chip(commit::mark("author", p), &shown.author, p).flex_shrink_0().max_w(px(AUTHOR)));
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(SMALL_GAP))
        .child(chips)
        .children(shown.note.clone().map(|note| small(note, p.text_secondary).truncate()))
}

fn about(shown: &Shown, reading: &Reading, read: Option<Click>, p: Theme) -> Vec<AnyElement> {
    let mut parts = vec![message(shown, reading, p).into_any_element(), origin(shown, p).into_any_element()];
    parts.extend(shown.changed.as_ref().map(|changed| commit::card(changed, read.map(|read| (READ, read)), p)));
    parts.extend((!shown.warnings.is_empty()).then(|| commit::warnings(&shown.warnings, p).into_any_element()));
    parts
}

fn changes_head(shown: &Shown, back: impl IntoElement, p: Theme) -> Div {
    let title = div().truncate().font_weight(FontWeight::SEMIBOLD).text_size(px(16.)).line_height(px(22.));
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .child(title.child(commit::title(&shown.title, p)))
        .child(small(shown.by.clone(), p.text_secondary).truncate());
    let size = shown.changed.as_ref().map(|changed| {
        let files = small(commit::files(changed.count), p.text_secondary);
        div().flex().flex_shrink_0().gap_3().child(files).child(commit::counts(changed.added, changed.removed, p))
    });
    // The arrow stands under the ring, not its button.
    let back = div().flex_shrink_0().ml(px(-11.)).child(back);
    div().flex().flex_shrink_0().items_center().gap_3().child(back).child(words).children(size)
}

struct Answers {
    approve: Click,
    deny: Click,
    why: Click,
}

fn action_row(answers: Answers) -> Div {
    let Answers { approve, deny, why } = answers;
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .child(
            accent_button("approve", APPROVE)
                .icon(icons::FINGERPRINT)
                .flex_1()
                .on_click(move |event, window, cx| approve(event, window, cx)),
        )
        .child(button("deny", "Deny").flex_1().on_click(move |event, window, cx| deny(event, window, cx)))
        .child(
            gpui_kit_winui::Button::new("why")
                .icon(icons::COMMENT)
                .h(px(BUTTON))
                .tooltip(WHY)
                .accessibility_label(WHY)
                .on_click(move |event, window, cx| why(event, window, cx)),
        )
}

// The preview's buttons are drawn, so that no key can reach them.
fn action_row_picture(p: Theme) -> Div {
    let row = || div().flex().flex_shrink_0().items_center().gap_2();
    let face = || row().justify_center().h(px(BUTTON)).px_3().rounded(px(4.));
    let plain = || face().bg(p.control).border_1().border_color(p.control_stroke);
    let approve = face().bg(p.accent).text_color(p.on_accent).child(icon(icons::FINGERPRINT, 16., p.on_accent));
    row().child(approve.flex_1().child(APPROVE)).child(plain().flex_1().child("Deny")).child(plain().child(icon(
        icons::COMMENT,
        16.,
        p.text,
    )))
}

fn arranged(bar: Div, parts: Vec<AnyElement>, answer: Div, p: Theme) -> Div {
    let sheet = div().flex().flex_col().size_full();
    let asked =
        div().flex().flex_col().flex_1().min_h(px(0.)).px(px(SIDE)).pt(px(BELOW_BAR)).gap(px(GAP)).children(parts);
    let layer = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .bg(p.layer)
        .border_b_1()
        .border_color(p.layer_stroke)
        .child(bar)
        .child(asked.pb(px(GAP)));
    sheet.child(layer).child(answer.p(px(SIDE)))
}

pub fn preview(p: Theme, cx: &App) -> Div {
    let raw = "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent 3f9c21e0000000000000000000000000000000aa\nauthor Alex <alex@example.com> 1766480000 +0000\ncommitter Alex <alex@example.com> 1766480000 +0000\n\nFix the login redirect\n\nThe old address was kept after signing in, so the page loaded twice.\n";
    let object = object::parse(raw.as_bytes()).expect("the sample is a commit");
    let facts = Facts {
        program: Some("Your editor".into()),
        repo: Some("my-project".into()),
        branch: Some("main".into()),
        files: vec!["src/login.ts".into(), "src/routes.ts".into()],
        lines: vec![(30, 12), (8, 0)],
        changed: Some((2, 38, 12)),
        ..Facts::default()
    };
    let shown = shown(&object, &facts, None);
    let status = Status { phones: vec![("your phone".into(), PhoneState::Ringing)], note: None };
    let (left, limit) = (Duration::from_secs(92), Duration::from_secs(110));
    let top =
        Top { lead: shown.lead.clone(), line: phone_line(&status).map(|line| (line, p.text_secondary)), left, limit };
    let mut parts = vec![top.view(p).into_any_element()];
    parts.extend(about(&shown, &Reading::default(), None, p));
    div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(WIDTH))
        .h(px(shown.height(cx)))
        .rounded(px(8.))
        .border_1()
        .border_color(p.divider)
        .overflow_hidden()
        .shadow_lg()
        .child(p.window().size_full().child(arranged(
            frame::inert(frame::title_bar("Nod", true, p)),
            parts,
            action_row_picture(p),
            p,
        )))
}

enum Changes {
    Unread,
    Reading,
    Read { diff: Diff, rows: Vec<diff::Row>, width: f32 },
    Unreadable,
}

struct PromptView {
    key: Vec<u8>,
    request: PromptRequest,
    raw: Vec<u8>,
    shown: Shown,
    settings: Settings,
    status: Status,
    news: Receiver<Status>,
    focus: FocusHandle,
    message: Reading,
    opened: Instant,
    busy: bool,
    error: Option<SharedString>,
    home: Option<(i32, i32)>,
    changes: Changes,
    reading: bool,
    changes_scroll: ScrollHandle,
    reason: Option<Entity<InputState>>,
    #[cfg(test)]
    said: Vec<String>,
}

impl PromptView {
    fn new(asked: Asked, settings: Settings, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(TICK_MS)).await;
            if !matches!(this.update(cx, |this, cx| this.tick(cx)), Ok(true)) {
                break;
            }
        })
        .detach();
        let shown = shown(&asked.object, &asked.request.facts, asked.request.offer);
        let message = Reading { long: shown.rows(cx).body > BODY_LINES, ..Reading::default() };
        Self {
            key: asked.key,
            shown,
            raw: asked.object.raw().to_vec(),
            status: asked.request.status.clone().unwrap_or_default(),
            request: asked.request,
            settings,
            news: asked.news,
            focus: cx.focus_handle(),
            message,
            opened: Instant::now(),
            busy: false,
            error: None,
            home: None,
            changes: Changes::Unread,
            reading: false,
            changes_scroll: ScrollHandle::new(),
            reason: None,
            #[cfg(test)]
            said: Vec::new(),
        }
    }

    fn limit(&self) -> Duration {
        Duration::from_secs(self.request.limit_secs.max(1))
    }

    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        loop {
            match self.news.try_recv() {
                Ok(status) => self.status = status,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    ANSWERED.store(true, Ordering::SeqCst);
                    cx.quit();
                    return false;
                }
            }
        }
        if self.opened.elapsed() > self.limit() + OVERTIME {
            finish(PromptAnswer::Unavailable { reason: "nobody answered at this PC".into() }, cx);
            return false;
        }
        cx.notify();
        true
    }

    fn elapsed_ms(&self) -> u64 {
        self.opened.elapsed().as_millis() as u64
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            // Enter on a button presses that button, which may be Deny.
            "enter" if self.focus.is_focused(window) && may_approve(self.elapsed_ms(), event.is_held) => {
                self.approve(window, cx)
            }
            "escape" if !self.busy => self.deny(cx),
            _ => {}
        }
    }

    fn typed(&self, cx: &App) -> Option<String> {
        let typed = self.reason.as_ref()?.read(cx).value().trim().to_string();
        (!typed.is_empty()).then_some(typed)
    }

    fn deny(&mut self, cx: &mut Context<Self>) {
        let reason = self.typed(cx);
        #[cfg(test)]
        self.said.push(reason.map_or("deny".into(), |reason| format!("deny: {reason}")));
        #[cfg(not(test))]
        finish(PromptAnswer::Deny { reason }, cx);
        cx.notify();
    }

    fn ask_why(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reason.is_none() {
            let input = cx.new(|cx| {
                TextBox::state(window, cx)
                    .placeholder("Why not? Whoever asked reads this.")
                    .validate(|text, _| text.chars().count() <= REASON_CHARS)
            });
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !this.busy && this.typed(cx).is_some() {
                    this.deny(cx);
                }
            })
            .detach();
            self.reason = Some(input);
            self.fit(window, cx);
        }
        if let Some(input) = &self.reason {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    fn read_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = !self.reading;
        self.fit(window, cx);
        window.focus(&self.focus, cx);
        cx.notify();
        if !self.reading || !matches!(self.changes, Changes::Unread | Changes::Unreadable) {
            return;
        }
        self.changes = Changes::Reading;
        let raw = self.raw.clone();
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move { changes_in(&raw) }).await;
            this.update(cx, |this, cx| {
                this.changes = match read {
                    Some(diff) => Changes::Read { diff, rows: Vec::new(), width: 0. },
                    None => Changes::Unreadable,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (changes, why) = (samples::asked("changes"), samples::asked("why"));
        if changes || why {
            cx.on_next_frame(
                window,
                move |this, window, cx| {
                    if changes {
                        this.read_changes(window, cx)
                    } else {
                        this.ask_why(window, cx)
                    }
                },
            );
        }
    }

    fn wanted(&self, cx: &App) -> (f32, f32) {
        let (wide, tall) = if self.reading { CHANGES_SIZE } else { (WIDTH, self.shown.height(cx)) };
        (wide, tall + if self.reason.is_some() { REASON_ROW } else { 0. })
    }

    fn fit(&mut self, window: &Window, cx: &App) {
        let Some(hwnd) = hwnd_of(window) else { return };
        let (wide, tall) = self.wanted(cx);
        let pixels = |length: f32| (length * window.scale_factor()).round() as i32;
        resize_inside(hwnd, (pixels(wide), pixels(tall)));
        self.home = None;
    }

    fn approve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        #[cfg(test)]
        self.said.push("approve".into());
        let Some(hwnd) = hwnd_of(window) else { return };
        // Where it first stood is kept across tries: a second can begin while it glides back.
        if self.home.is_none() {
            self.home = position_of(hwnd);
        }
        let (home, handle) = (self.home, hwnd.0 as isize);
        step_clear_of_hello(hwnd);
        self.busy = true;
        self.error = None;
        cx.notify();
        let (key, data) = (self.key.clone(), to_sign(&self.raw));
        cx.spawn(async move |this, cx| {
            let signed = cx.background_executor().spawn(async move { hello::sign(&key, &data, handle as u64) }).await;
            this.update(cx, |this, cx| match signed {
                Ok(signature) => finish(PromptAnswer::Signed { signature: b64(&signature) }, cx),
                Err(e) => {
                    if let Some(home) = home {
                        glide_to(HWND(handle as *mut _), home);
                    }
                    this.busy = false;
                    this.error = Some(format!("{e}. Try again or deny.").into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl PromptView {
    fn changes_view(&mut self, p: Theme, wide: f32, cx: &App) -> AnyElement {
        if let Changes::Read { diff, rows, width } = &mut self.changes {
            if *width != wide {
                (*rows, *width) = (diff::rows(diff, wide - 2. * SIDE, cx), wide);
            }
        }
        let room = || div().flex().flex_1().min_h(px(0.)).items_center().justify_center();
        match &self.changes {
            Changes::Read { rows, .. } => diff::view(rows, &self.changes_scroll, p),
            Changes::Unread | Changes::Reading => room().child(busy_label("Reading the changes", p)).into_any_element(),
            Changes::Unreadable => {
                room().child(small("Git could not show the changes in this commit.", p.caution.fg)).into_any_element()
            }
        }
    }
}

impl Render for PromptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        winui::dress(&self.settings, window.appearance(), cx);
        let p = Theme::for_config(&self.settings, window.appearance());
        let left = self.limit().saturating_sub(self.opened.elapsed());
        let line = match &self.error {
            Some(error) => Some((error.to_string(), p.critical.fg)),
            None => phone_line(&self.status).map(|line| (line, p.text_secondary)),
        };
        let top = Top { lead: self.shown.lead.clone(), line, left, limit: self.limit() };
        let mut parts = vec![top.view(p).into_any_element()];
        if self.reading {
            let back = cx.listener(|this, _: &ClickEvent, window, cx| this.read_changes(window, cx));
            let head = changes_head(&self.shown, subtle_button("read", icons::BACK, "Back").on_click(back), p);
            let changes = self.changes_view(p, f32::from(window.viewport_size().width), cx);
            parts.extend([head.into_any_element(), changes]);
        } else {
            let read = self
                .shown
                .changed
                .is_some()
                .then(|| click(cx.listener(|this, _, window, cx| this.read_changes(window, cx))));
            parts.extend(about(&self.shown, &self.message, read, p));
        }
        let answer = if self.busy {
            let waiting = busy_label("Waiting for Windows Hello", p);
            div().flex().flex_shrink_0().items_center().justify_center().child(waiting.h(px(BUTTON)))
        } else {
            let approve = cx.listener(|this, _: &ClickEvent, window, cx| {
                if may_approve(this.elapsed_ms(), false) {
                    this.approve(window, cx);
                }
            });
            let deny = cx.listener(|this, _: &ClickEvent, _, cx| this.deny(cx));
            let why = cx.listener(|this, _: &ClickEvent, window, cx| this.ask_why(window, cx));
            let row = action_row(Answers { approve: click(approve), deny: click(deny), why: click(why) });
            let reason = self.reason.as_ref().map(|input| TextBox::new(input).w_full());
            let answers = div().flex().flex_col().flex_shrink_0().gap_3().children(reason).child(row);
            // In the wide view the buttons keep their size.
            answers.when(self.reading, |answers| answers.items_end().child(div()))
        };
        let bar = frame::title_bar("Nod", window.is_window_active(), p);
        p.window()
            .bg(winui::ground(window, p))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .child(arranged(bar, parts, answer, p))
    }
}

fn changes_in(raw: &[u8]) -> Option<Diff> {
    let object = object::parse(raw).ok()?;
    nod_core::diff::diff(&std::env::current_dir().ok()?, &object)
}

struct Asked {
    key: Vec<u8>,
    request: PromptRequest,
    object: Object,
    news: Receiver<Status>,
}

fn listen() -> Result<Asked, String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    let mut request: PromptRequest = serde_json::from_str(&line).map_err(|_| "the request was not understood")?;
    let raw = unb64(&request.object).map_err(|e| e.to_string())?;
    let object = object::parse(&raw).map_err(|e| e.to_string())?;
    request.offer = request.offer.filter(Offer::makes_sense);
    let (sender, news) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(status) = serde_json::from_str(&line) {
                if sender.send(status).is_err() {
                    break;
                }
            }
        }
    });
    Ok(Asked { key: Vec::new(), request, object, news })
}

pub fn run() -> i32 {
    let mut asked = match listen() {
        Ok(asked) => asked,
        Err(reason) => {
            emit(&PromptAnswer::Unavailable { reason });
            return 2;
        }
    };
    let pc = Paths::from_env().and_then(|paths| Devices::load(&paths)).ok().and_then(|devices| devices.pc);
    asked.key = pc.and_then(|pc| unhex(&pc.passkey).ok()).unwrap_or_default();
    if let Some(e) = hello::find(&asked.key).err().filter(|_| !samples::asked("has-key")) {
        emit(&PromptAnswer::Unavailable { reason: e.to_string() });
        return 0;
    }
    let settings = Paths::from_env().and_then(|paths| Settings::load(&paths)).unwrap_or_default();
    open(asked, settings);
    hello::cancel();
    0
}

fn open(asked: Asked, settings: Settings) {
    gpui_kit::application().with_assets(Assets).run(move |cx: &mut App| {
        winui::init(cx);
        cx.on_window_closed(|cx, _| finish(PromptAnswer::Deny { reason: None }, cx)).detach();
        let tall = shown(&asked.object, &asked.request.facts, asked.request.offer).height(cx);
        let screen = cx.primary_display().map(|screen| f32::from(screen.visible_bounds().size.height) - AIR);
        let tall = screen.map_or(tall, |most| tall.min(most));
        let bounds = Bounds::centered(None, size(px(WIDTH), px(tall)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(frame::titlebar_options("Nod")),
            window_background: gpui_kit_winui::BACKDROP,
            inactive_frame_interval: None,
            focus: true,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        let looks = settings.clone();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| PromptView::new(asked, looks, cx));
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view.update(cx, |view, cx| {
                view.show_sample(window, cx);
                cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
            });
            view
        });
        cx.spawn(async move |cx| {
            let Ok((handle, _)) = opened.await else {
                let reason = "the prompt could not open a window".into();
                cx.update(|cx| finish(PromptAnswer::Unavailable { reason }, cx));
                return;
            };
            handle
                .update(cx, |_, window, cx| {
                    frame::apply(window, Theme::for_config(&settings, window.appearance()));
                    if let Some(hwnd) = hwnd_of(window) {
                        unsafe {
                            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                            let _ = SetForegroundWindow(hwnd);
                        }
                    }
                    cx.activate(true);
                })
                .ok();
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::Root;
    use gpui_kit::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

    const PARENT: &str = "3f9c21e0000000000000000000000000000000aa";

    fn commit(parents: &[&str], message: &str) -> Object {
        let parents: String = parents.iter().map(|id| format!("parent {id}\n")).collect();
        let text = format!(
            "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\n{parents}author Alex <alex@example.com> 1766480000 +0000\ncommitter Alex <alex@example.com> 1766480000 +0000\n\n{message}"
        );
        object::parse(text.as_bytes()).unwrap()
    }

    fn facts() -> Facts {
        Facts {
            program: Some("Claude Code".into()),
            repo: Some("my-app".into()),
            branch: Some("main".into()),
            files: ["src/client.ts", "src/auth.ts", "a.md", "b.md"].map(String::from).to_vec(),
            lines: vec![(30, 9), (8, 3)],
            changed: Some((9, 38, 12)),
            parent_unsigned: true,
            ..Facts::default()
        }
    }

    #[test]
    fn a_commit_is_shown_as_the_owner_would_say_it() {
        let object = commit(&[PARENT], "fix: stop the retry loop\n\nGive up after the first 401.\n");
        let shown = shown(&object, &facts(), None);
        assert_eq!(shown.lead, "Claude Code wants to sign a commit");
        assert_eq!(shown.title, "fix: stop the retry loop");
        assert_eq!(shown.body, "Give up after the first 401.");
        assert_eq!(shown.by, "by Alex, on top of 3f9c21e");
        assert_eq!((shown.author.as_str(), shown.note), ("Alex", None));
        let changed = shown.changed.unwrap();
        assert_eq!((changed.count, changed.added, changed.removed), (9, 38, 12));
        let named = [("src/client.ts", Some((30, 9))), ("src/auth.ts", Some((8, 3))), ("a.md", None)];
        assert_eq!(changed.files, named.map(|(path, lines)| File { path: path.into(), lines }));
        assert_eq!(shown.warnings, ["The commit before this one is not signed."]);
    }

    #[test]
    fn risky_files_are_warned_about_by_name() {
        let flagged = |file: &str, count| Some(Flagged { file: file.into(), count });
        let said = |secret, workflow| warnings(&Facts { secret, workflow, ..Facts::default() });
        assert_eq!(
            said(flagged("app/.env", 1), flagged(".github/workflows/release.yml", 1)),
            ["Possible secret in .env", "Changes a GitHub workflow: release.yml"]
        );
        assert_eq!(
            said(flagged("a\u{202e}b", 3), flagged("x/ci.yml", 2)),
            ["Possible secrets in a[U+202E]b and 2 more", "Changes GitHub workflows: ci.yml and 1 more"]
        );
        assert!(said(None, None).is_empty());
    }

    #[test]
    fn firsts_merges_tags_and_steps_have_their_own_words() {
        let by = |parents: &[&str]| shown(&commit(parents, "x\n"), &Facts::default(), None).by;
        assert_eq!(by(&[]), "by Alex, the first commit");
        assert_eq!(by(&[PARENT, PARENT]), "by Alex, merging 3f9c21e and 3f9c21e");
        let note = |parents: &[&str], files| {
            let facts = Facts { changed: Some((files, 0, 0)), ..Facts::default() };
            shown(&commit(parents, "x\n"), &facts, None).note
        };
        assert_eq!(note(&[], 1).unwrap(), "The first commit");
        assert_eq!(note(&[PARENT, PARENT], 0).unwrap(), "Merging 3f9c21e and 3f9c21e, no files changed");
        assert_eq!(note(&[PARENT], 1), None);
        let tag = format!(
            "object {PARENT}\ntype commit\ntag v1.2.0\ntagger Alex <alex@example.com> 1766480000 +0000\n\nRelease\n"
        );
        let shown_tag = shown(&object::parse(tag.as_bytes()).unwrap(), &Facts::default(), None);
        assert_eq!(shown_tag.lead, "A program wants to sign the tag v1.2.0");
        assert_eq!(shown_tag.by, "by Alex, on commit 3f9c21e");
        let step = Offer { kind: BatchKind::Rebase, step: 2, total: 5 };
        assert_eq!(
            shown(&commit(&[PARENT], "x\n"), &facts(), Some(step)).lead,
            "Claude Code wants to sign commit 2 of 5"
        );
    }

    #[test]
    fn nothing_in_a_commit_can_hide_or_reorder_what_is_read() {
        let object = commit(&[PARENT], "Safe\u{202e}evil\u{200b}\n\nMore\u{2066}\n");
        let shown = shown(&object, &facts(), None);
        assert_eq!(shown.title, "Safe[U+202E]evil[U+200B]");
        assert_eq!(shown.body, "More[U+2066]");
        assert_eq!(super::shown(&commit(&[], "\n"), &facts(), None).title, "This commit has no message");
    }

    #[test]
    fn a_headline_that_is_too_long_is_read_in_full_below() {
        let long = "word ".repeat(200);
        let headline = shown(&commit(&[PARENT], &format!("{long}end\n\nbody\n")), &facts(), None);
        assert!(headline.title.ends_with('\u{2026}') && headline.body.contains("end\n\nbody"));
    }

    #[test]
    fn someone_elses_commit_says_who_committed_it() {
        let text = "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor Sam <sam@example.com> 1766480000 +0000\ncommitter Alex <alex@example.com> 1766480000 +0000\nencoding latin1\n\nx\n";
        let shown = shown(&object::parse(text.as_bytes()).unwrap(), &Facts::default(), None);
        assert_eq!(shown.by, "by Sam, committed by Alex, the first commit");
        assert_eq!(shown.note.as_deref(), Some("Committed by Alex, the first commit"));
        assert_eq!(shown.odd, ["Also in it: encoding latin1"]);
    }

    #[test]
    fn the_phones_are_summed_up_in_one_line() {
        let line = |phones: Vec<(String, PhoneState)>, note: Option<&str>| {
            phone_line(&Status { phones, note: note.map(String::from) })
        };
        assert_eq!(line(vec![], None), None);
        assert_eq!(line(vec![("A".into(), PhoneState::Ringing)], None).unwrap(), "Ringing A");
        assert_eq!(
            line(
                vec![("A".into(), PhoneState::Seen), ("B".into(), PhoneState::Unreached)],
                Some("No relay reachable.")
            )
            .unwrap(),
            "Also on A. B not reached yet. No relay reachable."
        );
    }

    #[test]
    fn approval_is_refused_until_the_prompt_has_been_up_for_a_moment() {
        assert!(!may_approve(0, false));
        assert!(!may_approve(699, false));
        assert!(may_approve(700, false));
        assert!(!may_approve(5_000, true), "a key held down since before does not count");
    }

    struct Up {
        view: Entity<PromptView>,
        _news: std::sync::mpsc::Sender<Status>,
    }

    fn prompt(cx: &mut TestAppContext) -> (Up, &mut VisualTestContext) {
        cx.update(|cx| {
            winui::init(cx);
        });
        open_for(cx, "fix: stop the retry loop\n", facts())
    }

    fn open_for<'a>(cx: &'a mut TestAppContext, message: &str, facts: Facts) -> (Up, &'a mut VisualTestContext) {
        let (sender, news) = channel();
        let object = commit(&[PARENT], message);
        let request = PromptRequest {
            object: b64(object.raw()),
            facts,
            pc: "DESKTOP".into(),
            limit_secs: 110,
            offer: None,
            status: None,
        };
        let asked = Asked { key: Vec::new(), request, object, news };
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let prompt = cx.new(|cx| PromptView::new(asked, Settings::default(), cx));
            prompt.update(cx, |prompt, cx| {
                prompt.opened = Instant::now() - Duration::from_secs(1);
                window.focus(&prompt.focus, cx);
            });
            view = Some(prompt.clone());
            Root::new(prompt, window, cx)
        });
        cx.run_until_parked();
        (Up { view: view.unwrap(), _news: sender }, cx)
    }

    fn press(cx: &mut VisualTestContext, key: &'static str, is_held: bool) {
        let keystroke = Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent { keystroke: keystroke.clone(), is_held, prefer_character_input: false });
        cx.simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
    }

    fn to_approve(cx: &mut VisualTestContext) {
        press(cx, "tab", false);
        press(cx, "tab", false);
    }

    fn said(up: &Up, cx: &mut VisualTestContext) -> Vec<String> {
        cx.update(|_, cx| up.view.read(cx).said.clone())
    }

    #[gpui_kit::test]
    fn enter_approves_and_escape_denies(cx: &mut TestAppContext) {
        let (up, cx) = prompt(cx);
        press(cx, "enter", false);
        assert_eq!(said(&up, cx), ["approve"]);
        press(cx, "escape", false);
        assert_eq!(said(&up, cx), ["approve", "deny"]);
    }

    #[gpui_kit::test]
    fn a_key_meant_for_another_window_approves_nothing(cx: &mut TestAppContext) {
        let (up, cx) = prompt(cx);
        press(cx, "enter", true);
        cx.update(|_, cx| up.view.update(cx, |view, _| view.opened = Instant::now()));
        press(cx, "enter", false);
        to_approve(cx);
        press(cx, "enter", false);
        press(cx, "space", false);
        assert!(said(&up, cx).is_empty());
    }

    #[gpui_kit::test]
    fn enter_on_a_button_presses_that_button_only(cx: &mut TestAppContext) {
        let (up, cx) = prompt(cx);
        to_approve(cx);
        press(cx, "enter", false);
        assert_eq!(said(&up, cx), ["approve"]);
        press(cx, "tab", false);
        press(cx, "enter", false);
        press(cx, "space", false);
        assert_eq!(said(&up, cx), ["approve", "deny", "deny"]);
    }

    #[gpui_kit::test]
    fn a_reason_is_typed_and_goes_with_the_no(cx: &mut TestAppContext) {
        let (up, cx) = prompt(cx);
        cx.update(|window, cx| up.view.update(cx, |view, cx| view.ask_why(window, cx)));
        cx.run_until_parked();
        press(cx, "enter", false);
        assert!(said(&up, cx).is_empty(), "Enter in an empty box");
        cx.simulate_input("Split it in two");
        press(cx, "enter", false);
        assert_eq!(said(&up, cx), ["deny: Split it in two"]);
        press(cx, "escape", false);
        assert_eq!(said(&up, cx), ["deny: Split it in two", "deny: Split it in two"]);
    }

    #[gpui_kit::test]
    fn the_window_is_as_tall_as_what_it_shows(cx: &mut TestAppContext) {
        cx.update(|cx| {
            winui::init(cx);
        });
        let flagged = || Some(Flagged { file: "app/.env".into(), count: 1 });
        let risky = Facts { secret: flagged(), workflow: flagged(), ..facts() };
        let few = Facts { files: vec!["a.md".into()], changed: Some((1, 1, 0)), parent_unsigned: false, ..facts() };
        let bare = Facts { changed: None, ..Facts::default() };
        let wraps = format!("fix: {}\n\n{}\n\nEnd.\n", "long title ".repeat(8), "words that wrap ".repeat(12));
        let long = format!("fix: x\n\n{}", "A line of its own.\n".repeat(30));
        for (message, facts) in [("x\n\nOne line.\n", bare.clone()), (&wraps, risky.clone()), (&long, few.clone())] {
            let (up, cx) = open_for(cx, message, facts);
            let (tall, rows) = cx.update(|_, cx| {
                let view = up.view.read(cx);
                (view.wanted(cx).1, view.shown.rows(cx).body)
            });
            cx.simulate_resize(gpui_kit::size(px(WIDTH), px(tall)));
            cx.run_until_parked();
            let (seen, beyond) = up.view.read_with(cx, |view, _| {
                let scroll = &view.message.scroll;
                (f32::from(scroll.bounds().size.height), f32::from(scroll.max_offset().y))
            });
            let spare = seen - rows.min(BODY_LINES) as f32 * BODY_LINE;
            assert!((-0.5..4.).contains(&spare), "{spare} to spare for {rows} rows");
            assert_eq!(beyond > 0.5, rows > BODY_LINES, "{beyond} beyond {rows} rows");
        }
    }

    #[gpui_kit::test]
    fn reading_the_changes_leaves_enter_and_escape_as_they_were(cx: &mut TestAppContext) {
        let (up, cx) = prompt(cx);
        press(cx, "tab", false);
        press(cx, "enter", false);
        assert!(up.view.read_with(cx, |view, _| view.reading));
        assert!(said(&up, cx).is_empty());
        press(cx, "enter", false);
        press(cx, "escape", false);
        assert_eq!(said(&up, cx), ["approve", "deny"]);
    }

    #[test]
    fn the_time_left_reads_like_a_clock() {
        assert_eq!(clock(Duration::from_secs(92)), "1:32");
        assert_eq!(clock(Duration::from_secs(5)), "0:05");
    }
}
