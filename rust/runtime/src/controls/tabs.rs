use super::{Point, swift_max, swift_min};
use crate::model::Frame;

pub struct TabLayout<'a> {
    pub width: f64,
    pub rtl: bool,
    pub leading_frames: &'a [Frame],
    pub item_frames: &'a [Frame],
}

fn center(frame: Frame) -> f64 {
    super::frame_midpoint(frame.x, frame.width)
}

impl TabLayout<'_> {
    pub fn position(&self, x: f64) -> f64 {
        let x = if self.rtl { self.width - x } else { x };
        for (index, pair) in self.leading_frames.windows(2).enumerate() {
            let left = center(pair[0]);
            let right = center(pair[1]);
            if x < right {
                return index as f64
                    + swift_min(1., swift_max(0., (x - left) / swift_max(1., right - left)));
            }
        }
        self.leading_frames.len().saturating_sub(1) as f64
    }

    pub fn overshoot(&self, x: f64) -> f64 {
        let Some((&first, &last)) = self.item_frames.first().zip(self.item_frames.last()) else {
            return 0.;
        };
        let (left, right) = if self.rtl {
            (last, first)
        } else {
            (first, last)
        };
        if x < center(left) {
            return swift_max(x, swift_min(center(left), left.width / 2.)) - center(left);
        }
        if x > center(right) {
            swift_min(x, swift_max(center(right), self.width - right.width / 2.)) - center(right)
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TabGesture {
    pub start: Point,
    pub center: f64,
    pub source: usize,
    pub pressed_at: f64,
    pub held_position: Option<f64>,
    pub reorders: bool,
    pub position: f64,
    pub overshoot: f64,
    pub destination: usize,
    pub dragging: bool,
}

impl TabGesture {
    pub fn new(
        start: Point,
        center: f64,
        source: usize,
        pressed_at: f64,
        held_position: Option<f64>,
    ) -> Self {
        Self {
            start,
            center,
            source,
            pressed_at,
            held_position,
            reorders: false,
            position: source as f64,
            overshoot: 0.,
            destination: source,
            dragging: false,
        }
    }

    pub fn drag(
        &mut self,
        point: Point,
        clock: f64,
        layout: &TabLayout<'_>,
        can_reorder: bool,
    ) -> Option<(bool, bool)> {
        let delta = point.x - self.start.x;
        if !(self.dragging || delta.abs() >= 3.) {
            return None;
        }
        let started = !self.dragging;
        if started {
            self.reorders = can_reorder && clock > self.pressed_at + 0.25;
        }
        let x = self.center + delta;
        let next = layout.position(x);
        if self.reorders {
            let direction = if next >= self.destination as f64 {
                1.
            } else {
                -1.
            };
            let target = layout
                .position(x - direction * if layout.rtl { -1. } else { 1. } * 4.)
                .round() as usize;
            if (target as f64 - self.destination as f64) * direction > 0. {
                self.destination = target;
            }
        }
        let changed = self.position != next;
        self.position = next;
        self.overshoot = layout.overshoot(x);
        self.dragging = true;
        Some((started, changed))
    }

    pub fn nearest(self, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        (self.position.round() as usize).min(count - 1)
    }

    pub fn slot(self, i: usize) -> usize {
        if self.reorders && self.dragging && self.source != i {
            self.moved_index(i)
        } else {
            i
        }
    }

    pub fn moved_index(self, i: usize) -> usize {
        if i == self.source {
            self.destination
        } else if self.source < i && i <= self.destination {
            i - 1
        } else if self.destination <= i && i < self.source {
            i + 1
        } else {
            i
        }
    }

    pub fn followed_position(self, i: usize) -> Option<f64> {
        if i != self.source {
            None
        } else if self.reorders && self.dragging {
            Some(self.position)
        } else {
            self.held_position
        }
    }
}
