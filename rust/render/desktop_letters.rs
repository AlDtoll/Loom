use super::{
    Error, TableRange,
    resources::{Paragraphs, ShapedText, TextPiece},
};
use crate::desktop::text;
use loom_render::{
    Frame,
    geometry::Affine,
    page_text::{TextOutput, TextRequest, TurnedLine},
    text_path::{Letter, TextPath, layouts},
};

const MAX_LETTERS: usize = 2000;

pub(super) struct Path<'a> {
    pub spec: &'a TextPath,
    pub travelled: f64,
    pub frame: Frame,
}

#[derive(Default)]
pub(super) struct Letters {
    pieces: Vec<TextPiece>,
}

impl Letters {
    pub(super) fn begin(&mut self) {
        self.pieces.clear();
    }

    pub(super) fn prepare(
        &mut self,
        cache: &mut Paragraphs,
        request: &TextRequest<'_>,
        path: Path<'_>,
        block: &ShapedText,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        let id = block.handle();
        let lines = output.take_lines();
        let mut letters = Vec::new();
        let mut pieces = Vec::new();
        let mut line = 0;
        let mut chars = request.text.char_indices();
        let mut offset = 0;
        for cluster in cache.clusters(&request.text, super::face(request)?, 0., true)?.iter() {
            let start = offset;
            let mut units = 0;
            while units < cluster.length {
                let (byte, ch) = chars.next().ok_or(Error::Index)?;
                units += ch.len_utf16() as u32;
                offset = byte + ch.len_utf8();
            }
            if letters.len() >= MAX_LETTERS {
                break;
            }
            let bytes = TableRange { start: start as u32, count: (offset - start) as u32 };
            let mut piece = None;
            if !request.text[start..offset].trim().is_empty() {
                let mut found = block.piece(bytes, false)?;
                if found.first_line().is_none() {
                    found = block.piece(bytes, true)?;
                }
                if let Some(shown) = found.first_line() {
                    line = shown as usize;
                    piece = Some(found);
                }
            }
            let extent = text::loom_text_extent(id, line as u32, bytes.start, bytes.start + bytes.count);
            if extent.left >= extent.right {
                continue;
            }
            let &origin = output.body().rows.get(line).ok_or(Error::Index)?;
            letters.push(Letter {
                line,
                start,
                left: f64::from(extent.left),
                right: f64::from(extent.right),
                origin,
                is_drawn: piece.is_some(),
            });
            pieces.push(piece);
        }
        let mut whole = 0.;
        let starts: Vec<f64> = (0..lines.len()).map(|line| {
            let start = whole;
            whole += f64::from(text::loom_text_line_width(id, line as u32));
            start
        }).collect();
        let places = path.spec.places([path.frame.width, path.frame.height], path.travelled);
        for (index, copy, center, distance) in layouts(path.spec, output.body(), &starts, &letters) {
            let Some(piece) = pieces.get(index).and_then(Option::as_ref) else {
                continue;
            };
            let place = places(distance, copy);
            let (sin, cos) = place.angle.sin_cos();
            let turn = Affine { tx: -center[0], ty: -center[1], ..Affine::IDENTITY }
                .then(Affine { a: cos, b: sin, c: -sin, d: cos, tx: path.frame.x + place.point[0], ty: path.frame.y + place.point[1] });
            let rows = piece.rows();
            for (line, row) in piece.lines(&lines).zip(rows) {
                let origin = output.body().rows.get(row as usize).copied().ok_or(Error::Index)?;
                output.turned(line?, TurnedLine { origin, turn })?;
            }
        }
        self.pieces.extend(pieces.into_iter().flatten());
        Ok(())
    }
}
