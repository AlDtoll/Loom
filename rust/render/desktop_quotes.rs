use super::{
    Error, TableRange,
    resources::{Face, Row, ShapedText, Span},
};
use loom_render::{
    Frame,
    inline::Band,
    list::TextLine,
    page_text::{QuoteBox, TextOutput, TextRequest},
    runtime::{Align, Rgba, Theme, packed},
    text::{Value, Values},
};

#[derive(PartialEq)]
pub(super) struct Quote<'a> {
    id: &'a str,
    color: Rgba,
    space: f64,
    code: bool,
    header: Option<&'a str>,
}

impl<'a> Quote<'a> {
    pub(super) fn read(
        v: Values<'a>,
        value: Value,
        theme: &mut Theme,
        mut missing: impl FnMut(&str, &str) -> Result<(), Error>,
    ) -> Result<Option<Self>, Error> {
        let Value::Record(id) = value else {
            return Ok(None);
        };
        let (keys, fields) = v.record(id).map_err(|_| Error::Index)?;
        let mut quote = Self {
            id: "",
            color: {
                let ink = theme.ink("accent", false);
                theme.color(ink, "accent")
            },
            space: 4.,
            code: false,
            header: None,
        };
        for (&key, &value) in keys.iter().zip(fields) {
            if value == Value::Null {
                continue;
            }
            let name = v.string(key).map_err(|_| Error::Index)?;
            let string = || match value {
                Value::String(index) => v.string(index).map_err(|_| Error::Index),
                _ => Err(Error::Resource),
            };
            match name {
                "id" => quote.id = string()?,
                "color" => {
                    let ink = theme.ink(string()?, false);
                    quote.color = theme.color(ink, "accent");
                }
                "space" => {
                    if let Some(n) = v.double(value).filter(|n| n.is_finite()) {
                        quote.space = n.clamp(0., 40.);
                    }
                }
                "code" => quote.code = v.truth(value).map_err(|_| Error::Index)?,
                "header" => quote.header = Some(string()?),
                "link" | "collapsible" => {}
                _ => missing("quote", name)?,
            }
        }
        Ok(Some(quote))
    }

    pub(super) fn inset(&self) -> f64 {
        self.space * 2. + 20.
    }

    fn title(&self, font: Face<'_>) -> Result<Option<ShapedText>, Error> {
        let Some(header) = self.header.filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let face = Face {
            weight: 500.,
            color: packed(self.color, 1.),
            flags: font.flags & !7,
            ..font
        };
        let bytes = TableRange {
            start: 0,
            count: header.len().try_into().map_err(|_| Error::Limit)?,
        };
        let span = Span {
            bytes,
            face,
            kern: 0.,
            gap: 0.,
            attachment: None,
        };
        ShapedText::prepare(header, face, &[span], &[Row { bytes, cut: None }]).map(Some)
    }

    pub(super) fn place(
        &self,
        request: &TextRequest<'_>,
        block: &ShapedText,
        font: Face<'_>,
        line_height: f64,
        spacing: f64,
        output: &mut TextOutput<'_>,
        headers: &mut Vec<ShapedText>,
    ) -> Result<Vec<Band>, Error> {
        let header = self.title(font)?;
        let header_height = if self.header.is_some() { 20. } else { 0. };
        let mut widths = Vec::new();
        let [ascent, descent] = block.measure_lines(&mut widths)?;
        let mut width = 0_f64;
        if let Some(title) = &header {
            width = title.measured_line(0, false)?.width.ceil();
        }
        for row in &widths {
            width = width.max(row.width.ceil());
        }
        width += self.inset();
        let mut height = self.space + spacing + header_height;
        let mut bands = Vec::with_capacity(widths.len());
        for _ in &widths {
            let mut baseline = (height + line_height - spacing * 2.).floor();
            if !bands.is_empty() {
                height += spacing;
                baseline += spacing;
            }
            bands.push(Band {
                origin: [self.space * 2., baseline],
                ascent,
                descent,
            });
            height += line_height;
        }
        height += self.space * 1.5 + spacing;
        let [mut x, y] = request.origin(height);
        let free = (request.inner.width - width.ceil()).max(0.);
        x += match request.alignment {
            Align::Center => (free / 2.).round(),
            Align::End => free,
            _ => 0.,
        };
        for band in &mut bands {
            band.origin[0] += x;
            band.origin[1] += y;
        }
        let (Some(first), Some(last)) = (bands.first(), bands.last()) else {
            return Ok(bands);
        };
        let top = first.origin[1] - line_height - header_height;
        let bottom = last.origin[1] + self.space * 2.;
        let frame = Frame {
            x,
            y: top,
            width,
            height: bottom - top,
        };
        output.quote(QuoteBox {
            frame,
            color: packed(self.color, 1.),
            fill: packed(self.color, if self.code { 0.25 } else { 0.1 }),
            header: header.as_ref().map(|_| packed(self.color, 0.2)),
        })?;
        if let Some(title) = header {
            let [up, down] = title.measure_lines(&mut widths)?;
            let baseline = ((22. - (up + down).ceil()) / 2.).floor() - 1. + up.ceil();
            output.line(line(title.handle(), 0, [x + 8., top + baseline]))?;
            headers.push(title);
        }
        for (index, band) in bands.iter().enumerate() {
            output.line(line(block.handle(), index as u32, band.origin))?;
        }
        Ok(bands)
    }
}

fn line(block: u32, line: u32, [x, y]: [f64; 2]) -> TextLine {
    TextLine {
        block,
        line,
        x: x as f32,
        baseline: y as f32,
        scale: 1.,
        opacity: 1.,
        tint: None,
    }
}
