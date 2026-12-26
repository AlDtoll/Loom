#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeValue {
    pub hours: i64,
    pub minutes: i64,
    pub seconds: Option<i64>,
}

impl TimeValue {
    pub fn field(self, index: usize) -> Option<i64> {
        match index {
            0 => Some(self.hours),
            1 => Some(self.minutes),
            2 => self.seconds,
            _ => None,
        }
    }

    fn set(mut self, index: usize, value: i64) -> Self {
        match index {
            0 => self.hours = value,
            1 => self.minutes = value,
            _ => self.seconds = Some(value),
        }
        self
    }
    fn last(self) -> usize {
        1 + usize::from(self.seconds.is_some())
    }
    fn limit(index: usize) -> i64 {
        if index == 0 { 23 } else { 59 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimeKey {
    Digit(u8),
    Move(bool),
    Leave,
    Ignore,
}

pub fn time_key(code: u16, shift: bool, busy: bool, enabled: bool) -> TimeKey {
    if !enabled || busy && !matches!(code, 48 | 53) {
        return TimeKey::Ignore;
    }
    if let Some(digit) = super::input_keys::digit(code) {
        return TimeKey::Digit(digit);
    }
    match code {
        48 => TimeKey::Move(!shift),
        124 => TimeKey::Move(true),
        123 => TimeKey::Move(false),
        53 => TimeKey::Leave,
        _ => TimeKey::Ignore,
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct TimePicker {
    pub time: TimeValue,
    pub focused: Option<usize>,
    replaces: bool,
}

impl TimePicker {
    pub fn begin(&mut self, field: Option<usize>) {
        self.focused = field.or(self.focused).or(Some(0));
        self.replaces = true;
    }
    pub fn end(&mut self) {
        self.focused = None;
        self.replaces = false;
    }

    pub fn select(&mut self, field: usize) -> bool {
        if self.focused == Some(field) {
            return false;
        }
        self.begin(Some(field));
        true
    }

    pub fn show(&mut self, next: TimeValue) -> bool {
        if next == self.time {
            return false;
        }
        if self
            .focused
            .is_some_and(|i| next.field(i) != self.time.field(i))
        {
            self.replaces = true;
        }
        self.apply(next);
        true
    }

    pub fn apply(&mut self, next: TimeValue) {
        self.time = next;
        self.focused = self.focused.map(|i| i.min(next.last()));
    }

    pub fn neighbor(&self, right: bool) -> usize {
        let current = self.focused.unwrap_or(0);
        if right {
            if current < self.time.last() {
                current + 1
            } else {
                0
            }
        } else {
            current.checked_sub(1).unwrap_or(self.time.last())
        }
    }

    pub fn digit(&mut self, digit: u8, busy: bool, enabled: bool) -> Option<(TimeValue, bool)> {
        if !enabled || busy {
            return None;
        }
        let i = self.focused?;
        let current = self.time.field(i)?;
        if self.replaces || current >= 10 {
            self.replaces = false;
            return Some((self.time.set(i, i64::from(digit)), false));
        }
        Some((
            self.time.set(
                i,
                current
                    .checked_mul(10)?
                    .checked_add(i64::from(digit))?
                    .min(TimeValue::limit(i)),
            ),
            true,
        ))
    }

    pub fn type_digit(&mut self, digit: u8, busy: bool, enabled: bool) -> Option<TimeValue> {
        if digit > 9 {
            return None;
        }
        let (next, advances) = self.digit(digit, busy, enabled)?;
        if advances {
            self.select(self.neighbor(true));
        }
        self.apply(next);
        Some(next)
    }

    pub fn adjust(&mut self, i: usize, up: bool, busy: bool, enabled: bool) -> Option<TimeValue> {
        if busy || !enabled {
            return None;
        }
        let value = self.time.field(i)?;
        if self.focused == Some(i) {
            self.replaces = true;
        }
        let limit = TimeValue::limit(i);
        Some(self.time.set(
            i,
            if up {
                if value >= limit { 0 } else { value + 1 }
            } else if value <= 0 {
                limit
            } else {
                value - 1
            },
        ))
    }

    pub fn enter(&mut self, i: usize, value: f64, busy: bool, enabled: bool) -> Option<TimeValue> {
        if busy || !enabled || !value.is_finite() {
            return None;
        }
        let held = self.time.field(i)?;
        let entered = value.clamp(0., TimeValue::limit(i) as f64).round() as i64;
        if entered == held {
            return None;
        }
        if self.focused == Some(i) {
            self.replaces = true;
        }
        Some(self.time.set(i, entered))
    }
}

use super::{Point, swift_max, swift_min};
use crate::model::Frame;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub hue: f64,
    pub saturation: f64,
    pub brightness: f64,
}

pub trait ColorComponents {
    fn unpack(&self, rgb: u32) -> Hsv;
    fn pack(&self, hsv: Hsv) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPart {
    Plane,
    Brightness,
}

pub struct ColorGeometry {
    pub plane: Frame,
    pub bar: Frame,
}

impl ColorGeometry {
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            plane: Frame {
                x: 0.,
                y: 0.,
                width,
                height: swift_max(0., height - 40.),
            },
            bar: Frame {
                x: 42.,
                y: height - 40.,
                width: swift_max(0., width - 84.),
                height: 29.,
            },
        }
    }
    pub fn pointer(&self, brightness: f64) -> Frame {
        Frame {
            x: self.bar.x - 6. + self.bar.width * (1. - brightness),
            y: self.bar.y - 6.,
            width: 12.,
            height: 42.,
        }
    }
    pub fn part(&self, point: Point, pointer: Frame) -> ColorPart {
        let contains = |f: Frame| {
            point.x >= f.x && point.x < f.x + f.width && point.y >= f.y && point.y < f.y + f.height
        };
        if self.bar.width > 0. && (contains(self.bar) || contains(pointer)) {
            ColorPart::Brightness
        } else {
            ColorPart::Plane
        }
    }
    pub fn pick(&self, part: ColorPart, point: Point, mut c: Hsv) -> Hsv {
        let unit = |x: f64| if x > 0. { swift_min(1., x) } else { 0. };
        match part {
            ColorPart::Plane if self.plane.width > 0. && self.plane.height > 0. => {
                c.hue = unit(point.x / self.plane.width);
                c.saturation = unit(1. - point.y / self.plane.height);
            }
            ColorPart::Brightness if self.bar.width > 0. => {
                c.brightness = unit(1. - (point.x - self.bar.x) / self.bar.width)
            }
            _ => (),
        }
        c
    }
}

pub struct ColorPicker {
    pub color: Hsv,
    shown: Option<u32>,
    part: Option<ColorPart>,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self {
            color: Hsv {
                hue: 0.,
                saturation: 1.,
                brightness: 1.,
            },
            shown: None,
            part: None,
        }
    }
}

impl ColorPicker {
    pub fn show(
        &mut self,
        text: &str,
        codec: &impl ColorComponents,
        rules: &impl super::characters::Characters,
    ) -> Result<(), super::field::FieldError> {
        let hex = text.strip_prefix('#').unwrap_or(text);
        let digits = if hex.is_ascii() {
            hex.get(..6)
        } else {
            let mut size = 0;
            for (cluster, _) in super::characters::Clusters::new(rules, hex)?.take(6) {
                size += cluster.len();
            }
            (size == 6).then(|| &hex[..size])
        };
        let Some(next) = digits
            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
        else {
            return Ok(());
        };
        if self.shown != Some(next) {
            if self.shown.is_none() || next != codec.pack(self.color) {
                self.color = codec.unpack(next);
            }
            self.shown = Some(next);
        }
        Ok(())
    }
    pub fn press(
        &mut self,
        point: Point,
        geometry: &ColorGeometry,
        shown: Option<Frame>,
        codec: &impl ColorComponents,
    ) -> u32 {
        let part = geometry.part(
            point,
            shown.unwrap_or_else(|| geometry.pointer(self.color.brightness)),
        );
        self.part = Some(part);
        self.color = geometry.pick(part, point, self.color);
        codec.pack(self.color)
    }
    pub fn drag(
        &mut self,
        mut point: Point,
        geometry: &ColorGeometry,
        codec: &impl ColorComponents,
    ) -> Option<u32> {
        let part = self.part?;
        let before = codec.pack(self.color);
        if part == ColorPart::Plane {
            point.x = swift_max(1., point.x);
        }
        self.color = geometry.pick(part, point, self.color);
        let after = codec.pack(self.color);
        (after != before).then_some(after)
    }
    pub fn release(&mut self, codec: &impl ColorComponents) -> Option<u32> {
        self.part.take().map(|_| codec.pack(self.color))
    }
    pub fn cancel(&mut self) {
        self.part = None;
    }
}
