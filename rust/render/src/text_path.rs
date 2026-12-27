use crate::page_text::TextBody;
pub use loom_runtime::display::TextPath;
use loom_vectors::{geometry::Rect, text_path::{Glyph, Pen, TextBox, layouts as arrange}};

pub struct Letter {
    pub line: usize,
    pub start: usize,
    pub left: f64,
    pub right: f64,
    pub origin: [f64; 2],
    pub is_drawn: bool,
}

pub fn layouts(path: &TextPath, body: &TextBody, starts: &[f64], letters: &[Letter]) -> Vec<(usize, usize, [f64; 2], f64)> {
    let pens: Vec<_> = letters.iter().map(|letter| Pen {
        line: letter.line as i64,
        location: letter.start as i64,
        x: letter.left,
        advance: letter.right - letter.left,
        line_start: starts.get(letter.line).copied().unwrap_or(0.),
    }).collect();
    let glyphs: Vec<_> = letters.iter().map(|letter| {
        let size = if letter.is_drawn { 1. } else { 0. };
        Glyph {
            line: letter.line as i64,
            location: letter.start as i64,
            frame: Rect { x: letter.origin[0], y: letter.origin[1], width: size, height: size },
            origin: [letter.origin[0], letter.origin[1] - body.top],
        }
    }).collect();
    let text = TextBox { lines: starts.len() as i64, height: body.height, origin: [0., body.top], is_centered: path.is_centered };
    arrange(&text, &pens, &glyphs, path.copies, path.tracking).into_iter()
        .map(|place| (place.glyph, place.copy, place.center, place.distance))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_keep_their_pens_and_empty_ones_only_take_space() {
        let letter = |line, start, left, is_drawn| Letter { line, start, left, right: left + 10., origin: [5., 20. + 30. * line as f64], is_drawn };
        let letters = [letter(0, 0, 0., true), letter(0, 1, 10., false), letter(1, 2, 0., true)];
        let mut path = TextPath { rect: None, radius: 0., offset: 0., speed: 0., inset: 0., is_centered: false, copies: 2, tracking: 4. };
        let body = TextBody { top: 3., height: 60., rows: Vec::new() };
        let found = layouts(&path, &body, &[0., 20.], &letters);
        assert_eq!(found, [(0, 0, [10., 20.], 7.), (2, 0, [10., 50.], 35.), (0, 1, [10., 20.], 7.), (2, 1, [10., 50.], 35.)]);
        path.is_centered = true;
        let centers: Vec<_> = layouts(&path, &body, &[0., 20.], &letters).iter().map(|found| found.2[1]).collect();
        assert_eq!(centers, [18., 48., 18., 48.]);
    }
}
