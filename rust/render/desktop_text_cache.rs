use super::{Error, resources::ShapedText};
use loom_render::{
    Frame,
    list::TextLine,
    page_font::LineHeight,
    page_text::{QuoteBox, TextBackground, TextFastKey, TextLayerKey, TextOutput},
    text::{Value, Values},
};
use std::collections::HashMap;

const MAX_KEY_BYTES: usize = 65_536;
const MAX_VALUE_DEPTH: usize = 16;
const MAX_CACHED_ENTRIES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Environment {
    pub session: u64,
    pub resources: u64,
    pub scale: u64,
    pub theme: u64,
    pub dark: bool,
}

enum CachedLines {
    Empty,
    One(TextLine),
    Many(Box<[TextLine]>),
}

impl CachedLines {
    fn from_slice(lines: &[TextLine]) -> Self {
        match lines {
            [] => Self::Empty,
            [one] => Self::One(*one),
            many => Self::Many(many.into()),
        }
    }

    fn as_slice(&self) -> &[TextLine] {
        match self {
            Self::Empty => &[],
            Self::One(one) => std::slice::from_ref(one),
            Self::Many(many) => many,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FastSignature {
    session_revision: u64,
    instance: u32,
    kind: u8,
    alignment: u8,
    natural: bool,
    dims: [u64; 10],
}

impl FastSignature {
    fn of(key: &TextFastKey) -> Self {
        Self {
            session_revision: key.session_revision,
            instance: key.instance,
            kind: key.kind,
            alignment: key.alignment as u8,
            natural: key.natural,
            dims: [
                key.frame.width.to_bits(),
                key.frame.height.to_bits(),
                (key.inner.x - key.frame.x).to_bits(),
                (key.inner.y - key.frame.y).to_bits(),
                key.inner.width.to_bits(),
                key.inner.height.to_bits(),
                key.color[0].to_bits(),
                key.color[1].to_bits(),
                key.color[2].to_bits(),
                key.color[3].to_bits(),
            ],
        }
    }
}

struct CachedEntry {
    stamp: u64,
    fast: FastSignature,
    key: Box<[u8]>,
    origin: [f64; 2],
    _block: ShapedText,
    _quote_header: Option<ShapedText>,
    lines: CachedLines,
    backgrounds: Box<[TextBackground]>,
    spoilers: Box<[Frame]>,
    quote: Option<QuoteBox>,
    clip: Option<Frame>,
}

impl CachedEntry {
    fn emit(&self, frame: Frame, output: &mut TextOutput<'_>) -> Result<(), Error> {
        let dx = frame.x - self.origin[0];
        let dy = frame.y - self.origin[1];
        if dx == 0. && dy == 0. {
            for &line in self.lines.as_slice() {
                output.line(line)?;
            }
            for &background in self.backgrounds.iter() {
                output.background(background)?;
            }
            for &spoiler in self.spoilers.iter() {
                output.spoiler(spoiler)?;
            }
            if let Some(quote) = self.quote {
                output.quote(quote)?;
            }
            if let Some(clip) = self.clip {
                output.set_clip(Some(clip));
            }
            return Ok(());
        }
        for &line in self.lines.as_slice() {
            let mut moved = line;
            moved.x = (f64::from(line.x) + dx) as f32;
            moved.baseline = (f64::from(line.baseline) + dy) as f32;
            output.line(moved)?;
        }
        for &background in self.backgrounds.iter() {
            let mut moved = background;
            moved.frame.x += dx;
            moved.frame.y += dy;
            output.background(moved)?;
        }
        for &spoiler in self.spoilers.iter() {
            output.spoiler(Frame {
                x: spoiler.x + dx,
                y: spoiler.y + dy,
                ..spoiler
            })?;
        }
        if let Some(mut quote) = self.quote {
            quote.frame.x += dx;
            quote.frame.y += dy;
            output.quote(quote)?;
        }
        if let Some(mut clip) = self.clip {
            clip.x += dx;
            clip.y += dy;
            output.set_clip(Some(clip));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct PreparedTextCache {
    environment: Option<Environment>,
    entries: HashMap<u64, CachedEntry>,
    frame: u64,
    scratch: Vec<u8>,
    scratch_valid: bool,
    scratch_id: u64,
}

impl PreparedTextCache {
    pub(super) fn begin(&mut self, env: Environment) {
        if self.environment != Some(env) {
            self.entries.clear();
            self.environment = Some(env);
        }
        self.frame = self.frame.wrapping_add(1);
        if self.frame == 0 {
            self.entries.clear();
            self.frame = 1;
        }
        self.scratch_valid = false;
    }

    pub(super) fn finish(&mut self) {
        let frame = self.frame;
        self.entries.retain(|_, entry| entry.stamp == frame);
        self.scratch_valid = false;
    }

    pub(super) fn reuse_fast(
        &mut self,
        key: &TextFastKey,
        output: &mut TextOutput<'_>,
    ) -> Result<bool, Error> {
        let Some(entry) = self.entries.get_mut(&key.identity.0) else {
            return Ok(false);
        };
        if entry.stamp == self.frame || entry.fast != FastSignature::of(key) {
            return Ok(false);
        }
        entry.stamp = self.frame;
        entry.emit(key.frame, output)?;
        Ok(true)
    }

    pub(super) fn reuse(
        &mut self,
        key: &TextLayerKey<'_>,
        output: &mut TextOutput<'_>,
    ) -> Result<bool, Error> {
        let id = key.fast.identity.0;
        self.scratch_id = id;
        self.scratch_valid = encode_key(&mut self.scratch, key);
        if !self.scratch_valid {
            return Ok(false);
        }
        let Some(entry) = self.entries.get_mut(&id) else {
            return Ok(false);
        };
        if entry.stamp == self.frame || entry.key.as_ref() != self.scratch.as_slice() {
            return Ok(false);
        }
        entry.stamp = self.frame;
        entry.fast = FastSignature::of(&key.fast);
        entry.emit(key.fast.frame, output)?;
        Ok(true)
    }

    pub(super) fn store(
        &mut self,
        key: &TextLayerKey<'_>,
        output: &TextOutput<'_>,
        block: ShapedText,
        quote_header: Option<ShapedText>,
    ) -> Option<(ShapedText, Option<ShapedText>)> {
        let id = key.fast.identity.0;
        if !self.scratch_valid || self.scratch_id != id {
            return Some((block, quote_header));
        }
        if let Some(existing) = self.entries.get(&id)
            && existing.stamp == self.frame
        {
            return Some((block, quote_header));
        }
        if self.entries.len() >= MAX_CACHED_ENTRIES && !self.entries.contains_key(&id) {
            return Some((block, quote_header));
        }
        self.entries.insert(
            id,
            CachedEntry {
                stamp: self.frame,
                fast: FastSignature::of(&key.fast),
                key: self.scratch.as_slice().into(),
                origin: [key.fast.frame.x, key.fast.frame.y],
                _block: block,
                _quote_header: quote_header,
                lines: CachedLines::from_slice(output.written_lines()),
                backgrounds: output.written_backgrounds().into(),
                spoilers: output.written_spoilers().into(),
                quote: output.current_quote(),
                clip: output.current_clip(),
            },
        );
        None
    }
}

fn push(buf: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
    if bytes.len() > MAX_KEY_BYTES.saturating_sub(buf.len()) {
        return None;
    }
    buf.extend_from_slice(bytes);
    Some(())
}

fn push_str(buf: &mut Vec<u8>, text: &str) -> Option<()> {
    push(buf, &(text.len() as u32).to_le_bytes())?;
    push(buf, text.as_bytes())
}

fn push_opt_str(buf: &mut Vec<u8>, text: Option<&str>) -> Option<()> {
    match text {
        None => push(buf, &[0]),
        Some(text) => {
            push(buf, &[1])?;
            push_str(buf, text)
        }
    }
}

fn push_value(buf: &mut Vec<u8>, values: Values<'_>, value: Value, depth: usize) -> Option<()> {
    if depth == 0 {
        return None;
    }
    match value {
        Value::Null => push(buf, &[0]),
        Value::Bool(b) => push(buf, &[1, u8::from(b)]),
        Value::Int(n) => {
            push(buf, &[2])?;
            push(buf, &n.to_le_bytes())
        }
        Value::Double(n) => {
            push(buf, &[3])?;
            push(buf, &n.to_bits().to_le_bytes())
        }
        Value::String(id) => {
            push(buf, &[4])?;
            push_str(buf, values.string(id).ok()?)
        }
        Value::List(range) => {
            let items = values.list(range).ok()?;
            push(buf, &[5])?;
            push(buf, &(items.len() as u32).to_le_bytes())?;
            for &item in items {
                push_value(buf, values, item, depth - 1)?;
            }
            Some(())
        }
        Value::Record(id) => {
            let (keys, fields) = values.record(id).ok()?;
            push(buf, &[6])?;
            push(buf, &(keys.len() as u32).to_le_bytes())?;
            for (&k, &v) in keys.iter().zip(fields) {
                push_str(buf, values.string(k).ok()?)?;
                push_value(buf, values, v, depth - 1)?;
            }
            Some(())
        }
        Value::Spans(id) => {
            let spans = values.spans(id).ok()?;
            push(buf, &[7, u8::from(spans.plain)])?;
            push_str(buf, values.string(spans.text).ok()?)?;
            push(buf, &(spans.runs.len() as u32).to_le_bytes())?;
            for run in spans.runs {
                push(buf, &run.location.to_le_bytes())?;
                push(buf, &run.length.to_le_bytes())?;
                push_value(buf, values, run.attributes, depth - 1)?;
            }
            Some(())
        }
    }
}

fn affects_text(key: u16) -> bool {
    matches!(key, 0 | 27 | 37 | 54 | 55 | 67 | 125 | 131 | 132 | 134 | 139 | 145 | 149 | 271)
}

fn encode_key(buf: &mut Vec<u8>, key: &TextLayerKey<'_>) -> bool {
    buf.clear();
    let values = key.values;
    let mut transition = Value::Null;
    for prop in key.properties.iter().filter(|p| p.action.is_none()) {
        if prop.key == 149 {
            transition = prop.value;
        }
        if prop.key == 131 {
            let is_counter = match prop.value {
                Value::String(id) => values.string(id).is_ok_and(|s| !s.is_empty()),
                other => values.truth(other).unwrap_or(true),
            };
            if is_counter {
                return false;
            }
        }
    }
    if matches!(transition, Value::String(id) if values.string(id) == Ok("textMorph")) {
        return false;
    }
    let mut encode = || -> Option<()> {
        let fast = &key.fast;
        push(buf, &[fast.kind, fast.alignment as u8, u8::from(fast.natural)])?;
        let dims = [
            fast.frame.width,
            fast.frame.height,
            fast.inner.x - fast.frame.x,
            fast.inner.y - fast.frame.y,
            fast.inner.width,
            fast.inner.height,
            fast.color[0],
            fast.color[1],
            fast.color[2],
            fast.color[3],
        ];
        for value in dims {
            push(buf, &value.to_bits().to_le_bytes())?;
        }
        let font = key.font;
        push_opt_str(buf, font.style)?;
        match font.size {
            None => push(buf, &[0])?,
            Some(size) => {
                push(buf, &[1])?;
                push(buf, &size.to_bits().to_le_bytes())?;
            }
        }
        push_opt_str(buf, font.weight)?;
        push(
            buf,
            &[
                match font.monospaced {
                    None => 0,
                    Some(false) => 1,
                    Some(true) => 2,
                },
                u8::from(font.digits),
            ],
        )?;
        push_opt_str(buf, font.design)?;
        match font.line_height {
            None => push(buf, &[0])?,
            Some(LineHeight::Multiple(v)) => {
                push(buf, &[1])?;
                push(buf, &v.to_bits().to_le_bytes())?;
            }
            Some(LineHeight::Points(v)) => {
                push(buf, &[2])?;
                push(buf, &v.to_bits().to_le_bytes())?;
            }
        }
        match font.features {
            None => push(buf, &[0])?,
            Some(features) => {
                push(buf, &[1])?;
                push_value(buf, values, features, MAX_VALUE_DEPTH)?;
            }
        }
        for prop in key.properties.iter().filter(|p| p.action.is_none() && affects_text(p.key)) {
            push(buf, &prop.key.to_le_bytes())?;
            push_value(buf, values, prop.value, MAX_VALUE_DEPTH)?;
        }
        Some(())
    };
    encode().is_some()
}
