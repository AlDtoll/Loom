use super::super::{self as host, Step};
use super::{Batch, Command, Error, PathStyle, Quad, faded, stage};
use loom_render::geometry::Affine;

pub(super) fn contour(q: Quad, inset: f64, transform: Affine) {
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
    pub(super) fn gradient_picture(
        &mut self,
        i: u32,
        transform: Affine,
        opacity: f64,
    ) -> Result<(), Error> {
        let p = self.list.gradients[i as usize];
        let Some(placed) = p.placement(transform, opacity) else {
            return Ok(());
        };
        if placed.transformed && p.radius.is_some() {
            let scale = stage(|s| f64::from(s.scale));
            if placed.area.width * placed.area.height * scale * scale > 65_536.
                && p.contained_ellipse()
            {
                return self.rings(p, transform, opacity);
            }
        }
        self.brush(p.gradient, if p.radius.is_some() { 1. } else { opacity })?;
        if !host::conic::placed(placed) {
            if p.radius.is_some() {
                return self.rings(p, transform, opacity);
            }
            if let Some(stop) = p
                .gradient
                .stops
                .slice(self.list.stops)
                .and_then(|s| s.last())
            {
                let q = Quad {
                    shape: p.shape,
                    color: stop.color,
                    ..Default::default()
                };
                if transform.straight() {
                    let mut quad = q;
                    quad.shape.frame = transform.bounds(q.shape.frame);
                    quad.shape.radii = q
                        .shape
                        .radii
                        .map(|r| (f64::from(r) * transform.magnitude()) as f32);
                    stage(|s| self.quad(s, quad, opacity))?;
                } else {
                    contour(q, 0., transform);
                    host::loom_path_fill(faded(q.color, opacity), false);
                }
            }
        }
        Ok(())
    }

    pub(super) fn exact(
        &mut self,
        transform: Affine,
        children: &[Command],
        opacity: f64,
    ) -> Result<(), Error> {
        self.spend(children.len())?;
        let scale = transform.magnitude();
        let straight = transform.straight();
        for command in children {
            match *command {
                Command::Quad(i) => {
                    let mut q = self.list.quads[i as usize];
                    if straight {
                        q.shape.frame = transform.bounds(q.shape.frame);
                        q.shape.radii =
                            q.shape.radii.map(|value| (f64::from(value) * scale) as f32);
                        q.border = (f64::from(q.border) * scale) as f32;
                        stage(|s| self.quad(s, q, opacity))?;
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
                Command::GradientPicture(i) => self.gradient_picture(i, transform, opacity)?,
                Command::Picture(i) if straight => {
                    let mut p = self.list.pictures[i as usize];
                    p.shape.frame = transform.bounds(p.shape.frame);
                    p.image = transform.bounds(p.image);
                    p.shape.radii = p.shape.radii.map(|r| (f64::from(r) * scale) as f32);
                    self.picture(p, opacity)?;
                }
                _ => return Err(Error::Effect),
            }
        }
        Ok(())
    }
}
