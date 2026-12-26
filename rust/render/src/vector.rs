use crate::{
    Frame, TableRange,
    geometry::Affine,
    list::{Command, DisplayList, Error, Path, PathStyle, Trust, frame_ok},
    path::coordinate_count,
    runtime::{Rgba, packed},
};
pub use loom_runtime::document::{Picture as VectorPicture, VectorLimits, VectorPaint};

#[derive(Default)]
pub struct VectorDrawing<'a> {
    verbs: &'a [u8],
    coordinates: Vec<f32>,
    dashes: Vec<f32>,
    paths: Vec<Path>,
    commands: Vec<Command>,
}

fn fit(source: &VectorPicture<'_>, frame: Frame) -> Affine {
    let [x, y, w, h] = source.view_box.map(f64::from);
    let (mut sx, mut sy) = (frame.width / w, frame.height / h);
    let (mut dx, mut dy) = (0., 0.);
    if source.align != 0 {
        let k = if source.is_slice {
            sx.max(sy)
        } else {
            sx.min(sy)
        };
        sx = k;
        sy = k;
        dx = (frame.width - w * k) * f64::from((source.align - 1) % 3) / 2.;
        dy = (frame.height - h * k) * f64::from((source.align - 1) / 3) / 2.;
    }
    Affine {
        a: sx,
        d: sy,
        tx: dx - x * sx,
        ty: dy - y * sy,
        ..Affine::IDENTITY
    }
    .then(Affine {
        tx: frame.x,
        ty: frame.y,
        ..Affine::IDENTITY
    })
}

fn affine(source: &VectorPicture<'_>, index: i32) -> Affine {
    let t = source.transform(index);
    Affine {
        a: t.a,
        b: t.b,
        c: t.c,
        d: t.d,
        tx: t.tx,
        ty: t.ty,
    }
}

fn color(
    paint: VectorPaint,
    current: Rgba,
    tint: Option<Rgba>,
    alpha: f64,
) -> Result<Option<u32>, Error> {
    let rgba = match paint {
        VectorPaint::None => return Ok(None),
        VectorPaint::Current => tint.unwrap_or(current),
        VectorPaint::Color(v) => {
            let original = v.to_be_bytes().map(|value| f64::from(value) / 255.);
            if let Some(mut t) = tint {
                t[3] *= original[3];
                t
            } else {
                original
            }
        }
        VectorPaint::Gradient(_) => return Err(Error::Effect),
    };
    Ok(Some(packed(rgba, alpha)))
}

impl<'a> VectorDrawing<'a> {
    pub fn new(
        source: &'a VectorPicture<'_>,
        frame: Frame,
        current: Rgba,
        tint: Option<Rgba>,
        trust: Trust,
    ) -> Result<Self, Error> {
        source
            .validate(match trust {
                Trust::Untrusted => &VectorLimits::UNTRUSTED,
                Trust::User | Trust::App => &VectorLimits::APP,
            })
            .map_err(|_| Error::Geometry)?;
        if !frame_ok(frame) {
            return Err(Error::Geometry);
        }
        if frame.width <= 0. || frame.height <= 0. || tint.is_some_and(|t| packed(t, 1.) & 255 == 0)
        {
            return Ok(Self::default());
        }
        let mut result = Self {
            verbs: &source.verbs,
            coordinates: source.points.iter().collect(),
            paths: Vec::with_capacity(source.nodes.len()),
            commands: Vec::with_capacity(source.nodes.len()),
            ..Default::default()
        };
        let mut stack = vec![(source.nodes.len(), fit(source, frame), 1.)];
        let mut i = 0;
        while i < source.nodes.len() {
            while stack.last().is_some_and(|&(end, _, _)| end == i) {
                stack.pop();
            }
            let &(_, parent, opacity) = stack.last().ok_or(Error::Group)?;
            let node = source.nodes[i];
            if node.clip >= 0 {
                let clip = source.clips[node.clip as usize];
                if clip.start == clip.end {
                    i = node.end as usize;
                    continue;
                }
                return Err(Error::Effect);
            }
            if node.effect >= 0 {
                return Err(Error::Effect);
            }
            let transform = affine(source, node.transform).then(parent);
            let alpha = opacity * f64::from(node.opacity);
            if !transform.is_finite() || !alpha.is_finite() {
                return Err(Error::Geometry);
            }
            i += 1;
            if node.is_group {
                stack.push((node.end as usize, transform, alpha));
                continue;
            }
            let verbs = TableRange {
                start: node.verb_start as u32,
                count: node.verb_count as u32,
            };
            let count = coordinate_count(verbs.slice(result.verbs).ok_or(Error::Index)?)?;
            let coordinates = TableRange {
                start: node.point_start as u32,
                count: count as u32,
            };
            let mut emit = |style, color| {
                result
                    .commands
                    .push(Command::Path(result.paths.len() as u32));
                result.paths.push(Path {
                    verbs,
                    coordinates,
                    transform,
                    style,
                    color,
                    gradient: None,
                });
            };
            if let Some(fill) = color(
                node.fill,
                current,
                tint,
                f64::from(node.fill_opacity) * alpha,
            )? {
                emit(
                    PathStyle::Fill {
                        even_odd: node.is_even_odd,
                    },
                    fill,
                );
            }
            if node.is_stroked()
                && let Some(stroke) = color(
                    node.stroke,
                    current,
                    tint,
                    f64::from(node.stroke_opacity) * alpha,
                )?
            {
                let scale = transform.magnitude();
                let dash = TableRange {
                    start: result.dashes.len() as u32,
                    count: node.dash_count as u32,
                };
                let lengths = source
                    .dashes
                    .range(node.dash_start as usize, dash.count as usize)
                    .ok_or(Error::Index)?;
                result
                    .dashes
                    .extend(lengths.map(|v| (f64::from(v) * scale) as f32));
                emit(
                    PathStyle::Stroke {
                        width: (f64::from(node.stroke_width) * scale) as f32,
                        miter: node.miter,
                        cap: node.cap.into(),
                        join: node.join.into(),
                        dash,
                    },
                    stroke,
                );
            }
        }
        result.list().validate()?;
        Ok(result)
    }

    pub fn list(&self) -> DisplayList<'_> {
        DisplayList {
            verbs: self.verbs,
            coordinates: &self.coordinates,
            dashes: &self.dashes,
            paths: &self.paths,
            commands: &self.commands,
            ..Default::default()
        }
    }
}
