use super::super::{Frame as Recorded, Shape};
use super::{
    Batch, Error, Item,
    exit_groups::{adjust_opacity, copy_shape},
    layer, soft, stage,
};
use gpui::{Bounds, Pixels, Point, px};
use loom_render::drawing::{Swap, SwapMove, SwapPose};
use std::{collections::HashMap, ops::Range, rc::Rc};

#[derive(Clone)]
struct Picture {
    record: Rc<Recorded>,
    items: Range<usize>,
    origin: [f64; 2],
    bounds: super::Frame,
    background: bool,
    frozen: Option<Rc<super::resources::DecodedPicture>>,
}

struct Kept {
    turn: u32,
    now: Picture,
    old: Option<Picture>,
}

#[derive(Default)]
pub(super) struct Groups {
    kept: HashMap<u64, Kept>,
}

pub(super) struct Drawn {
    id: u64,
    turn: u32,
    origin: [f64; 2],
    bounds: super::Frame,
    background: bool,
    now: Side,
    old: Option<Picture>,
}

enum Side {
    Items(Range<usize>),
    Copied(Rc<Recorded>),
}

fn count() -> usize {
    stage(|s| s.frame.items.len())
}

fn rewind(start: usize) {
    stage(|s| {
        s.frame.items.truncate(start);
        s.layers.forget(start);
    });
}

fn copied(items: Range<usize>) -> Option<Rc<Recorded>> {
    stage(|s| {
        let mut record = Recorded::default();
        for item in s.frame.items.get(items)? {
            let shape = copy_shape(&item.shape, &s.frame, &mut record, 0, Point::default()).ok()?;
            record.items.push(Item {
                clip: item.clip,
                shape,
                curve: item.curve,
            });
        }
        Some(Rc::new(record))
    })
}

impl Groups {
    fn old(&self, swap: &Swap) -> Option<&Picture> {
        let kept = self.kept.get(&swap.id)?;
        if kept.turn == swap.turn {
            kept.old.as_ref()
        } else {
            Some(&kept.now)
        }
    }

    pub(super) fn commit(&mut self, frame: Option<Rc<Recorded>>, drawn: Vec<Drawn>) {
        self.kept.clear();
        for swap in drawn {
            let now = match swap.now {
                Side::Copied(record) => Picture {
                    items: 0..record.items.len(),
                    record,
                    origin: swap.origin,
                    bounds: swap.bounds,
                    background: swap.background,
                    frozen: None,
                },
                Side::Items(items) => {
                    let Some(record) = frame.clone() else {
                        continue;
                    };
                    Picture {
                        record,
                        items,
                        origin: swap.origin,
                        bounds: swap.bounds,
                        background: swap.background,
                        frozen: None,
                    }
                }
            };
            self.kept.insert(
                swap.id,
                Kept {
                    turn: swap.turn,
                    now,
                    old: swap.old,
                },
            );
        }
    }

    pub(super) fn texts(&self) -> impl Iterator<Item = u32> {
        self.kept
            .values()
            .flat_map(|kept| [Some(&kept.now), kept.old.as_ref()])
            .flatten()
            .filter_map(|picture| picture.record.items.get(picture.items.clone()))
            .flatten()
            .filter_map(|item| match item.shape {
                Shape::Text(handle, ..) => Some(handle),
                _ => None,
            })
    }
}

impl Picture {
    fn freeze(&mut self, batch: &mut Batch<'_>) -> Result<(), Error> {
        if self.frozen.is_some() {
            return Ok(());
        }
        let bounds = self.bounds;
        if bounds.width <= 0. || bounds.height <= 0. {
            return Ok(());
        }
        let mut children = self.clone();
        if self.background {
            if self.items.len() <= 1
                || !self
                    .record
                    .items
                    .get(self.items.start)
                    .is_some_and(|item| matches!(item.shape, Shape::Quad(..)))
            {
                return Ok(());
            }
            children.items.start += 1;
        }
        let image = super::resources::DecodedPicture::create();
        let id = image.handle()?;
        soft::loom_snapshot_begin();
        let captured = children.replay(batch, self.origin, [-bounds.x, -bounds.y], 1.);
        let done = soft::loom_snapshot_children(id, bounds.width as f32, bounds.height as f32);
        captured?;
        if done {
            self.frozen = Some(Rc::new(image));
        }
        Ok(())
    }

    fn paint(
        &self,
        batch: &mut Batch<'_>,
        origin: [f64; 2],
        bounds: super::Frame,
        shift: [f64; 2],
        alpha: f64,
    ) -> Result<(), Error> {
        let Some(image) = self
            .frozen
            .as_ref()
            .filter(|_| bounds.width > 0. && bounds.height > 0.)
        else {
            return self.replay(batch, origin, shift, alpha);
        };
        if self.background {
            let mut background = self.clone();
            background.items.end = self.items.start + 1;
            background.replay(batch, origin, shift, alpha)?;
        }
        super::media::loom_snapshot_paint(
            image.handle()?,
            (bounds.x + shift[0]) as f32,
            (bounds.y + shift[1]) as f32,
            bounds.width as f32,
            bounds.height as f32,
            alpha as f32,
        );
        Ok(())
    }

    fn replay(
        &self,
        batch: &mut Batch<'_>,
        origin: [f64; 2],
        shift: [f64; 2],
        alpha: f64,
    ) -> Result<(), Error> {
        let items = self.record.items.get(self.items.clone()).ok_or(Error::Index)?;
        batch.spend(items.len())?;
        let by = [0, 1].map(|axis| (origin[axis] - self.origin[axis] + shift[axis]) as f32);
        let by = Point {
            x: px(by[0]),
            y: px(by[1]),
        };
        let start = count();
        let whole = stage(|s| {
            let Some(outer) = s.visible_clip(None) else {
                return true;
            };
            for item in items {
                let Ok(mut shape) = copy_shape(&item.shape, &self.record, &mut s.frame, 0, by)
                else {
                    return false;
                };
                if alpha < 1. && !adjust_opacity(&mut shape, alpha as f32) {
                    return false;
                }
                let clip = (item.clip + by).intersect(&outer);
                if !clip.is_empty() {
                    s.frame.items.push(Item {
                        clip,
                        shape,
                        curve: item.curve,
                    });
                }
            }
            true
        });
        if whole {
            return Ok(());
        }
        rewind(start);
        if by == Point::default() && alpha >= 1. || !soft::loom_turn_begin() {
            return Err(Error::Effect);
        }
        self.replay(batch, self.origin, [0.; 2], 1.)?;
        soft::loom_turn_end(1., 0., 0., 1., by.x.into(), by.y.into(), alpha as f32)
            .then_some(())
            .ok_or(Error::Effect)
    }
}

fn faded(
    batch: &mut Batch<'_>,
    pose: SwapPose,
    mut draw: impl FnMut(&mut Batch<'_>, [f64; 2], f64) -> Result<(), Error>,
) -> Result<(), Error> {
    if pose.opacity <= 0. {
        return Ok(());
    }
    if pose.opacity < 1. && layer::loom_fade_begin() {
        let start = count();
        draw(batch, pose.offset, 1.)?;
        if layer::loom_fade_end(pose.opacity as f32) {
            return Ok(());
        }
        rewind(start);
    }
    draw(batch, pose.offset, pose.opacity)
}

pub(super) fn draw(
    batch: &mut Batch<'_>,
    swap: &Swap,
    origin: [f64; 2],
    bounds: super::Frame,
    turn: impl Fn([f64; 2]) -> [f64; 2],
    card: Option<super::BoxShape>,
    mut body: impl FnMut(&mut Batch<'_>, [f64; 2], f64, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let old = swap
        .motion
        .and_then(|_| batch.former.and_then(|groups| groups.old(swap)).cloned());
    let start = count();
    let keep = |now: Side, old: Option<Picture>, batch: &mut Batch<'_>| {
        batch.swapped.push(Drawn {
            id: swap.id,
            turn: swap.turn,
            origin,
            bounds,
            background: swap.snapshot.is_some_and(|(_, background)| background),
            now,
            old,
        })
    };
    let (Some(motion), Some(mut old)) = (swap.motion, old) else {
        body(batch, [0.; 2], 1., 1.)?;
        let items = start.min(count())..count();
        if !stage(|s| s.is_layered()) {
            keep(Side::Items(items), None, batch);
        } else if let Some(now) = copied(items) {
            keep(Side::Copied(now), None, batch);
        }
        return Ok(());
    };
    let inner = batch.swapped.len();
    body(batch, [0.; 2], 1., 1.)?;
    let Some(now) = copied(start.min(count())..count()) else {
        return Ok(());
    };
    let progress = motion.progress;
    let result = (|| {
        rewind(start);
        if card.is_none() && swap.snapshot.is_some() {
            old.freeze(batch)?;
        }
        if progress <= 0. {
            return old.paint(batch, origin, bounds, [0.; 2], 1.);
        }
        if let Some(card) = card {
            let frame = card.frame;
            let shift = [-frame.x, -frame.y];
            let snapshot = if progress < 0.5 {
                let picture = super::resources::DecodedPicture::create();
                let id = picture.handle()?;
                soft::loom_snapshot_begin();
                let captured = old.replay(batch, origin, shift, 1.);
                let done =
                    soft::loom_snapshot_children(id, frame.width as f32, frame.height as f32);
                captured?;
                if !done {
                    return Err(Error::Effect);
                }
                Some(picture)
            } else {
                None
            };
            return flip(batch, card, progress, |batch, size| {
                if let Some(image) = &snapshot {
                    super::media::loom_snapshot_paint(
                        image.handle()?,
                        0.,
                        0.,
                        (size * frame.width) as f32,
                        (size * frame.height) as f32,
                        1.,
                    );
                    Ok(())
                } else {
                    body(batch, shift, 1., size)
                }
            });
        }
        let poses = motion.movement.poses(progress, swap.size);
        if motion.movement == SwapMove::Fade && layer::loom_fade_begin() {
            old.paint(batch, origin, bounds, [0.; 2], 1.)?;
            if layer::loom_fade_begin() {
                body(batch, [0.; 2], 1., 1.)?;
                if layer::loom_cross_end(progress as f32) {
                    return Ok(());
                }
            } else {
                layer::loom_fade_end(0.);
            }
            rewind(start);
        }
        let new_first = matches!(motion.movement, SwapMove::Push(_));
        for side in if new_first { [1, 0] } else { [0, 1] } {
            faded(batch, poses[side], |batch, offset, alpha| {
                if side == 1 {
                    body(batch, offset, alpha, 1.)
                } else {
                    old.paint(batch, origin, bounds, turn(offset), alpha)
                }
            })?;
        }
        Ok(())
    })();
    if result.is_err() {
        rewind(start);
        body(batch, [0.; 2], 1., 1.)?;
    }
    batch.swapped.truncate(inner);
    keep(Side::Copied(now), result.is_ok().then_some(old), batch);
    Ok(())
}

fn flip(
    batch: &mut Batch<'_>,
    shape: super::BoxShape,
    progress: f64,
    face: impl FnOnce(&mut Batch<'_>, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let bounds = shape.frame;
    let x = bounds.x + bounds.width * 0.5;
    let y = bounds.y + bounds.height * 0.5;
    let wave = (progress * std::f64::consts::PI).sin();
    let angle = (progress - if progress < 0.5 { 0. } else { 1. }) * std::f64::consts::PI;
    let scale = 1. - wave * 0.1;
    let width = angle.cos() * scale;
    let p = angle.sin() / 650.;
    let hw = bounds.width * 0.5;
    let hh = bounds.height * 0.5;
    let r = 1. - p * hw;
    let near = (1. - p.abs() * hw).max(1e-6);
    let stretch = (width.hypot(hh * scale * p) / near).max(scale) / near;
    let device = stage(|s| f64::from(s.scale));
    let max_size = (8e6 / (bounds.width * bounds.height))
        .sqrt()
        .min(4000. / bounds.width.max(bounds.height))
        / device;
    let size = ((stretch * 4.).ceil() / 4.).max(0.25).min(max_size);
    if !size.is_finite() || size <= 0. || !soft::loom_turn_begin() {
        return Err(Error::Effect);
    }
    let mut local = shape;
    local.frame = super::Frame {
        x: 0.,
        y: 0.,
        width: size * bounds.width,
        height: size * bounds.height,
    };
    local.radii = shape.radii.map(|v| v * size as f32);
    let drawn = face(batch, size).and_then(|()| {
        let color = 0x003a8000 | (wave * 0.55 * 255.).round() as u32;
        stage(|s| {
            batch.quad(
                s,
                super::Quad {
                    shape: local,
                    color,
                    ..Default::default()
                },
                1.,
            )
        })
    });
    soft::loom_turn_depth((p / size) as f32, 0., r as f32);
    let done = soft::loom_turn_end(
        ((width + x * p) / size) as f32,
        (y * p / size) as f32,
        0.,
        (scale / size) as f32,
        (x * r - hw * width) as f32,
        (y * r - hh * scale) as f32,
        if drawn.is_ok() { 1. } else { f32::NAN },
    );
    drawn?;
    done.then_some(()).ok_or(Error::Effect)
}
