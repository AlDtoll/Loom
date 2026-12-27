pub use loom_scene_3d::Bounds;
use loom_terrain_particles::rig_math::Vec3;

const APPLE: bool = cfg!(target_vendor = "apple");

pub(crate) trait Ext: Sized {
    const EMPTY: Self;
    const ZERO: Self;
    fn add(&mut self, other: Self);
    fn around(center: Vec3, reach: Vec3) -> Self;
    fn wider(self, reach: f32) -> Self;
}

impl Ext for Bounds {
    const EMPTY: Self = Self {
        lo: [f32::MAX; 3],
        hi: [-f32::MAX; 3],
    };
    const ZERO: Self = Self {
        lo: [0.0; 3],
        hi: [0.0; 3],
    };

    fn add(&mut self, other: Self) {
        *self = self.union(other);
    }

    fn around(center: Vec3, reach: Vec3) -> Self {
        Self {
            lo: std::array::from_fn(|i| center[i] - reach[i]),
            hi: std::array::from_fn(|i| center[i] + reach[i]),
        }
    }

    fn wider(self, reach: f32) -> Self {
        Self {
            lo: self.lo.map(|v| v - reach),
            hi: self.hi.map(|v| v + reach),
        }
    }
}

#[inline(always)]
pub(crate) fn magnitude(v: f32) -> f32 {
    if APPLE {
        v.abs()
    } else if v < 0.0 {
        -v
    } else {
        v
    }
}

#[inline(always)]
pub(crate) fn low(a: Vec3, b: Vec3) -> Vec3 {
    if APPLE {
        [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])]
    } else {
        [lower(a[0], b[0]), lower(a[1], b[1]), lower(a[2], b[2])]
    }
}

#[inline(always)]
pub(crate) fn high(a: Vec3, b: Vec3) -> Vec3 {
    if APPLE {
        [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]
    } else {
        [higher(a[0], b[0]), higher(a[1], b[1]), higher(a[2], b[2])]
    }
}

#[inline(always)]
pub(crate) fn lower(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

#[inline(always)]
pub(crate) fn higher(a: f32, b: f32) -> f32 {
    if b >= a { b } else { a }
}
