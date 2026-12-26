use super::super::{self as host, Step};
use super::{Batch, Command, Error, PathStyle, Quad, faded, stage};
use loom_render::geometry::Affine;

fn contour(q: Quad, inset: f64, transform: Affine) {
    let frame = q.shape.frame;
    let left = frame.x + inset;
    let top = frame.y + inset;
    let right = left + (frame.width - 2. * inset);
    let bottom = top + (frame.height - 2. * inset);
    let [tl, tr, br, bl] = q.shape.radii.map(|r| (f64::from(r) - inset).max(0.));
    let edge = 1. - 0.5522847498;
    let point = |x, y| {
        let (x, y) = transform.apply(x, y);
        [host::finite(x as f32), host::finite(y as f32)]
    };
    let line = |x, y| {
        let [x, y] = point(x, y);
        Step::Line(x, y)
    };
    let curve = |ax, ay, bx, by, x, y| {
        let [ax, ay] = point(ax, ay);
        let [bx, by] = point(bx, by);
        let [x, y] = point(x, y);
        Step::Cubic([ax, ay, bx, by, x, y])
    };
    host::loom_path_begin();
    stage(|s| {
        let [x, y] = point(left + tl, top);
        s.steps.push(Step::Move(x, y));
        s.steps.push(line(right - tr, top));
        if tr > 0. {
            s.steps.push(curve(
                right - tr * edge,
                top,
                right,
                top + tr * edge,
                right,
                top + tr,
            ));
        }
        s.steps.push(line(right, bottom - br));
        if br > 0. {
            s.steps.push(curve(
                right,
                bottom - br * edge,
                right - br * edge,
                bottom,
                right - br,
                bottom,
            ));
        }
        s.steps.push(line(left + bl, bottom));
        if bl > 0. {
            s.steps.push(curve(
                left + bl * edge,
                bottom,
                left,
                bottom - bl * edge,
                left,
                bottom - bl,
            ));
        }
        s.steps.push(line(left, top + tl));
        if tl > 0. {
            s.steps.push(curve(
                left,
                top + tl * edge,
                left + tl * edge,
                top,
                left + tl,
                top,
            ));
        }
        s.steps.push(Step::Close);
    });
}

impl Batch<'_> {
    pub(super) fn exact(
        &mut self,
        transform: Affine,
        children: &[Command],
        opacity: f64,
    ) -> Result<(), Error> {
        self.spend(children.len())?;
        let scale = (transform.a * transform.d - transform.b * transform.c)
            .abs()
            .sqrt();
        let straight = transform.b.abs() < 1e-9
            && transform.c.abs() < 1e-9
            && transform.a > 0.
            && transform.d > 0.;
        for command in children {
            match *command {
                Command::Quad(i) => {
                    let mut q = self.list.quads[i as usize];
                    if straight {
                        q.shape.frame = transform.bounds(q.shape.frame);
                        q.shape.radii =
                            q.shape.radii.map(|value| (f64::from(value) * scale) as f32);
                        q.border = (f64::from(q.border) * scale) as f32;
                        stage(|s| self.quad(s, q, opacity));
                        continue;
                    }
                    if q.color & 255 != 0 || q.gradient.is_some() {
                        contour(q, 0., transform);
                        if let Some(gradient) = q.gradient {
                            self.brush(gradient, opacity)?;
                        }
                        host::loom_path_fill(faded(q.color, opacity), false);
                    }
                    if q.border > 0. {
                        contour(q, f64::from(q.border) / 2., transform);
                        host::loom_path_stroke(
                            faded(q.border_color, opacity),
                            (f64::from(q.border) * scale) as f32,
                            0,
                            0,
                        );
                    }
                }
                Command::Path(i) => {
                    let mut path = self.list.paths[i as usize];
                    path.transform = path.transform.then(transform);
                    if let PathStyle::Stroke { width, .. } = &mut path.style {
                        *width = (f64::from(*width) * scale) as f32;
                    }
                    self.path(path, opacity, scale as f32)?;
                }
                _ => return Err(Error::Effect),
            }
        }
        Ok(())
    }
}
