use gpui_kit::{canvas, div, fill, point, prelude::*, px, rgb, size, AnyElement, Bounds, Pixels};
use qrcode::{Color, EcLevel, QrCode};

const QUIET: usize = 4;

pub fn modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let dark = code.to_colors().into_iter().map(|colour| colour == Color::Dark).collect();
    Some((code.width(), dark))
}

// Black on white in dark mode too, so a phone camera can read it.
pub fn qr_code(text: &str, side: f32) -> AnyElement {
    let Some((width, dark)) = modules(text) else {
        return div().child("This pairing code is too long to show.").into_any_element();
    };
    let painted = canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let cell = bounds.size.width / (width + 2 * QUIET) as f32;
            for (index, _) in dark.iter().enumerate().filter(|(_, dark)| **dark) {
                let (x, y) = (index % width + QUIET, index / width + QUIET);
                let origin = bounds.origin + point(cell * x as f32, cell * y as f32);
                // A hair over one cell so neighbouring modules leave no seams.
                let cell_size = size(cell + px(0.5), cell + px(0.5));
                window.paint_quad(fill(Bounds::new(origin, cell_size), rgb(0x000000)));
            }
        },
    )
    .size_full();
    div()
        .size(px(side))
        .flex_shrink_0()
        .rounded(px(8.))
        .bg(rgb(0xffffff))
        .overflow_hidden()
        .child(painted)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_link_becomes_a_square_grid_with_finder_corners() {
        let text = "nod://pair?v=1&id=000102030405060708090a0b0c0d0e0f&k=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8&relay=https%3A%2F%2Frelay.example&pc=DESKTOP";
        let (width, dark) = modules(text).unwrap();
        assert_eq!(dark.len(), width * width);
        assert!(width >= 33, "a link this long needs at least version 4");
        let at = |x: usize, y: usize| dark[y * width + x];
        assert!(at(0, 0) && at(6, 0) && at(0, 6) && !at(1, 1) && at(3, 3), "top-left finder pattern");
        assert!(at(width - 1, 0) && at(0, width - 1));
        assert!(!at(7, 0) && !at(0, 7), "separator beside the finder pattern");
    }

    #[test]
    fn text_too_long_for_a_qr_code_is_none_not_a_panic() {
        assert!(modules(&"x".repeat(8000)).is_none());
    }
}
