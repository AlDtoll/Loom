use super::{Affine, Grid, Stage};
use crate::{hashing::Map, layout::box_model::Size, model::Frame};
use loom_motion::{
    Curve, Rect,
    layer_motion::{MatchedPlace, MatchedViews},
};
use std::sync::Arc;

struct Travel {
    from: Frame,
    began: f64,
    curve: Curve,
}

#[derive(Default)]
pub(crate) struct Matches {
    ids: Map<u32, Arc<str>>,
    shown: Map<u32, Frame>,
    left: MatchedViews,
    leaving: Vec<u32>,
    taken: Vec<(u32, u32)>,
    moving: Map<u32, Travel>,
    sampled: Map<u32, Affine>,
    clock: Option<(Size, Grid, f64)>,
}

impl Matches {
    pub fn name(&mut self, e: u32, id: &str) {
        if id.is_empty() && self.ids.is_empty() {
            return;
        }
        if self.ids.get(&e).map_or("", |old| old.as_ref()) == id {
            return;
        }
        if id.is_empty() {
            self.ids.remove(&e);
            self.forget(e);
        } else {
            self.ids.insert(e, id.into());
        }
    }

    pub fn forget(&mut self, e: u32) {
        let shown = self.shown.remove(&e);
        if !self.ids.is_empty() {
            if let (Some(id), Some(f)) = (self.ids.remove(&e), shown) {
                self.leaving.push(e);
                self.left.add_left(
                    &id,
                    u64::from(e),
                    MatchedPlace {
                        frame: Rect::new(f.x, f.y, f.width, f.height),
                        corner: 0.,
                        retiring: None,
                    },
                );
            }
        }
        if !self.moving.is_empty() {
            self.moving.remove(&e);
        }
        if !self.sampled.is_empty() {
            self.sampled.remove(&e);
        }
    }

    pub fn begin(&mut self, stage: Stage, size: Size, grid: Grid) {
        self.taken.clear();
        if stage.reduces_motion
            || self
                .clock
                .is_none_or(|(old, g, t)| old != size || g != grid || t > stage.time)
        {
            self.shown.clear();
            self.left.clear();
            self.leaving.clear();
            self.moving.clear();
            self.sampled.clear();
        }
        self.moving.retain(|e, travel| {
            if stage.time - travel.began < travel.curve.playing_duration() {
                true
            } else {
                self.sampled.remove(e);
                false
            }
        });
        self.clock = (!stage.reduces_motion).then_some((size, grid, stage.time));
    }

    pub fn end(&mut self) {
        self.leaving.clear();
        self.left.clear();
    }
    pub fn taker(&self, e: u32) -> Option<u32> {
        self.taken.iter().find(|(old, _)| *old == e).map(|&(_, new)| new)
    }
    pub fn moving(&self) -> bool {
        !self.moving.is_empty()
    }
    pub fn named(&self, e: u32) -> bool {
        self.clock.is_some() && self.ids.contains_key(&e)
    }
    pub fn note(&mut self, e: u32, frame: Frame) {
        if self.named(e) {
            self.shown.insert(e, frame);
        }
    }
    pub fn watches(&self) -> bool {
        self.clock.is_some() && !self.ids.is_empty()
    }
    pub fn arriving_frame(&self, e: u32) -> Option<Frame> {
        self.sampled.get(&e)?;
        self.shown.get(&e).copied()
    }

    pub(super) fn has_transforms(&self) -> bool {
        !self.sampled.is_empty()
    }

    pub fn transform(&self, e: u32) -> Option<Affine> {
        self.sampled.get(&e).copied()
    }

    pub fn sample(&mut self, e: u32, frame: Frame, curve: Option<Curve>) -> bool {
        let Some((_, _, now)) = self.clock else {
            return false;
        };
        let Some(id) = self.ids.get(&e) else { return false };
        let mut arrives = false;
        if !self.shown.contains_key(&e)
            && let Some(curve) = curve
            && let Some(old) = self.left.take(id, |_| false)
        {
            arrives = true;
            let left = &self.left;
            if let Some(at) = self.leaving.iter().position(|&old| left.is_taken(u64::from(old))) {
                self.taken.push((self.leaving.swap_remove(at), e));
            }
            let r = old.frame;
            let from = Frame {
                x: r.origin.x,
                y: r.origin.y,
                width: r.size.width,
                height: r.size.height,
            };
            if frame != from {
                self.moving.insert(
                    e,
                    Travel {
                        from,
                        curve,
                        began: now,
                    },
                );
            }
        }
        let mut shown = frame;
        if let Some(t) = self.moving.get(&e) {
            let elapsed = now - t.began;
            if elapsed >= t.curve.playing_duration() {
                self.moving.remove(&e);
                self.sampled.remove(&e);
            } else {
                let progress = t.curve.progress(elapsed);
                let blend = |a: f64, b: f64| a + (b - a) * progress;
                shown = Frame {
                    x: blend(t.from.x, frame.x),
                    y: blend(t.from.y, frame.y),
                    width: blend(t.from.width, frame.width),
                    height: blend(t.from.height, frame.height),
                };
                self.sampled.insert(
                    e,
                    Affine::moved(-frame.x, -frame.y)
                        .then(Affine::scaled(
                            if frame.width > 0. { shown.width / frame.width } else { 1. },
                            if frame.height > 0. { shown.height / frame.height } else { 1. },
                        ))
                        .then(Affine::moved(shown.x, shown.y)),
                );
            }
        }
        self.shown.insert(e, shown);
        arrives
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_replacement_departs_from_the_visible_frame() {
        let mut matched = Matches::default();
        let size = Size {
            width: 400.,
            height: 200.,
        };
        let start = Frame {
            x: 20.,
            y: 10.,
            width: 10.,
            height: 10.,
        };
        let end = Frame {
            x: 140.,
            width: 30.,
            ..start
        };
        let curve = Some(Curve::named("linear", 1., 0.));
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, start, curve);
        matched.end();
        matched.forget(1);
        matched.name(2, "pill");
        matched.begin(Stage::at(1.), size, Grid::default());
        matched.sample(2, end, curve);
        let bounds = |m: &Matches, e, f| m.transform(e).unwrap().bounds(f);
        assert_eq!(bounds(&matched, 2, end), start);
        matched.end();
        assert!(matched.taker(1) == Some(2) && matched.taker(2).is_none());
        matched.begin(Stage::at(1.5), size, Grid::default());
        matched.sample(2, end, curve);
        let middle = bounds(&matched, 2, end);
        assert_eq!(
            middle,
            Frame {
                x: 80.,
                width: 20.,
                ..start
            }
        );
        assert_eq!(matched.arriving_frame(2), Some(middle));
        assert!(matched.taker(1).is_none());
        matched.name(2, "bar");
        matched.sample(2, end, curve);
        assert_eq!(bounds(&matched, 2, end), middle);
        matched.forget(2);
        matched.name(3, "bar");
        matched.sample(3, start, curve);
        assert_eq!(bounds(&matched, 3, start), middle);
        matched.end();
        matched.begin(Stage::at(3.), size, Grid::default());
        assert!(!matched.moving());
        assert!(matched.transform(3).is_none());
        assert!(matched.arriving_frame(3).is_none());
    }

    #[test]
    fn a_view_that_arrives_without_a_size_shrinks_from_the_place_left() {
        let size = Size { width: 400., height: 200. };
        let left = Frame { x: 20., y: 10., width: 40., height: 40. };
        let empty = Frame { x: 60., width: 0., ..left };
        let curve = Some(Curve::named("linear", 1., 0.));
        let mut matched = Matches::default();
        matched.begin(Stage::at(0.), size, Grid::default());
        matched.name(1, "pill");
        matched.sample(1, left, curve);
        matched.end();
        matched.forget(1);
        matched.name(2, "pill");
        for (time, x, width) in [(1., 20., 40.), (1.5, 40., 20.)] {
            matched.begin(Stage::at(time), size, Grid::default());
            matched.sample(2, empty, curve);
            assert_eq!(matched.arriving_frame(2), Some(Frame { x, width, ..left }));
            assert_eq!(matched.transform(2).unwrap().bounds(empty).x, x);
            matched.end();
        }
        matched.begin(Stage::at(2.), size, Grid::default());
        matched.sample(2, empty, curve);
        assert!(matched.arriving_frame(2).is_none());
    }
}
