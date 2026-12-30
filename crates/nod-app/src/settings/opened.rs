use super::wording::{describe, local_now, when};
use super::{record, Place, SettingsView};
use crate::ui::commit::{self, chip, Changed, File};
use crate::ui::controls::{
    button, caption, disc, group_header, icon, icons, info_bar, link, section, settings_card, standing, Severity,
};
use crate::ui::diff::{self, Row};
use crate::ui::theme::{Theme, DISPLAY_FONT};
use gpui_kit::{
    canvas, div, point, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, Div, FontWeight, ScrollHandle,
    SharedString, Window,
};
use gpui_kit_winui::{BreadcrumbBar, ListView, PersonPicture, SelectionMode, SettingsCard, TextBlock, TextWrapping};
use nod_core::audit::{Outcome, Record};
use nod_core::diff::Diff;
use nod_core::past::Past;
use nod_protocol::object::visible;
use std::path::PathBuf;
use std::rc::Rc;

const FILES_SHOWN: usize = 50;
const PERSON: f32 = 24.;

// How deep a commit is opened: the commit itself, or the changes in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Depth {
    Commit,
    Changes,
}

pub(super) struct Opened {
    record: Rc<Record>,
    looked: bool,
    past: Option<Past>,
    diff: Option<Diff>,
    rows: Vec<Row>,
    width: f32,
    go_to: Option<String>,
    scroll: ScrollHandle,
}

// Where a commit may be: the folder it was made in, wherever its repo was seen since, or beside a repo that is known.
fn folders(record: &Record, records: &[Rc<Record>], last: Option<PathBuf>) -> Vec<PathBuf> {
    let same = records.iter().filter(|other| other.repo == record.repo).filter_map(|other| other.folder.clone());
    let known = records.iter().filter_map(|other| other.folder.as_ref()).chain(&last);
    let beside = known.filter_map(|folder| Some(folder.parent()?.join(record.repo.as_ref()?)));
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in record.folder.clone().into_iter().chain(same).chain(beside).chain(last.clone()) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

fn changed(record: &Record, past: Option<&Past>) -> Option<Changed> {
    let (size, files, lines) = match past {
        Some(past) => (Some(past.changed), &past.files, &past.lines),
        None => (record.changed, &record.files, &record.lines),
    };
    let (count, added, removed) = size.filter(|(count, _, _)| *count > 0)?;
    let files = files.iter().take(FILES_SHOWN).enumerate();
    let files = files.map(|(at, path)| File { path: visible(path), lines: lines.get(at).copied() }).collect();
    Some(Changed { count, added, removed, files })
}

impl SettingsView {
    pub(super) fn open_commit(&mut self, record: Rc<Record>, window: &mut Window, cx: &mut Context<Self>) {
        let folders = folders(&record, &self.records, self.batches().last_repo());
        let id = record.id.clone().filter(|_| record.tag.is_none());
        self.opened = Some(Opened {
            record: record.clone(),
            looked: false,
            past: None,
            diff: None,
            rows: Vec::new(),
            width: 0.,
            go_to: None,
            scroll: ScrollHandle::new(),
        });
        self.go_deep(Some(Depth::Commit), window, cx);
        cx.spawn(async move |this, cx| {
            let past = cx.background_executor().spawn(async move { Past::read(&folders, &id?) }).await;
            let found = past.clone();
            this.update(cx, |this, cx| {
                this.learn(&record, cx, |opened| (opened.looked, opened.past) = (true, found));
            })?;
            let diff = cx.background_executor().spawn(async move { past?.diff() }).await;
            this.update(cx, |this, cx| this.learn(&record, cx, |opened| opened.diff = diff))
        })
        .detach();
    }

    fn learn(&mut self, record: &Rc<Record>, cx: &mut Context<Self>, learn: impl FnOnce(&mut Opened)) {
        if let Some(opened) = self.opened.as_mut().filter(|opened| Rc::ptr_eq(&opened.record, record)) {
            learn(opened);
            cx.notify();
        }
    }

    pub(super) fn go_deep(&mut self, depth: Option<Depth>, window: &mut Window, cx: &mut Context<Self>) {
        (self.depth, self.message, self.last_message, self.copied) = (depth, None, None, None);
        // What was clicked goes away with its page, and the keys must still arrive.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.depth {
            Some(Depth::Changes) => self.go_deep(Some(Depth::Commit), window, cx),
            Some(Depth::Commit) => self.go_deep(None, window, cx),
            None => {}
        }
    }

    fn read_changes(&mut self, file: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = &mut self.opened else { return };
        opened.go_to = file;
        opened.scroll.set_offset(point(px(0.), px(0.)));
        self.go_deep(Some(Depth::Changes), window, cx);
    }

    fn copy(&mut self, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.copied = Some(text.to_string());
        cx.notify();
    }

    fn fit_changes(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = &mut self.opened else { return };
        let Some(diff) = &opened.diff else { return };
        if opened.width != width {
            (opened.rows, opened.width) = (diff::rows(diff, width, cx), width);
        } else if let Some(file) = opened.go_to.take() {
            // Only now: the frame before had no rows to scroll through.
            let at = diff::place_of(&opened.rows, &file).unwrap_or_default();
            opened.scroll.set_offset(point(px(0.), -at));
        } else {
            return;
        }
        window.request_animation_frame();
    }
}

pub(super) fn trail(view: &SettingsView, depth: Depth, cx: &mut Context<SettingsView>) -> BreadcrumbBar {
    let what = match view.opened.as_ref().is_some_and(|opened| opened.record.tag.is_some()) {
        true => "Tag",
        false => "Commit",
    };
    let items = [view.page.title(), what, "Changes"];
    let go = cx.listener(|this, at: &usize, window, cx| {
        this.go_deep((*at > 0).then_some(Depth::Commit), window, cx);
    });
    BreadcrumbBar::new("trail")
        .items(items.into_iter().take(if depth == Depth::Changes { 3 } else { 2 }))
        .on_item_click(move |at, window, cx| go(&at, window, cx))
}

fn heading(text: &str, t: Theme) -> Div {
    div()
        .font_family(DISPLAY_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(24.))
        .line_height(px(32.))
        .child(commit::title(text, t))
}

fn said(id: &'static str, text: &str) -> TextBlock {
    TextBlock::new(text.to_string()).id(id).selectable(true).text_wrapping(TextWrapping::Wrap)
}

fn head(opened: &Opened, t: Theme) -> Div {
    let (record, past) = (&opened.record, opened.past.as_ref());
    let entry = describe(record);
    let picture = disc(record::picture(&entry, 28., t), record::tone(entry.mood, t), 56.);
    let (day, clock) = when(&record.time, local_now());
    let line = [Some(entry.outcome).filter(|outcome| !outcome.is_empty()), Some(format!("{day} at {clock}"))];
    let line = line.into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    let why = record.reason.as_ref().filter(|_| record.outcome == Some(Outcome::Denied)).map(|why| {
        let mark = div().flex_shrink_0().pt(px(3.)).child(icon(icons::COMMENT, 14., t.text_secondary));
        div().flex().gap_2().child(mark).child(div().flex_1().min_w(px(0.)).child(said("why", why)))
    });
    let body = match past {
        Some(past) => Some(visible(past.object.body())),
        None => record.body.clone(),
    };
    let body = body.filter(|body| !body.is_empty()).map(|body| said("body", &body));
    let author = past.map(|past| visible(&past.object.author.name)).or_else(|| record.author.clone());
    let author = author.map(|name| {
        let picture = PersonPicture::new().diameter(px(PERSON)).display_name(name.clone());
        div().flex().items_center().gap_2().mr_2().child(picture).child(SharedString::from(name))
    });
    let mark = |glyph| icon(glyph, 14., t.text_secondary).into_any_element();
    let chips = [
        record.repo.as_ref().map(|repo| chip(commit::mark("repo", t), repo, t)),
        record.branch.as_ref().map(|branch| chip(commit::mark("branch", t), branch, t)),
        record.program.as_ref().map(|program| chip(mark(icons::PROGRAM), program, t)),
    ];
    let about = div().flex().flex_wrap().items_center().gap_2().children(author).children(chips.into_iter().flatten());
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .gap_3()
        .child(div().flex().flex_col().gap_1().child(heading(&entry.title, t)).child(caption(line, t)))
        .children(why)
        .children(body)
        .child(about);
    div().flex().flex_shrink_0().items_start().gap_5().pt_1().child(picture).child(words)
}

fn files(opened: &Opened, t: Theme, cx: &mut Context<SettingsView>) -> Option<Div> {
    let Some(changed) = changed(&opened.record, opened.past.as_ref()) else {
        let unknown = opened.looked && opened.record.changed.is_none() && opened.past.is_none();
        let old = unknown && opened.record.tag.is_none() && opened.record.outcome == Some(Outcome::Signed);
        return old.then(|| {
            div().flex().flex_col().child(group_header("Files")).child(settings_card(
                icons::DOCUMENT,
                "The files of this commit were not kept",
                "Newer commits keep theirs.",
            ))
        });
    };
    let readable = opened.diff.is_some();
    let all = readable.then(|| {
        link("changes", "Read the changes")
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.read_changes(None, window, cx)))
    });
    let paths: Vec<_> = changed.files.iter().map(|file| file.path.clone()).collect();
    let read = cx.listener(move |this, at: &usize, window, cx| {
        this.read_changes(paths.get(*at).cloned(), window, cx);
    });
    let list = ListView::new("files")
        .selection_mode(SelectionMode::None)
        .items(changed.files.iter().map(|file| commit::file(file, t)))
        .when(readable, |list| list.on_item_click(move |at, window, cx| read(&at, window, cx)));
    let more = changed.unnamed();
    let more = (more > 0).then(|| caption(format!("and {} more", commit::files(more)), t).px_4().pt_1().pb_2());
    let card = t
        .panel()
        .flex()
        .flex_col()
        .child(commit::size(&changed, t).px_4().h(px(44.)))
        .child(div().border_t_1().border_color(t.divider).py_1().child(list).children(more));
    Some(div().flex().flex_col().child(section(commit::files(changed.count), all)).child(card))
}

fn answers(view: &SettingsView, record: &Record, t: Theme) -> Option<Div> {
    let tile = |(at, (name, did)): (usize, (&str, &str))| {
        let phone = view.devices.phones.iter().any(|phone| phone.name == name);
        let words: AnyElement = match did {
            "approved" => standing(Severity::Success, "Approved", t).into_any_element(),
            "denied" => standing(Severity::Critical, "Denied", t).into_any_element(),
            other => caption(super::wording::sentence(other).trim_end_matches('.').to_string(), t).into_any_element(),
        };
        let card = SettingsCard::new(("answer", at))
            .icon(if phone { icons::PHONE } else { icons::PC })
            .header(SharedString::from(name.to_string()))
            .description(words);
        div().flex_1().min_w(px(240.)).child(card)
    };
    let mut asked: Vec<_> = record.devices.iter().map(|device| (device.name.as_str(), device.did.as_str())).collect();
    if asked.is_empty() {
        asked.extend(record.signed_by.as_deref().map(|name| (name, "approved")));
    }
    (!asked.is_empty()).then(|| {
        let tiles = div().flex().flex_wrap().gap_2().children(asked.into_iter().enumerate().map(tile));
        div().flex().flex_col().gap_1().child(group_header("Who answered")).child(tiles)
    })
}

fn signature(view: &SettingsView, record: &Record, cx: &mut Context<SettingsView>) -> Option<Div> {
    let rows = [(icons::TAG, "Commit", &record.id), (icons::KEY, "Signed with", &record.key)];
    let mut rows = rows.into_iter().filter_map(|(mark, name, text)| Some((mark, name, text.as_ref()?))).peekable();
    rows.peek()?;
    let cards = rows.map(|(mark, name, text)| {
        let copied = view.copied.as_ref() == Some(text);
        let copy = {
            let text = text.clone();
            cx.listener(move |this: &mut SettingsView, _: &ClickEvent, _, cx| this.copy(&text, cx))
        };
        settings_card(mark, name, text.clone())
            .child(button(name, if copied { "Copied" } else { "Copy" }).on_click(copy))
    });
    Some(div().flex().flex_col().gap_1().child(group_header("Signature")).children(cards.collect::<Vec<_>>()))
}

pub(super) fn render(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let Some(opened) = &view.opened else { return div() };
    let record = &opened.record;
    let note = describe(record).note.filter(|_| record.outcome != Some(Outcome::Denied));
    let severity = if record.outcome == Some(Outcome::Failed) { Severity::Critical } else { Severity::Caution };
    let note = note.map(|note| div().pt_4().child(info_bar("note", severity, &note).closable(false)));
    div()
        .flex()
        .flex_col()
        .child(head(opened, t))
        .children(note)
        .children(files(opened, t, cx))
        .children(answers(view, record, t))
        .children(signature(view, record, cx))
}

pub(super) fn changes(view: &SettingsView, t: Theme, cx: &mut Context<SettingsView>) -> Div {
    let Some(opened) = &view.opened else { return div() };
    let this = cx.entity().downgrade();
    let measure = canvas(
        move |bounds, window, cx| {
            this.update(cx, |this, cx| this.fit_changes(f32::from(bounds.size.width), window, cx)).ok();
        },
        |_, _, _, _| {},
    );
    let size = changed(&opened.record, opened.past.as_ref()).map(|changed| {
        div().flex().flex_shrink_0().gap_3().child(caption(commit::files(changed.count), t)).child(commit::counts(
            changed.added,
            changed.removed,
            t,
        ))
    });
    let title = div().flex_1().min_w(px(0.)).truncate().font_weight(FontWeight::SEMIBOLD);
    let title = title.child(commit::title(&describe(&opened.record).title, t));
    div()
        .flex()
        .flex_col()
        .size_full()
        .gap_3()
        .child(div().flex().flex_shrink_0().items_center().gap_4().child(title).children(size))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(measure.absolute().size_full())
                .child(diff::view(&opened.rows, &opened.scroll, t)),
        )
}

pub(super) fn place(depth: Depth) -> Place {
    match depth {
        Depth::Commit => Place::Commit,
        Depth::Changes => Place::Changes,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::settings, Page};
    use super::*;
    use gpui_kit::TestAppContext;
    use nod_core::testing::Repo;

    #[gpui_kit::test]
    fn an_older_commit_is_read_from_git_and_a_file_leads_to_its_changes(cx: &mut TestAppContext) {
        let repo = Repo::new();
        repo.write("a.txt", &"one line of many\n".repeat(200));
        repo.write("b.txt", "b\n");
        repo.commit("Add both");
        let (view, _dir, cx) = settings(cx, Page::Activity);
        let record = Record {
            id: Some(repo.git(&["rev-parse", "HEAD"])),
            folder: Some(repo.path()),
            outcome: Some(Outcome::Signed),
            ..Record::default()
        };
        cx.update(|window, cx| view.update(cx, |view, cx| view.open_commit(Rc::new(record), window, cx)));
        cx.run_until_parked();
        let files = view.read_with(cx, |view, _| view.opened.as_ref().unwrap().past.as_ref().unwrap().files.clone());
        assert_eq!(files, ["a.txt", "b.txt"]);

        cx.update(|window, cx| view.update(cx, |view, cx| view.read_changes(Some("b.txt".into()), window, cx)));
        for _ in 0..4 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        let scroll = view.read_with(cx, |view, _| view.opened.as_ref().unwrap().scroll.offset().y);
        assert!(scroll < px(-2000.), "{scroll:?}");
    }

    #[test]
    fn a_commit_is_looked_for_where_it_was_made_and_then_where_its_repo_is_now() {
        let made = |repo: &str, folder: Option<&str>| {
            let folder = folder.map(PathBuf::from);
            Rc::new(Record { repo: Some(repo.into()), folder, ..Record::default() })
        };
        let log =
            [made("a", Some("new/a")), made("b", Some("x/b")), made("a", Some("old/a")), made("a", Some("new/a"))];
        let look = |record: &Record| folders(record, &log, Some("y/last".into()));
        let paths = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(look(&made("a", Some("old/a"))), paths(&["old/a", "new/a", "x/a", "y/a", "y/last"]));
        assert_eq!(look(&made("c", None)), paths(&["new/c", "x/c", "old/c", "y/c", "y/last"]));
    }

    #[test]
    fn the_files_come_from_the_log_when_git_does_not_have_the_commit() {
        let files = vec!["a.rs".to_string(), "b.png".into()];
        let record = Record { changed: Some((3, 38, 12)), files, lines: vec![(30, 12)], ..Record::default() };
        let shown = changed(&record, None).unwrap();
        assert_eq!(shown.files.iter().map(|file| file.lines).collect::<Vec<_>>(), [Some((30, 12)), None]);
        assert_eq!((shown.count, shown.added, shown.removed, shown.unnamed()), (3, 38, 12, 1));
        assert!(changed(&Record { changed: Some((0, 0, 0)), ..Record::default() }, None).is_none());
        assert!(changed(&Record::default(), None).is_none());
    }
}
