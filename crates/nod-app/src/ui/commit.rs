use super::controls::{focus_ring, icon, icons, Click};
use super::theme::Theme;
use gpui_kit::{
    div, font, prelude::*, px, svg, AnyElement, App, Div, FontWeight, HighlightStyle, Role, SharedString, StyledText,
    TextRun, WindowTextSystem,
};
use gpui_kit_winui::tool_tip;

pub const SMALL: f32 = 18.;
pub const CHIP: f32 = 26.;
const SUMMARY: f32 = 40.;
const FILE: f32 = 26.;
const CARD_END: f32 = 8.;
const CARD_PAD: f32 = 12.;
const BAR: f32 = 6.;
const BAR_GAP: f32 = 2.;
// The smaller side stays visible next to a large one.
const LEAST: f32 = 0.04;
const WARNING: f32 = 22.;
const WARNING_PAD: f32 = 7.;

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub lines: Option<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub count: u32,
    pub added: u32,
    pub removed: u32,
    pub files: Vec<File>,
}

pub fn files(count: u32) -> String {
    format!("{count} {}", if count == 1 { "file" } else { "files" })
}

// How many letters of a title say what kind of change it is, as in `feat(ui)!:`.
fn kind_of_change(title: &str) -> usize {
    let Some(at) = title.find(':') else { return 0 };
    let head = title[..at].strip_suffix('!').unwrap_or(&title[..at]);
    let word = match head.split_once('(') {
        Some((word, scope)) if scope.find(')') == Some(scope.len() - 1) => word,
        Some(_) => return 0,
        None => head,
    };
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic()) {
        at + 1
    } else {
        0
    }
}

pub fn title(text: &str, p: Theme) -> StyledText {
    let accent = HighlightStyle { color: Some(p.accent.into()), ..HighlightStyle::default() };
    let marked = kind_of_change(text);
    StyledText::new(SharedString::from(text.to_string())).with_highlights((marked > 0).then_some((0..marked, accent)))
}

// How many rows a text takes when it is drawn.
pub fn rows(text: &str, family: &'static str, weight: FontWeight, size: f32, room: f32, cx: &App) -> usize {
    let mut face = font(family);
    face.weight = weight;
    let run = TextRun { len: text.len(), font: face, ..TextRun::default() };
    WindowTextSystem::new(cx.text_system().clone())
        .shape_text(SharedString::from(text.to_string()), px(size), &[run], Some(px(room)), None)
        .map_or(1, |lines| lines.iter().map(|line| 1 + line.wrap_boundaries().len()).sum())
}

pub fn mark(name: &'static str, p: Theme) -> AnyElement {
    svg().path(name).size(px(14.)).flex_shrink_0().text_color(p.text_secondary).into_any_element()
}

pub fn chip(mark: AnyElement, text: &str, p: Theme) -> Div {
    div()
        .flex()
        .items_center()
        .min_w(px(0.))
        .gap_1p5()
        .h(px(CHIP))
        .px_2()
        .rounded(px(4.))
        .bg(p.control)
        .border_1()
        .border_color(p.control_stroke)
        .text_size(px(12.))
        .child(mark)
        .child(div().min_w(px(0.)).truncate().child(SharedString::from(text.to_string())))
}

fn small() -> Div {
    div().flex_shrink_0().text_size(px(12.)).line_height(px(SMALL))
}

pub fn counts(added: u32, removed: u32, p: Theme) -> Div {
    small()
        .flex()
        .gap_2()
        .children((added > 0).then(|| div().text_color(p.success.fg).child(format!("+{added}"))))
        .children((removed > 0).then(|| div().text_color(p.critical.fg).child(format!("-{removed}"))))
}

fn change_bar(added: u32, removed: u32, p: Theme) -> Div {
    let all = (added + removed).max(1) as f32;
    let share = |lines: u32| if lines == 0 { 0. } else { (lines as f32 / all).max(LEAST) };
    let (more, less) = (share(added), share(removed));
    let part = |share: f32, ink| {
        let mut part = div().h_full().flex_basis(px(0.)).bg(ink);
        part.style().flex_grow = Some(share);
        (share > 0.).then_some(part)
    };
    let corner = px(BAR / 2.);
    div()
        .flex()
        .flex_1()
        .h(px(BAR))
        .gap(px(BAR_GAP))
        .rounded(corner)
        .overflow_hidden()
        .children(part(more, p.success.fg).map(|part| part.rounded(corner)))
        .children(part(less, p.critical.fg).map(|part| part.rounded(corner)))
}

fn kind_of_file(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(String::new(), |(_, kind)| kind.chars().take(4).collect::<String>().to_uppercase())
}

fn plate(path: &str, p: Theme) -> Div {
    let kind = kind_of_file(path);
    let tint = p.tint(&kind);
    let face: AnyElement = if kind.is_empty() {
        icon(icons::DOCUMENT, 11., tint.fg).into_any_element()
    } else {
        div().child(kind).into_any_element()
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(38.))
        .h(px(SMALL))
        .rounded(px(3.))
        .bg(tint.bg)
        .text_size(px(10.))
        .line_height(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tint.fg)
        .child(face)
}

pub fn file(file: &File, p: Theme) -> Div {
    let (folder, name) = file.path.rsplit_once('/').map_or(("", file.path.as_str()), |(folder, name)| (folder, name));
    let folder = (!folder.is_empty()).then(|| {
        // The folder gives way long before the name does.
        let mut folder = div().min_w(px(0.)).truncate().text_ellipsis_start().child(format!("{folder}/"));
        folder.style().flex_shrink = Some(1000.);
        folder.text_color(p.text_secondary)
    });
    let path = small()
        .flex()
        .flex_1()
        .min_w(px(0.))
        .children(folder)
        .child(div().min_w(px(0.)).truncate().child(SharedString::from(name.to_string())));
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.))
        .h(px(FILE))
        .child(plate(&file.path, p))
        .child(path)
        .children(file.lines.map(|(added, removed)| counts(added, removed, p)))
}

impl Changed {
    pub fn unnamed(&self) -> u32 {
        self.count.saturating_sub(self.files.len() as u32)
    }

    fn rows(&self) -> usize {
        self.files.len() + usize::from(self.unnamed() > 0 && !self.files.is_empty())
    }

    pub fn height(&self) -> f32 {
        let list = if self.rows() > 0 { self.rows() as f32 * FILE + CARD_END } else { 0. };
        2. + SUMMARY + list
    }
}

// How much was added and removed, as a bar and in numbers.
pub fn size(changed: &Changed, p: Theme) -> Div {
    let (added, removed) = (changed.added, changed.removed);
    div().flex().items_center().gap_3().child(change_bar(added, removed, p)).child(counts(added, removed, p))
}

fn inside(changed: &Changed, opens: bool, p: Theme) -> Vec<Div> {
    let count = small().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(files(changed.count));
    let summary = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .h(px(SUMMARY))
        .child(count)
        .child(size(changed, p).flex_1())
        .children(opens.then(|| icon(icons::CHEVRON_RIGHT, 12., p.text_secondary)));
    let more = (changed.rows() > changed.files.len()).then(|| {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(FILE))
            .child(small().text_color(p.text_secondary).child(format!("and {} more", changed.unnamed())))
    });
    let list = changed.files.iter().map(|named| file(named, p)).chain(more);
    [summary].into_iter().chain(list).collect()
}

pub fn card(changed: &Changed, read: Option<(&'static str, Click)>, p: Theme) -> AnyElement {
    let card = p
        .panel()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .h(px(changed.height()))
        .px(px(CARD_PAD))
        .overflow_hidden()
        .children(inside(changed, read.is_some(), p));
    let Some((name, open)) = read else { return card.into_any_element() };
    card.id("read")
        .role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .cursor_pointer()
        .hover(move |card| card.bg(p.control_hover))
        .focus_visible(move |card| card.shadow(focus_ring(p)))
        .tooltip(tool_tip(name))
        .on_click(move |event, window, cx| open(event, window, cx))
        .into_any_element()
}

pub fn warnings_height(count: usize) -> f32 {
    2. * WARNING_PAD + count as f32 * WARNING + 2.
}

pub fn warnings(texts: &[String], p: Theme) -> Div {
    let line = |text: &String| {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(10.))
            .h(px(WARNING))
            .child(icon(icons::WARNING, 14., p.caution.fg))
            .child(small().flex_1().min_w(px(0.)).text_size(px(13.)).truncate().child(SharedString::from(text.clone())))
    };
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .h(px(warnings_height(texts.len())))
        .px(px(CARD_PAD))
        .py(px(WARNING_PAD))
        .rounded(px(4.))
        .bg(p.caution.bg)
        .border_1()
        .border_color(p.card_stroke)
        .children(texts.iter().map(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_of_change_is_read_as_on_the_phone() {
        for (title, kind) in [
            ("feat: a", "feat:"),
            ("fix(ui): b", "fix(ui):"),
            ("feat(a b)!: c", "feat(a b)!:"),
            ("chore!: d", "chore!:"),
        ] {
            assert_eq!(&title[..kind_of_change(title)], kind);
        }
        for title in ["Fix the login", "a b: c", ": x", "fix(ui: b", "fix(a)b: c", "v1.2: x", ""] {
            assert_eq!(kind_of_change(title), 0, "{title}");
        }
    }

    #[test]
    fn a_file_is_labelled_by_its_ending() {
        for (path, kind) in [("src/a.rs", "RS"), (".env", "ENV"), ("a.b/Makefile", ""), ("x.properties", "PROP")] {
            assert_eq!(kind_of_file(path), kind, "{path}");
        }
    }

    #[test]
    fn files_the_pc_did_not_name_are_counted() {
        let named =
            |names: usize| (0..names).map(|at| File { path: format!("{at}.rs"), lines: None }).collect::<Vec<_>>();
        let changed = |count, names| Changed { count, added: 1, removed: 0, files: named(names) };
        assert_eq!((changed(3, 3).unnamed(), changed(3, 3).rows()), (0, 3));
        assert_eq!((changed(175, 3).unnamed(), changed(175, 3).rows()), (172, 4));
        assert_eq!(changed(5, 0).rows(), 0);
        assert_eq!((files(1), files(2)), ("1 file".into(), "2 files".into()));
    }
}
