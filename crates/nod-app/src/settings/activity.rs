use super::wording::{local_now, on_day, today, when};
use super::{record, SettingsView};
use crate::ui::controls::{button, icons, settings_card, typed_in, Severity};
use crate::ui::theme::Theme;
use gpui_kit::{div, point, prelude::*, px, size, AnyElement, App, Context, Div, Entity, FontWeight, SharedString};
use gpui_kit_winui::tokens::keys;
use gpui_kit_winui::{
    ActiveWinUiTheme as _, AutoSuggestBox, Button, ButtonVariants as _, CalendarDatePicker, CalendarView, Date, Flyout,
    FlyoutPlacement, ItemsRepeater, RepeaterLayout, SelectorBar, SelectorBarItem, SettingsCard,
};
use nod_core::audit::{Outcome, Record, Stamp};
use nod_core::batch::Open;
use nod_core::devices::Devices;
use nod_protocol::chain::BatchKind;
use std::rc::Rc;
use time::OffsetDateTime;

const GAP: f32 = 4.;
const HEADING: (f32, f32) = (36., 52.);
const VIEWS: &[&str] = &["Commits", "Not signed", "Changes to Nod"];

fn matches(record: &Record, wanted: &str) -> bool {
    let words = [&record.subject, &record.repo, &record.branch, &record.id, &record.name];
    let text = words.into_iter().flatten().map(|word| word.to_lowercase()).collect::<Vec<_>>().join(" ");
    wanted.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
}

fn belongs(record: &Record, view: usize) -> bool {
    match view {
        0 => record.event.is_none(),
        1 => record.event.is_none() && record.outcome != Some(Outcome::Signed),
        _ => record.event.is_some(),
    }
}

enum Row {
    Day { title: SharedString, day: Option<Date>, first: bool },
    Record(Rc<Record>, f32),
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Day { first: true, .. } => HEADING.0,
            Row::Day { .. } => HEADING.1,
            Row::Record(_, height) => *height,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Asked {
    log: Option<Stamp>,
    view: usize,
    words: SharedString,
    day: Option<Date>,
    today: Option<Date>,
}

// What the list shows, kept until the log or what is asked of it changes: it is drawn again with every bit of scrolling.
#[derive(Default)]
pub(super) struct Log {
    asked: Option<Asked>,
    rows: Rc<Vec<Row>>,
}

fn rows(records: &[Rc<Record>], asked: &Asked, now: OffsetDateTime) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last = None;
    for record in records.iter().filter(|record| belongs(record, asked.view) && matches(record, &asked.words)) {
        let day = on_day(&record.time, now);
        if asked.day.is_some() && asked.day != day {
            continue;
        }
        let (title, _) = when(&record.time, now);
        if last.as_ref() != Some(&title) {
            rows.push(Row::Day { title: title.clone().into(), day, first: last.is_none() });
            last = Some(title);
        }
        rows.push(Row::Record(record.clone(), record::height(record)));
    }
    rows
}

impl SettingsView {
    fn rows(&mut self, now: OffsetDateTime, cx: &App) -> Rc<Vec<Row>> {
        let asked = Asked {
            log: self.records_at,
            view: self.log_view,
            words: self.search.read(cx).value(),
            day: self.log_day,
            today: today(now),
        };
        if self.log.asked.as_ref() != Some(&asked) {
            self.log = Log { rows: Rc::new(rows(&self.records, &asked, now)), asked: Some(asked) };
        }
        self.log.rows.clone()
    }

    fn list_from_the_top(&mut self, cx: &mut Context<Self>) {
        self.frame.read(cx).page().scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(super) fn show_day(&mut self, day: Option<Date>, cx: &mut Context<Self>) {
        self.log_day = day;
        self.list_from_the_top(cx);
    }

    fn end_batch(&mut self, cx: &mut Context<Self>) {
        let ended = self.batches().end();
        self.reload();
        if let Err(e) = ended {
            self.say(Severity::Critical, format!("The batch could not be ended. {e:#}."));
        }
        cx.notify();
    }
}

fn batch_words(open: &Open, devices: &Devices) -> (&'static str, String) {
    let by = devices.phone(&open.holder.phone).map_or("your phone", |phone| &phone.name);
    let folder = open.repo.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    let (title, end) = match open.batch.kind {
        BatchKind::Rebase => ("Signing the rest of a rebase", ""),
        BatchKind::Run => ("Signing a batch of commits", " while they keep coming"),
    };
    (title, format!("Up to {} more commits in {folder} are signed by {by} without asking{end}.", open.batch.left))
}

pub fn batch_card(view: &SettingsView, cx: &mut Context<SettingsView>) -> Option<SettingsCard> {
    let (title, detail) = batch_words(view.batch.as_ref()?, &view.devices);
    let end = button("end-batch", "End now").on_click(cx.listener(|this, _, _, cx| this.end_batch(cx)));
    Some(settings_card(icons::CLOCK, title, detail).child(end))
}

fn first_day(view: &SettingsView, now: OffsetDateTime) -> Option<Date> {
    view.records.last().and_then(|oldest| on_day(&oldest.time, now)).map(|day| day.first_of_month())
}

pub fn header(view: &SettingsView, cx: &mut Context<SettingsView>) -> Div {
    let now = local_now();
    let tabs = SelectorBar::new("log")
        .items(VIEWS.iter().map(|label| SelectorBarItem::new(*label)))
        .selected_index(Some(view.log_view))
        .on_change(cx.listener(|this, index: &usize, _, cx| {
            this.log_view = *index;
            this.list_from_the_top(cx);
        }));
    let search = AutoSuggestBox::new("search", &view.search).query_icon(icons::SEARCH).on_text_changed({
        let changed = cx.listener(|this, (): &(), _, cx| this.list_from_the_top(cx));
        move |_, _, window, cx| changed(&(), window, cx)
    });
    let search = typed_in(search).debug_selector(|| "search".into()).flex_1();
    let picked = cx.listener(|this, day: &Option<Date>, _, cx| this.show_day(*day, cx));
    let day = CalendarDatePicker::new("day")
        .placeholder("Any day")
        .date(view.log_day)
        .on_date_change(move |day, window, cx| picked(day, window, cx))
        .when_some(first_day(view, now), |picker, first| picker.min_date(first))
        .when_some(today(now), |picker, today| picker.max_date(today));
    let any_day = view.log_day.map(|_| {
        let clear = Button::new("any-day")
            .flex_none()
            .subtle()
            .icon(icons::CANCEL)
            .tooltip("Show every day")
            .accessibility_label("Show every day")
            .on_click(cx.listener(|this, _, _, cx| this.show_day(None, cx)));
        div().debug_selector(|| "any-day".into()).child(clear)
    });
    let bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x_4()
        .gap_y_2()
        .child(div().ml(px(-12.)).child(tabs))
        .child(
            div().flex().items_center().gap_2().w(px(400.)).justify_end().child(day).children(any_day).child(search),
        );
    div().flex().flex_col().gap_2().children(batch_card(view, cx)).child(bar)
}

fn day_heading(title: SharedString, day: Option<Date>, view: &SettingsView, cx: &mut Context<SettingsView>) -> Div {
    let line = div().flex().size_full().items_end();
    let Some(day) = day else {
        return line.pb_1().font_weight(FontWeight::SEMIBOLD).child(title);
    };
    let now = local_now();
    let (me, chosen, first, today) = (cx.entity(), view.log_day, first_day(view, now), today(now));
    let calendar = Flyout::new(move |flyout, _, cx| {
        let calendar = CalendarView::new("calendar")
            .selected_dates([day])
            .display_date(day)
            .corner_radius(cx.winui().radius(keys::OVERLAY_CORNER_RADIUS))
            .when_some(first, |calendar, first| calendar.min_date(first))
            .when_some(today, |calendar, today| calendar.max_date(today))
            .on_selected_dates_changed(move |days, _, cx| {
                flyout.hide(cx);
                // A click on the marked day unmarks it.
                let day = days.first().copied().or(chosen.is_none().then_some(day));
                me.update(cx, |this, cx| this.show_day(day, cx));
            });
        let [left, top, right, bottom] = cx.winui().edges(keys::FLYOUT_CONTENT_PADDING);
        div().ml(-left).mt(-top).mr(-right).mb(-bottom).child(calendar)
    });
    let heading = Button::new(SharedString::from(format!("day-{day}")))
        .flex_none()
        .subtle()
        .drop_down()
        .accessibility_label(format!("{title}, choose another day"))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .flyout(calendar.placement(FlyoutPlacement::BottomEdgeAlignedLeft));
    line.child(heading.ml(px(-11.)))
}

fn nothing(view: &SettingsView, words: &str, cx: &mut Context<SettingsView>) -> SettingsCard {
    if view.log_day.is_some() {
        let all = button("all-days", "Show every day").on_click(cx.listener(|this, _, _, cx| this.show_day(None, cx)));
        return settings_card(icons::HISTORY, "Nothing on this day", "Choose another one, or see them all.").child(all);
    }
    let (title, about) = match view.log_view {
        _ if !words.trim().is_empty() => ("Nothing found", "Search by title, repository, branch or commit."),
        0 => ("No commits yet", "The next one git signs shows up here."),
        1 => ("Nothing here", "Commits you deny, or do not answer in time, are listed here."),
        _ => ("Nothing here", "Settings you change and phones you link are listed here."),
    };
    settings_card(icons::HISTORY, title, about)
}

// Only the rows in sight are made, so the list can be as long as it is.
pub fn render(view: &mut SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let now = local_now();
    let rows = view.rows(now, cx);
    if rows.is_empty() {
        let words = view.search.read(cx).value();
        return div().pt_4().child(nothing(view, &words, cx));
    }
    let (me, shown, heights): (Entity<SettingsView>, _, _) = (cx.entity(), rows.clone(), rows.clone());
    let row = move |at: usize, _: &mut _, cx: &mut App| -> AnyElement {
        me.update(cx, |this, cx| match &shown[at] {
            Row::Day { title, day, .. } => day_heading(title.clone(), *day, this, cx).into_any_element(),
            Row::Record(record, _) => record::card(record, now, false, t, cx),
        })
    };
    let list = ItemsRepeater::new("rows", rows.len(), row)
        .layout(RepeaterLayout::Stack { vertical: true, spacing: GAP })
        .item_size(move |at, _, _| size(0., heights[at].height()));
    div().child(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_needs_every_word_somewhere() {
        let record =
            Record { subject: Some("fix: stop the Loop".into()), repo: Some("Nod".into()), ..Record::default() };
        for wanted in ["", "loop", "nod fix", " LOOP  nod "] {
            assert!(matches(&record, wanted), "{wanted}");
        }
        assert!(!matches(&record, "loop other"));
    }

    #[test]
    fn each_view_shows_its_own_kind() {
        let commit = |outcome| Record { outcome: Some(outcome), ..Record::default() };
        let event = Record { event: Some("linked".into()), ..Record::default() };
        let views = |record: &Record| [0, 1, 2].map(|view| belongs(record, view));
        assert_eq!(views(&commit(Outcome::Signed)), [true, false, false]);
        for outcome in [Outcome::Denied, Outcome::TimedOut, Outcome::Failed] {
            assert_eq!(views(&commit(outcome)), [true, true, false]);
        }
        assert_eq!(views(&event), [false, false, true]);
    }
}
