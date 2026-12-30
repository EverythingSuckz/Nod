use super::theme::Theme;
use gpui_kit::{div, font, prelude::*, px, AnyElement, App, FontWeight, Pixels, ScrollHandle, SharedString};
use gpui_kit_winui::{ScrollBarVisibility, ScrollViewer};
use nod_core::diff::{Diff, Line};
use std::collections::HashMap;

const FONT: &str = "Cascadia Mono";
const TEXT: f32 = 12.;
const ROW: f32 = 18.;
const PAD: f32 = 12.;
const BAR: f32 = 14.;
const CUT: &str = "There is more than can be shown here. Read the rest with git before you approve.";
const SPARE: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    kind: Line,
    text: SharedString,
}

struct Ruler<F> {
    ask: F,
    known: HashMap<char, f32>,
}

impl<F: FnMut(char) -> f32> Ruler<F> {
    fn new(ask: F) -> Self {
        Self { ask, known: HashMap::new() }
    }

    fn of(&mut self, c: char) -> f32 {
        *self.known.entry(c).or_insert_with(|| (self.ask)(c))
    }

    fn pieces(&mut self, text: &str, room: f32) -> Vec<String> {
        let (mut pieces, mut width) = (vec![String::new()], 0.);
        for c in text.chars() {
            let wide = self.of(c);
            if width > 0. && width + wide > room {
                pieces.push(String::new());
                width = 0.;
            }
            width += wide;
            pieces.last_mut().expect("there is always one").push(c);
        }
        pieces
    }
}

fn broken<F: FnMut(char) -> f32>(diff: &Diff, room: f32, mut ruler: Ruler<F>) -> Vec<Row> {
    let mut rows = Vec::with_capacity(diff.lines.len());
    let space = ruler.of(' ');
    for (kind, text) in &diff.lines {
        let mark = match kind {
            Line::Added => "+ ",
            Line::Removed => "- ",
            Line::Same => "  ",
            Line::File | Line::Hunk | Line::Note => "",
        };
        for (at, piece) in ruler.pieces(text, room - space * mark.len() as f32).into_iter().enumerate() {
            let mark = if at == 0 { mark } else { &"  "[..mark.len()] };
            rows.push(Row { kind: *kind, text: format!("{mark}{piece}").into() });
        }
    }
    if diff.cut {
        for piece in ruler.pieces(CUT, room) {
            rows.push(Row { kind: Line::Note, text: piece.into() });
        }
    }
    rows
}

pub fn rows(diff: &Diff, width: f32, cx: &App) -> Vec<Row> {
    let text = cx.text_system().clone();
    let face = text.resolve_font(&font(FONT));
    let ruler = Ruler::new(move |c| f32::from(text.layout_width(face, px(TEXT), c)));
    broken(diff, width - 2. * PAD - BAR, ruler)
}

// How far down the changes to a file begin.
pub fn place_of(rows: &[Row], file: &str) -> Option<Pixels> {
    let named = |row: &Row| {
        let rest = row.text.strip_prefix(file).filter(|_| row.kind == Line::File)?;
        (rest.is_empty() || rest.starts_with(" (")).then_some(())
    };
    rows.iter().position(|row| named(row).is_some()).map(|at| px(at as f32 * ROW))
}

fn row(row: &Row, t: Theme) -> AnyElement {
    let ink = match row.kind {
        Line::File | Line::Same => t.text,
        Line::Hunk => t.text_secondary,
        Line::Note => t.caution.fg,
        Line::Added => t.success.fg,
        Line::Removed => t.critical.fg,
    };
    div()
        .flex_shrink_0()
        .h(px(ROW))
        .px(px(PAD))
        .whitespace_nowrap()
        .text_color(ink)
        .when(row.kind == Line::File, |row| row.font_weight(FontWeight::BOLD).bg(t.divider))
        .child(row.text.clone())
        .into_any_element()
}

pub fn view(rows: &[Row], scroll: &ScrollHandle, t: Theme) -> AnyElement {
    let above = (-f32::from(scroll.offset().y) / ROW).max(0.) as usize;
    let tall = (f32::from(scroll.bounds().size.height) / ROW) as usize;
    let from = above.saturating_sub(SPARE).min(rows.len());
    let to = (above + tall.max(SPARE) + SPARE).min(rows.len());
    let gap = |count: usize| div().flex_shrink_0().h(px(count as f32 * ROW));
    let lines = div()
        .flex()
        .flex_col()
        .font_family(FONT)
        .text_size(px(TEXT))
        .line_height(px(ROW))
        .child(gap(from))
        .children(rows[from..to].iter().map(|line| row(line, t)))
        .child(gap(rows.len() - to));
    div()
        .relative()
        .flex_1()
        .bg(t.card)
        .min_h(px(0.))
        .overflow_hidden()
        .border_1()
        .border_color(t.divider)
        .child(
            ScrollViewer::new("changes")
                .size_full()
                .vertical_bar(ScrollBarVisibility::Visible)
                .track_scroll(scroll)
                .child(lines),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruler() -> Ruler<impl FnMut(char) -> f32> {
        Ruler::new(|c| if c > '\u{2e80}' { 2. } else { 1. })
    }

    #[test]
    fn a_long_line_goes_on_in_the_next_row_and_keeps_its_mark_once() {
        let diff = Diff { lines: vec![(Line::File, "a.rs".into()), (Line::Added, "abcdefgh".into())], cut: false };
        let rows = broken(&diff, 7., ruler());
        let texts: Vec<_> = rows.iter().map(|row| row.text.to_string()).collect();
        assert_eq!(texts, ["a.rs", "+ abcde", "  fgh"]);
        assert!(rows[1].kind == Line::Added && rows[2].kind == Line::Added);
    }

    #[test]
    fn a_line_is_broken_by_how_wide_it_is_and_an_empty_one_is_a_row() {
        assert_eq!(ruler().pieces("\u{4f60}\u{597d}a", 4.), ["\u{4f60}\u{597d}", "a"]);
        assert_eq!(ruler().pieces("\u{4f60}a", 1.), ["\u{4f60}", "a"]);
        assert_eq!(ruler().pieces("", 4.), [""]);
    }

    #[test]
    fn a_file_is_found_by_its_whole_name() {
        let lines = [(Line::File, "src/a.rs.bak"), (Line::Added, "src/a.rs"), (Line::File, "src/a.rs (new)")];
        let diff = Diff { lines: lines.map(|(kind, text)| (kind, text.to_string())).into(), cut: false };
        let rows = broken(&diff, 200., ruler());
        assert_eq!(place_of(&rows, "src/a.rs"), Some(px(2. * ROW)));
        assert_eq!(place_of(&rows, "a.rs"), None);
    }

    #[test]
    fn a_cut_diff_ends_by_saying_so() {
        let rows = broken(&Diff { lines: Vec::new(), cut: true }, 200., ruler());
        assert_eq!(rows[0].text, CUT);
    }
}
