use crate::{
    Frame,
    list::{BoxShape, DisplayList, Error, MAX_COMMANDS, Picture, Quad, TextLine, frame_ok},
};
pub use loom_runtime::{
    display::{Display, DisplayLayer, Grid, Op, Rgba},
    layout::style::Align,
};

pub trait Bindings {
    fn corners(&self, _layer: &DisplayLayer) -> Result<([f32; 4], bool), Error> {
        Err(Error::Resource)
    }
    fn text(
        &self,
        _layer: &DisplayLayer,
        _frame: Frame,
        _rgba: Rgba,
        _align: Align,
    ) -> Result<&[TextLine], Error> {
        Err(Error::Resource)
    }
    fn picture(&self, _layer: &DisplayLayer, _frame: Frame) -> Result<Picture, Error> {
        Err(Error::Resource)
    }
    fn vector(
        &self,
        _layer: &DisplayLayer,
        _frame: Frame,
        _id: u32,
        _color: Rgba,
        _tint: Option<Rgba>,
    ) -> Result<DisplayList<'_>, Error> {
        Err(Error::Resource)
    }
}

impl Bindings for () {}

#[derive(Clone, Copy)]
pub struct RuntimeFrame<'a> {
    pub display: &'a Display,
    pub resources: &'a dyn Bindings,
}

pub enum Input<'a> {
    Runtime(RuntimeFrame<'a>),
    Commands(DisplayList<'a>),
}

impl<'a> From<DisplayList<'a>> for Input<'a> {
    fn from(value: DisplayList<'a>) -> Self {
        Self::Commands(value)
    }
}
impl<'a> From<RuntimeFrame<'a>> for Input<'a> {
    fn from(value: RuntimeFrame<'a>) -> Self {
        Self::Runtime(value)
    }
}
impl<'a> From<&'a Display> for Input<'a> {
    fn from(display: &'a Display) -> Self {
        Self::Runtime(RuntimeFrame {
            display,
            resources: &(),
        })
    }
}

fn color_ok(color: Rgba) -> bool {
    color.into_iter().all(f64::is_finite)
}

pub fn packed([r, g, b, a]: Rgba, opacity: f64) -> u32 {
    u32::from_be_bytes([r, g, b, a * opacity].map(|v| (v * 255.).round() as u8))
}

impl Input<'_> {
    pub fn validate(&self) -> Result<(), Error> {
        let frame = match self {
            Self::Commands(list) => return list.validate(),
            Self::Runtime(frame) => frame,
        };
        let display = frame.display;
        if !display.is_complete()
            || display.layers.len() > MAX_COMMANDS
            || display.ops.len() > MAX_COMMANDS
        {
            return Err(Error::Limit);
        }
        if display
            .layers
            .first()
            .map_or(!display.ops.is_empty(), |l| l.ops != 0)
        {
            return Err(Error::Index);
        }
        let mut last = 0;
        for layer in &display.layers {
            if layer.ops < last || layer.ops as usize > display.ops.len() {
                return Err(Error::Index);
            }
            if !frame_ok(layer.frame) || !frame_ok(layer.clip) || !layer.opacity.is_finite() {
                return Err(Error::Geometry);
            }
            last = layer.ops;
        }
        for &op in &display.ops {
            let ok = match op {
                Op::Fill {
                    frame,
                    color,
                    radius,
                    ..
                } => frame_ok(frame) && color_ok(color) && (radius as f32).is_finite(),
                Op::Stroke {
                    frame,
                    color,
                    radius,
                    width,
                } => {
                    frame_ok(frame)
                        && color_ok(color)
                        && (radius as f32).is_finite()
                        && (width as f32).is_finite()
                        && width >= 0.
                }
                Op::Corners { frame, color } | Op::Text { frame, color, .. } => {
                    frame_ok(frame) && color_ok(color)
                }
                Op::Picture { frame, radius } => frame_ok(frame) && (radius as f32).is_finite(),
                Op::Vector {
                    frame, color, tint, ..
                } => frame_ok(frame) && color_ok(color) && tint.is_none_or(color_ok),
            };
            if !ok {
                return Err(Error::Geometry);
            }
        }
        Ok(())
    }
}

pub fn rectangle(op: Op, opacity: f64) -> Option<Quad> {
    let (frame, radius, color, border, border_color) = match op {
        Op::Fill {
            frame,
            color,
            radius,
            ellipse,
        } => {
            let radius = if ellipse {
                frame.width.min(frame.height) * 0.5
            } else {
                radius
            };
            (frame, radius, packed(color, opacity), 0., 0)
        }
        Op::Stroke {
            frame,
            color,
            radius,
            width,
        } => (frame, radius, 0, width as f32, packed(color, opacity)),
        _ => return None,
    };
    let radius = radius.clamp(0., frame.width.min(frame.height).max(0.) * 0.5) as f32;
    Some(Quad {
        shape: BoxShape {
            frame,
            radii: [radius; 4],
            smooth: false,
        },
        color,
        border,
        border_color,
        gradient: None,
    })
}
