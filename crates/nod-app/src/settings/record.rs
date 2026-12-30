use super::wording::{describe, when, Entry, Mark, Mood};
use super::SettingsView;
use crate::ui::controls::{badged, caption, click, icon, opening_card};
use crate::ui::theme::{Theme, Tone};
use gpui_kit::{div, prelude::*, px, AnyElement, Context, ElementId, SharedString};
use gpui_kit_winui::SettingsCard;
use nod_core::audit::Record;
use std::rc::Rc;
use time::OffsetDateTime;

const WITHOUT_WORDS: f32 = 68.;
const LINE: f32 = 16.;

fn lines(entry: &Entry) -> impl Iterator<Item = &String> {
    [Some(&entry.detail).filter(|text| !text.is_empty()), entry.note.as_ref()].into_iter().flatten()
}

// How tall the card is, for a list that has to know before it is drawn.
pub fn height(record: &Record) -> f32 {
    WITHOUT_WORDS.max(54. + LINE * lines(&describe(record)).count() as f32)
}

pub fn tone(mood: Mood, t: Theme) -> Tone {
    match mood {
        Mood::Good => t.success,
        Mood::Bad => t.critical,
        Mood::Warn => t.caution,
        Mood::Neutral => Tone { fg: t.text_secondary, bg: t.divider },
    }
}

pub fn picture(entry: &Entry, size: f32, t: Theme) -> AnyElement {
    match entry.mark {
        Mark::Glyph(glyph) => icon(glyph, size, t.text_secondary).into_any_element(),
        Mark::Badged(picture, badge) => badged(picture, badge, tone(entry.mood, t), size, t).into_any_element(),
    }
}

pub fn card(
    record: &Rc<Record>,
    now: OffsetDateTime,
    with_day: bool,
    t: Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let entry = describe(record);
    let picture = picture(&entry, 20., t);
    let about = div().children(lines(&entry).map(|text| div().truncate().child(SharedString::from(text.clone()))));
    let (day, clock) = when(&record.time, now);
    let time = if with_day { format!("{day} {clock}") } else { clock };
    let end = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .items_end()
        .max_w(px(260.))
        .when(!entry.outcome.is_empty(), |end| end.child(caption(entry.outcome, t).truncate().text_color(t.text)))
        .child(caption(time, t));
    let name = SharedString::from(entry.title);
    let card = SettingsCard::new("record")
        .icon_element(picture)
        .header(div().truncate().child(name.clone()))
        .description(about)
        .child(end);
    let id = format!("{} {}", record.time, record.id.as_deref().unwrap_or(&name));
    let row = div().debug_selector(|| id.clone()).id(ElementId::from(SharedString::from(id.clone())));
    if record.event.is_some() {
        return row.child(card).into_any_element();
    }
    let opens = record.clone();
    let open = click(cx.listener(move |this, _, window, cx| this.open_commit(opens.clone(), window, cx)));
    row.child(opening_card(card, name, open, t)).into_any_element()
}
