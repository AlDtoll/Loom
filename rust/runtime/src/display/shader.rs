use super::effects::Fields;
use super::motion::FRAME;
use super::scene::{Effect, Pen, Shell, Step};
use super::theme::Theme;
use super::timing;
use crate::identity::InstanceId;
use crate::layout::tree::Kind;
use crate::model::Value;
use crate::values::{Result, Values};
use loom_motion::{Curve, Preset, Timing};
use std::sync::Arc;

const SLOTS: usize = 8;
const LOOP: f64 = 3600.0;
const BUILTIN_FILLS: [&str; 4] = ["gradient", "aurora", "meshGradient", "blob"];
const BUILTIN_EFFECTS: [&str; 11] = [
    "grayscale",
    "tint",
    "shimmer",
    "noise",
    "wave",
    "ripple",
    "pixellate",
    "mosaic",
    "glow",
    "identity",
    "scatter",
];
const BUILTIN_ARGUMENT: f64 = 1e6;
const SHADER_SIDE_LIMIT: usize = 2048;
const MOSAIC_VALUE_LIMIT: usize = 65_536;
const MAX_SCATTER_BLOCKS: usize = 65_536;
const MAX_APP_SCATTER_BLOCKS: usize = 1_048_576;

pub type ShaderArguments = [[f32; 4]; SLOTS];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureWrap {
    Clamp,
    Repeat,
    Mirror,
    Zero,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShaderTexture {
    pub width: u32,
    pub height: u32,
    pub wrap: TextureWrap,
    pub linear: bool,
    pub values: Arc<[f32]>,
}

#[derive(Clone, Debug, PartialEq)]
enum ClockKey {
    Null,
    Bool(bool),
    Int(i64),
    Double(u64),
    Text(Arc<str>),
    Other(u8),
}

impl ClockKey {
    fn read(values: Values<'_>, value: Value) -> Result<Self> {
        Ok(match value {
            Value::Null => Self::Null,
            Value::Bool(v) => Self::Bool(v),
            Value::Int(v) => Self::Int(v),
            Value::Double(v) => Self::Double(v.to_bits()),
            Value::String(id) => Self::Text(values.string(id)?.into()),
            Value::List(_) => Self::Other(1),
            Value::Record(_) => Self::Other(2),
            _ => Self::Other(3),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ClockAnchor {
    since: f64,
    from: f64,
    to: Option<f64>,
    curve: Option<Curve>,
}

impl ClockAnchor {
    fn read(fields: &Fields<'_>) -> Result<Option<Self>> {
        let Some(since) = fields.find("since")?.and_then(|v| fields.values.double(v)) else {
            return Ok(None);
        };
        if !since.is_finite() || since <= 0.0 {
            return Ok(None);
        }
        let from = fields
            .find("from")?
            .and_then(|v| fields.values.double(v))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        let to = fields
            .find("to")?
            .and_then(|v| fields.values.double(v))
            .filter(|v| v.is_finite());
        let duration = fields
            .find("duration")?
            .and_then(|v| fields.values.double(v))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        let (to, curve) = if let Some(to) = to
            && duration > 0.0
        {
            let shape = fields
                .find("curve")?
                .and_then(|v| timing::timing(fields.values, v))
                .unwrap_or(Timing::Preset(Preset::Linear));
            (Some(to), Some(timing::timed(shape, duration.min(LOOP), 0.0)))
        } else {
            (None, None)
        };
        Ok(Some(Self { since, from, to, curve }))
    }

    fn has_pending_transition(self, now: f64) -> bool {
        self.curve.is_some_and(|curve| now - self.since < curve.duration)
    }

    fn time(self, now: f64) -> f64 {
        let elapsed = (now - self.since).max(0.0);
        let (Some(to), Some(curve)) = (self.to, self.curve) else {
            return self.from + elapsed;
        };
        if elapsed >= curve.duration {
            to + (elapsed - curve.duration)
        } else {
            self.from + (to - self.from) * curve.progress(elapsed)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ClockSpec {
    speed: f64,
    boost: f64,
    boost_curve: Option<Curve>,
    key: ClockKey,
    name: Option<Arc<str>>,
    anchor: Option<ClockAnchor>,
}

impl ClockSpec {
    fn read(values: Values<'_>, value: Value) -> Result<Option<Self>> {
        let Value::Record(_) = value else {
            return Ok(None);
        };
        let fields = Fields { values, record: value };
        let speed = match fields.find("speed")? {
            Some(v) => match values.double(v) {
                Some(s) if s.is_finite() => s.clamp(-100.0, 100.0),
                _ => return Ok(None),
            },
            None => 1.0,
        };
        let boost = fields
            .find("boost")?
            .and_then(|v| values.double(v))
            .filter(|v| v.is_finite())
            .map_or(0.0, |v| v.clamp(-100.0, 100.0));
        let duration = fields
            .find("boostDuration")?
            .and_then(|v| values.double(v))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        let boost_curve = if duration > 0.0 {
            let shape = fields
                .find("boostCurve")?
                .and_then(|v| timing::timing(values, v))
                .unwrap_or(Timing::Preset(Preset::EaseInOut));
            Some(timing::timed(shape, duration.min(60.0), 0.0))
        } else {
            None
        };
        let key = ClockKey::read(values, fields.find("key")?.unwrap_or(Value::Null))?;
        let name = fields.find("name")?.and_then(|v| {
            if let Value::String(id) = v {
                values.string(id).ok().filter(|s| !s.is_empty()).map(Arc::from)
            } else {
                None
            }
        });
        let anchor = ClockAnchor::read(&fields)?;
        Ok(Some(Self { speed, boost, boost_curve, key, name, anchor }))
    }

    fn rate(&self, since_kick: Option<f64>) -> f64 {
        let Some(elapsed) = since_kick else {
            return self.speed;
        };
        let Some(curve) = self.boost_curve else {
            return self.speed;
        };
        if self.boost == 0.0 || elapsed >= curve.duration {
            return self.speed;
        }
        self.speed * (1.0 + self.boost * (1.0 - curve.progress(elapsed.max(0.0))))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shader {
    name: Arc<str>,
    arguments: ShaderArguments,
    animated: bool,
    fills: bool,
    still: bool,
    trusted: bool,
    pub is_partial: bool,
    blurs: Vec<super::FillBlur>,
    clock: Option<ClockSpec>,
    mosaic: Option<(Arc<[f32]>, u32)>,
    textures: [Option<ShaderTexture>; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneShader {
    pub name: Arc<str>,
    pub arguments: ShaderArguments,
    pub seconds: f32,
    pub moving: bool,
    pub blurs: Vec<super::FillBlur>,
    pub starts: Vec<f32>,
    pub columns: u32,
    pub textures: [Option<ShaderTexture>; 2],
}

#[derive(Clone, Copy)]
pub(super) struct ShaderFrame {
    pub time: Option<f64>,
    pub media_offset: f64,
    pub reduces_motion: bool,
    pub turn: u32,
}

#[derive(Default)]
pub(super) struct ShaderClock {
    last: Option<f64>,
    seconds: f64,
    spec: Option<ClockSpec>,
    phase: f64,
    last_frame: Option<u32>,
    kick_at: Option<f64>,
    pub drawn: bool,
}

impl ShaderClock {
    fn advance(&mut self, spec: &ClockSpec, now: f64) -> f64 {
        if let Some(last) = self.last {
            let dt = (now - last).min(0.1);
            if dt > 0.0 {
                let since_kick = self.kick_at.map(|kick| now - dt / 2.0 - kick);
                self.phase += dt * spec.rate(since_kick);
            }
        }
        self.last = Some(self.last.map_or(now, |last| last.max(now)));
        self.phase
    }

    fn is_boosting(&self, spec: &ClockSpec, now: f64) -> bool {
        let (Some(kick), Some(curve)) = (self.kick_at, spec.boost_curve) else {
            return false;
        };
        spec.boost != 0.0 && now - kick < curve.duration
    }

    fn sample(
        &mut self,
        spec: Option<&ClockSpec>,
        frame: ShaderFrame,
        running: bool,
        start: f64,
        end: f64,
    ) -> (f64, bool) {
        if !running {
            self.last = None;
            return (self.seconds, false);
        }
        let Some(now) = frame.time else {
            self.last = None;
            return (self.seconds, false);
        };
        let Some(spec) = spec else {
            if self.spec.is_some() {
                self.spec = None;
                self.last_frame = None;
                self.kick_at = None;
            }
            self.seconds += (now - self.last.unwrap_or(now)).max(0.0);
            self.last = Some(now);
            return (self.seconds, self.seconds < end);
        };
        if let Some(anchor) = spec.anchor {
            self.last = None;
            self.spec = Some(spec.clone());
            let media = now + frame.media_offset;
            self.seconds = anchor.time(media);
            let moving = self.seconds < end || anchor.has_pending_transition(media);
            return (self.seconds, moving);
        }
        let reset = self.spec.as_ref().is_none_or(|old| old.name != spec.name || old.anchor.is_some());
        if reset {
            self.phase = 0.0;
            self.last = None;
            self.last_frame = None;
            self.kick_at = None;
            self.spec = Some(spec.clone());
        }
        if let Some(last_frame) = self.last_frame
            && frame.turn != last_frame
            && frame.turn != last_frame.wrapping_add(1)
        {
            self.last = None;
        }
        let current = self.spec.clone().unwrap_or_else(|| spec.clone());
        let _ = self.advance(&current, now);
        if self.spec.as_ref().is_some_and(|old| old.key != spec.key) {
            let _ = self.advance(&current, now);
            self.kick_at = Some(now);
        }
        self.spec = Some(spec.clone());
        self.last_frame = Some(frame.turn);
        if spec.speed == 0.0 {
            self.last = None;
        }
        self.seconds = self.phase;
        if spec.speed == 0.0 {
            return (self.seconds, false);
        }
        let moving = if spec.speed < 0.0 {
            self.seconds >= start
        } else {
            self.seconds < end
        } || self.is_boosting(spec, now);
        (self.seconds, moving)
    }
}

fn arguments(fields: &Fields<'_>, theme: &mut Theme, limit: f64) -> Result<ShaderArguments> {
    let mut packed = ShaderArguments::default();
    let number = |value: Value| {
        let value = fields.values.double(value).filter(|value| value.is_finite());
        value.map_or(0.0, |value| value.clamp(-limit, limit) as f32)
    };
    for (slot, &value) in packed.iter_mut().zip(fields.list("args")?.unwrap_or(&[])) {
        match value {
            Value::Bool(_) | Value::Int(_) | Value::Double(_) => slot[0] = number(value),
            Value::List(items) => {
                for (part, &item) in slot.iter_mut().zip(fields.values.list(items)?) {
                    *part = number(item);
                }
            }
            Value::String(_) => {
                let ink = fields.ink(value, theme)?;
                *slot = theme.color(ink, "clear").map(|part| part as f32);
            }
            _ => {}
        }
    }
    Ok(packed)
}

fn exact_usize(values: Values<'_>, value: Value) -> Option<usize> {
    let n = values.double(value)?;
    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > usize::MAX as f64 {
        return None;
    }
    Some(n as usize)
}

fn parse_texture(values: Values<'_>, item: Value) -> Result<Option<(ShaderTexture, bool)>> {
    let Value::Record(_) = item else {
        return Ok(None);
    };
    let fields = Fields { values, record: item };
    let wrap = match fields.find("wrap")? {
        None => TextureWrap::Clamp,
        Some(Value::String(id)) => match values.string(id)? {
            "clamp" => TextureWrap::Clamp,
            "repeat" => TextureWrap::Repeat,
            "mirror" => TextureWrap::Mirror,
            "zero" => TextureWrap::Zero,
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    let filter = match fields.find("filter")? {
        None => "linear",
        Some(Value::String(id)) => match values.string(id)? {
            "linear" => "linear",
            "nearest" => "nearest",
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    for forbidden in ["asset", "element", "glyphs"] {
        if fields.find(forbidden)?.is_some() {
            return Ok(None);
        }
    }
    if let Some(list) = fields.list("values")? {
        if fields.find("noise")?.is_some() || fields.find("grid")?.is_some() {
            return Ok(None);
        }
        let (Some(width), Some(height)) = (
            fields.find("width")?.and_then(|v| exact_usize(values, v)),
            fields.find("height")?.and_then(|v| exact_usize(values, v)),
        ) else {
            return Ok(None);
        };
        if width == 0
            || height == 0
            || width > SHADER_SIDE_LIMIT
            || height > SHADER_SIDE_LIMIT
            || width.saturating_mul(height) > MOSAIC_VALUE_LIMIT
            || list.len() != width * height
        {
            return Ok(None);
        }
        let mut numbers = Vec::with_capacity(list.len());
        for &entry in list {
            let Some(number) = values.double(entry).filter(|v| v.is_finite()) else {
                return Ok(None);
            };
            let f = number as f32;
            if !f.is_finite() {
                return Ok(None);
            }
            numbers.push(f);
        }
        return Ok(Some((
            ShaderTexture {
                width: width as u32,
                height: height as u32,
                wrap,
                linear: false,
                values: Arc::from(numbers),
            },
            true,
        )));
    }
    if let Some(seed_value) = fields.find("noise")? {
        let Some(seed_n) = values.double(seed_value) else {
            return Ok(None);
        };
        if !seed_n.is_finite() || seed_n < 0.0 || seed_n.fract() != 0.0 || seed_n > f64::from(u32::MAX) {
            return Ok(None);
        }
        let (Some(width), Some(height)) = (
            fields.find("width")?.and_then(|v| exact_usize(values, v)),
            fields.find("height")?.and_then(|v| exact_usize(values, v)),
        ) else {
            return Ok(None);
        };
        if width == 0
            || height == 0
            || width > SHADER_SIDE_LIMIT
            || height > SHADER_SIDE_LIMIT
            || width.saturating_mul(height) > MAX_APP_SCATTER_BLOCKS
        {
            return Ok(None);
        }
        let mut rng = seed_n as u32;
        let count = width * height;
        let mut numbers = Vec::with_capacity(count);
        for _ in 0..count {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            numbers.push((rng >> 24) as f32 / 255.0);
        }
        return Ok(Some((
            ShaderTexture {
                width: width as u32,
                height: height as u32,
                wrap,
                linear: filter != "nearest",
                values: Arc::from(numbers),
            },
            false,
        )));
    }
    Ok(None)
}

fn read_textures(values: Values<'_>, value: Value) -> Result<([Option<ShaderTexture>; 2], bool)> {
    let Value::List(range) = value else {
        return Ok(([None, None], true));
    };
    let items = values.list(range)?;
    if items.len() > 2 {
        return Ok(([None, None], true));
    }
    let mut out = [None, None];
    let mut partial = false;
    for (slot, &item) in out.iter_mut().zip(items) {
        if let Some((tex, _)) = parse_texture(values, item)? {
            *slot = Some(tex);
        } else {
            partial = true;
        }
    }
    Ok((out, partial))
}

fn mosaic_values(values: Values<'_>, value: Value, trusted: bool) -> Result<Option<(Arc<[f32]>, u32)>> {
    if !trusted {
        return Ok(None);
    }
    let Value::List(range) = value else {
        return Ok(None);
    };
    let items = values.list(range)?;
    if items.is_empty() || items.len() > 2 {
        return Ok(None);
    }
    let Some((tex, is_values)) = parse_texture(values, items[0])? else {
        return Ok(None);
    };
    if !is_values {
        return Ok(None);
    }
    Ok(Some((tex.values, tex.width)))
}

fn scatter_grid(
    width: f64,
    height: f64,
    requested: f64,
    requested_limit: f32,
    trusted: bool,
) -> Option<[f32; 4]> {
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || width > 65_536.0
        || height > 65_536.0
    {
        return None;
    }
    let most = if trusted { MAX_APP_SCATTER_BLOCKS } else { MAX_SCATTER_BLOCKS };
    let limit = if requested_limit >= 1.0 && requested_limit.is_finite() {
        requested_limit.min(most as f32) as usize
    } else {
        most
    };
    if limit == 0 {
        return None;
    }
    let base = if requested.is_finite() && requested >= 1.0 {
        requested.min(4096.0)
    } else {
        2.0
    };
    let dimensions = |step: f64| -> (usize, usize) {
        let side = base + step;
        (
            ((width / side).ceil() as usize).max(1),
            ((height / side).ceil() as usize).max(1),
        )
    };
    let mut step = 0.0;
    let (c0, r0) = dimensions(0.0);
    if c0.saturating_mul(r0) > limit {
        let mut low = 0.0;
        let mut high = width.max(height).ceil();
        while low < high {
            let middle = ((low + high) / 2.0).floor();
            let (x, y) = dimensions(middle);
            if x.saturating_mul(y) > limit {
                low = middle + 1.0;
            } else {
                high = middle;
            }
        }
        step = low;
    }
    let (columns, rows) = dimensions(step);
    Some([columns as f32, rows as f32, (base + step) as f32, 0.0])
}

fn effect_moves(name: &str) -> bool {
    matches!(name, "shimmer" | "noise" | "wave" | "ripple" | "mosaic" | "scatter")
        || !BUILTIN_EFFECTS.contains(&name)
}

impl Shader {
    pub(super) fn read(
        fields: &Fields<'_>,
        value: Value,
        kind: Kind,
        theme: &mut Theme,
        limit: f64,
    ) -> Result<Option<Self>> {
        let name = match value {
            Value::String(name) => Some(name),
            _ => fields
                .find("value")?
                .and_then(|value| if let Value::String(name) = value { Some(name) } else { None }),
        };
        let name = name.map_or(Ok(""), |name| fields.values.string(name))?;
        let bare = matches!(
            kind,
            Kind::Scroll
                | Kind::HScroll
                | Kind::TextField
                | Kind::SearchField
                | Kind::TokenField
                | Kind::Media
        );
        let truthy = |name| -> Result<bool> { Ok(fields.input(name)?.truthy()) };
        let fills = truthy("fill")?;
        if matches!(name, "" | "none") || (fills && kind != Kind::Rect) || (!fills && bare) {
            return Ok(None);
        }
        let given = |name| -> Result<bool> { Ok(fields.find(name)?.is_some_and(|v| v != Value::Null)) };
        let trusted = limit > 64.0;
        let has_instances = given("instances")?;
        if !fills && has_instances {
            return Ok(None);
        }
        let blurs = if fills {
            super::fill_blur::trailing(fields)?
        } else {
            let Some(passes) = super::fill_blur::effect_passes(fields)? else {
                return Ok(None);
            };
            if name == "identity" && passes.is_empty() {
                return Ok(None);
            }
            passes
        };
        let clock = match fields.find("clock")? {
            Some(v) if v != Value::Null => ClockSpec::read(fields.values, v)?,
            _ => None,
        };
        let mosaic = if !fills && name == "mosaic" {
            match fields.find("textures")? {
                Some(v) if v != Value::Null => mosaic_values(fields.values, v, trusted)?,
                _ => None,
            }
        } else {
            None
        };
        let (textures, partial_textures) = if fills {
            match fields.find("textures")? {
                Some(v) if v != Value::Null => read_textures(fields.values, v)?,
                _ => ([None, None], false),
            }
        } else {
            ([None, None], false)
        };
        let mut is_partial = truthy("animatesArgs")? || given("place")?;
        if fills {
            is_partial |= has_instances || given("passes")? || partial_textures;
        } else if name != "mosaic" {
            is_partial |= given("textures")?;
        }
        let clamped_limit = if (fills && BUILTIN_FILLS.contains(&name))
            || (!fills && BUILTIN_EFFECTS.contains(&name))
        {
            limit.min(BUILTIN_ARGUMENT)
        } else {
            limit
        };
        Ok(Some(Self {
            name: name.into(),
            arguments: arguments(fields, theme, clamped_limit)?,
            animated: truthy("animated")? && !(fills && name == "gradient"),
            fills,
            still: truthy("still")?,
            trusted,
            blurs,
            clock,
            mosaic,
            textures,
            is_partial,
        }))
    }

    pub(super) fn replaces_fill(&self) -> bool {
        self.fills && BUILTIN_FILLS.contains(&&*self.name)
    }

    pub(super) fn fill(&self, id: InstanceId, shell: Shell, frame: ShaderFrame, pen: &mut Pen<'_>) {
        if !self.fills {
            return;
        }
        let running = self.animated && !frame.reduces_motion && frame.time.is_some();
        let clock_name = self.clock.as_ref().and_then(|c| c.name.as_deref());
        let (elapsed, moving) = pen
            .shader_clock(id, clock_name)
            .sample(self.clock.as_ref(), frame, running, f64::NEG_INFINITY, f64::INFINITY);
        if moving {
            pen.endless(FRAME);
        }
        let seconds = if self.still && !moving {
            0.0
        } else {
            (elapsed % LOOP) as f32
        };
        let shader = pen.shader(SceneShader {
            name: self.name.clone(),
            arguments: self.arguments,
            seconds,
            moving,
            blurs: self.blurs.clone(),
            starts: Vec::new(),
            columns: 0,
            textures: self.textures.clone(),
        });
        pen.put(Step::Shader { shell, shader });
    }

    pub(super) fn open(&self, id: InstanceId, shell: Shell, frame: ShaderFrame, pen: &mut Pen<'_>) {
        if self.fills {
            return;
        }
        let name = &*self.name;
        let moves = effect_moves(name);
        if name == "mosaic" && moves && self.animated && frame.reduces_motion {
            return;
        }
        if name == "grayscale" && self.blurs.is_empty() && self.arguments[0][0] <= 0.0 {
            return;
        }
        let (starts, columns) = match name {
            "mosaic" => self
                .mosaic
                .as_ref()
                .map(|(starts, columns)| (starts.to_vec(), *columns))
                .unwrap_or_default(),
            "scatter" => scatter_grid(
                shell.frame.width,
                shell.frame.height,
                f64::from(self.arguments[0][0]),
                self.arguments[0][2],
                self.trusted,
            )
            .map(|slot| (slot.to_vec(), 0))
            .unwrap_or_default(),
            _ => (Vec::new(), 0),
        };
        let (start, end) = match name {
            "mosaic" => {
                let first = starts.iter().copied().reduce(f32::min).map_or(0.0, f64::from);
                let last = starts.iter().copied().reduce(f32::max).map_or(0.0, f64::from);
                let step = f64::from(self.arguments[1][0]);
                (first, last + 2.0 * if step == 0.0 { 0.08 } else { step })
            }
            "scatter" => {
                let a = self.arguments;
                let life = f64::from(a[5][1].max(if a[5][0] > 0.0 { a[5][0] } else { 0.5 }));
                let speck = f64::from(a[7][1].max(0.0)) * 1.3;
                (
                    f64::NEG_INFINITY,
                    f64::from(a[1][0].max(0.0) + a[5][3].max(0.0)) + life.max(speck),
                )
            }
            _ => (f64::NEG_INFINITY, f64::INFINITY),
        };
        let running = moves && self.animated && !frame.reduces_motion && frame.time.is_some();
        let clock_name = self.clock.as_ref().and_then(|c| c.name.as_deref());
        let (elapsed, moving) = if moves {
            if let Some(clock) = pen.shader_clock_if(id, clock_name, running) {
                clock.sample(self.clock.as_ref(), frame, running, start, end)
            } else {
                (0.0, false)
            }
        } else {
            (0.0, false)
        };
        if moving {
            pen.endless(FRAME);
        }
        let seconds = (elapsed.min(end) % LOOP) as f32;
        let shader = pen.shader(SceneShader {
            name: self.name.clone(),
            arguments: self.arguments,
            seconds,
            moving,
            blurs: self.blurs.clone(),
            starts,
            columns,
            textures: [None, None],
        });
        pen.open(Effect::Shader { shell, shader });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::Constants, session::Input, values::Arena};

    #[test]
    fn scatter_grid_expands_block_size_to_stay_within_limit() {
        assert_eq!(scatter_grid(100., 50., 2., 0., true), Some([50., 25., 2., 0.]));
        let capped = scatter_grid(100., 100., 1., 100., true).unwrap();
        assert_eq!(capped, [10., 10., 10., 0.]);
        assert!(scatter_grid(0., 10., 2., 0., true).is_none());
    }

    #[test]
    fn anchor_clock_follows_curve_and_continues_after_duration() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let record = Input::Record(&[
            ("since", Input::Double(10.0)),
            ("from", Input::Double(1.0)),
            ("to", Input::Double(3.0)),
            ("duration", Input::Double(2.0)),
            ("curve", Input::Text("linear")),
        ])
        .value(&constants, &mut arena)
        .unwrap();
        let spec = ClockSpec::read(Values { constants: &constants, arena: &arena }, record)
            .unwrap()
            .unwrap();
        let anchor = spec.anchor.unwrap();
        assert!((anchor.time(11.0) - 2.0).abs() < 1e-9);
        assert!(anchor.has_pending_transition(11.0));
        assert!((anchor.time(13.5) - 4.5).abs() < 1e-9);
        assert!(!anchor.has_pending_transition(13.5));
    }

    #[test]
    fn mosaic_values_reads_trusted_grid_and_rejects_untrusted() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let list = Input::List(&[Input::Record(&[
            ("values", Input::List(&[Input::Double(0.1), Input::Double(0.2), Input::Double(0.3), Input::Double(0.4)])),
            ("width", Input::Int(2)),
            ("height", Input::Int(2)),
        ])])
        .value(&constants, &mut arena)
        .unwrap();
        let values = Values { constants: &constants, arena: &arena };
        assert_eq!(mosaic_values(values, list, false).unwrap(), None);
        let (starts, cols) = mosaic_values(values, list, true).unwrap().unwrap();
        assert_eq!(cols, 2);
        assert_eq!(&*starts, &[0.1_f32, 0.2, 0.3, 0.4]);
    }
}
