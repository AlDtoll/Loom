use crate::collide::{Collide, LocalManifold, Scratch, TerrainManifold};
use crate::distance::p3_distance_default;
use crate::heightfield::{HeightSamples, HeightfieldPatch};
use crate::math::{
    Aabb, F4, LINEAR_SLOP, Quat, SPECULATIVE_DISTANCE, Transform, V3, inv_rotate, quat_axis_angle,
    rotate,
};
use crate::shapes::{GeometryRows, PolyData, Proxy, ShapeKind};
use crate::world_types::{BodySim, SatCache, ShapeData};

pub fn shape_proxy<'a>(
    shape: &ShapeData,
    polys: &[PolyData],
    geometry: GeometryRows<'a>,
    size: f32,
) -> Proxy<'a> {
    match shape.kind {
        ShapeKind::Sphere => Proxy::point(V3::ZERO, shape.radius * size),
        ShapeKind::Capsule => Proxy::segment(
            V3::new(0.0, shape.half_height * size, 0.0),
            V3::new(0.0, -shape.half_height * size, 0.0),
            shape.radius * size,
        ),
        ShapeKind::Poly | ShapeKind::Triangle => {
            let p = &polys[shape.poly as usize];
            let start = p.v_start as usize;
            let count = p.v_count as usize;
            let corners = &geometry.verts[start..start + count];
            let middle = if size == 1.0 {
                V3::ZERO
            } else {
                let mut sum = V3::ZERO;
                for &c in corners {
                    sum += c;
                }
                sum / (count as f32)
            };
            Proxy::from_verts(corners, count, 0.0, size, middle * (1.0 - size))
        }
        ShapeKind::Heightfield => Proxy::point(V3::ZERO, 0.0),
    }
}

pub fn visit_heightfield_proxies(
    patch: &HeightfieldPatch,
    samples: &HeightSamples,
    bounds: Aabb,
    translation: V3,
    mut visit: impl FnMut(Proxy<'static>),
) {
    patch.visit(samples, bounds, translation, |a, b, c, _| {
        visit(Proxy::triangle(a, b, c));
    });
}

#[allow(clippy::too_many_arguments)]
pub fn heightfield_manifold(
    shape_a: &ShapeData,
    patch: &HeightfieldPatch,
    samples: &HeightSamples,
    polys: &[PolyData],
    geometry: GeometryRows<'_>,
    xf_a: Transform,
    xf_b: Transform,
    scratch: &mut Scratch,
) -> LocalManifold {
    let xf = xf_a.inv_mul(xf_b);
    let inverse = xf_b.inv_mul(xf_a);
    let hull: Option<&PolyData> = if shape_a.kind == ShapeKind::Poly {
        Some(&polys[shape_a.poly as usize])
    } else {
        None
    };
    let diagonal = V3::new(1.0 / patch.cell.x, 0.0, 1.0 / patch.cell.z);
    let (lo, hi, mut near, mut far) = if let Some(hull) = hull {
        scratch.load(hull, geometry);
        scratch.lanes_a.bounds(inverse, diagonal)
    } else {
        let half = if shape_a.kind == ShapeKind::Capsule {
            rotate(inverse.q, V3::new(0.0, shape_a.half_height, 0.0))
        } else {
            V3::ZERO
        };
        let a = inverse.p + half;
        let b = inverse.p - half;
        let lo = a.min(b);
        let hi = a.max(b);
        let near = a.dot(diagonal).min(b.dot(diagonal));
        let far = a.dot(diagonal).max(b.dot(diagonal));
        (lo, hi, near, far)
    };
    let margin = (shape_a.radius + SPECULATIVE_DISTANCE) * diagonal.len()
        + 1e-4 * (1.0 + near.abs().max(far.abs()));
    near -= margin;
    far += margin;
    let aabb = Aabb::new(lo, hi)
        .inflated(shape_a.radius)
        .inflated(SPECULATIVE_DISTANCE);
    let mut terrain = TerrainManifold::new();
    patch.visit(samples, aabb, V3::ZERO, |a, b, c, key| {
        let boundary = b.dot(diagonal);
        if if key & 1 == 0 {
            near > boundary
        } else {
            far < boundary
        } {
            return;
        }
        if shape_a.kind == ShapeKind::Sphere {
            let center = inverse.p;
            let nearest = center.clamp(a.min(b.min(c)), a.max(b.max(c)));
            let reach = shape_a.radius + terrain.deepest.min(SPECULATIVE_DISTANCE);
            if (nearest - center).len_sq() > reach * reach {
                return;
            }
        }
        let n = (b - a).cross(c - a).norm_or_zero();
        let front = F4::from_v3(n, n.dot(a));
        let m = if shape_a.kind == ShapeKind::Sphere {
            let proxy = Proxy::triangle(a, b, c);
            Collide::sphere_poly(shape_a.radius, &proxy, xf, 2, |f| {
                if f == 0 { front } else { -front }
            })
        } else {
            scratch.transform_triangle(a, b, c, front, xf);
            let tri = PolyData {
                v_start: 0,
                v_count: 3,
                plane_start: 0,
                f_count: 2,
                face_start: 0,
                e_start: 0,
                e_count: 3,
                flat: true,
                is_box: false,
                center_and_radius: F4::from_v3((a + b + c) / 3.0, 0.0),
            };
            match shape_a.kind {
                ShapeKind::Capsule => {
                    let h = V3::new(0.0, shape_a.half_height, 0.0);
                    Collide::segment_poly(
                        h,
                        -h,
                        shape_a.radius,
                        Collide::triangle_poly_view(tri.centroid()),
                        xf,
                        scratch,
                        true,
                    )
                }
                ShapeKind::Poly => {
                    let mut cache = SatCache::default();
                    let Some(hull) = hull else {
                        return;
                    };
                    Collide::polys(hull, &tri, geometry, xf, scratch, &mut cache, true)
                }
                _ => return,
            }
        };
        terrain.add(
            &m,
            key,
            shape_a.kind == ShapeKind::Sphere,
            &mut scratch.terrain_points,
        );
    });
    if terrain.count > 0 {
        Collide::reduce(
            &scratch.terrain_points[..terrain.count],
            terrain.best.normal,
            &mut terrain.best,
        );
    }
    terrain.best
}

fn shape_max_extent(
    shape: &ShapeData,
    local: Transform,
    polys: &[PolyData],
    geometry: GeometryRows<'_>,
) -> f32 {
    match shape.kind {
        ShapeKind::Sphere => shape.radius,
        ShapeKind::Capsule => {
            let a = local.apply(V3::new(0.0, shape.half_height, 0.0));
            let b = local.apply(V3::new(0.0, -shape.half_height, 0.0));
            (a - local.p).len().max((b - local.p).len()) + shape.radius
        }
        ShapeKind::Poly | ShapeKind::Triangle => {
            let p = &polys[shape.poly as usize];
            let start = p.v_start as usize;
            let count = p.v_count as usize;
            let mut far: f32 = 0.0;
            for &v in &geometry.verts[start..start + count] {
                far = far.max((local.apply(v) - local.p).len());
            }
            far
        }
        ShapeKind::Heightfield => 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn heightfield_toi_body(
    shape_a: &ShapeData,
    c0: V3,
    q0: Quat,
    c1: V3,
    q1: Quat,
    local_center: V3,
    shape_local: Transform,
    patch: &HeightfieldPatch,
    samples: &HeightSamples,
    polys: &[PolyData],
    geometry: GeometryRows<'_>,
    xf_b: Transform,
    t_max: f32,
) -> f32 {
    let target = LINEAR_SLOP;
    let tolerance = 0.25 * LINEAR_SLOP;
    let whole = shape_proxy(shape_a, polys, geometry, 1.0);
    let dq = q1 * q0.conjugate();
    let turn = quat_axis_angle(dq);
    let d_angle = turn.len();
    let d_center = (c1 - c0).len();
    let extent =
        (shape_local.p - local_center).len() + shape_max_extent(shape_a, shape_local, polys, geometry);
    let bound = d_center + d_angle * extent;
    if !(bound > 1e-9) {
        return 1.0;
    }
    let centered = shape_a.kind == ShapeKind::Sphere && shape_local.p == local_center;
    let advance = |pb: &Proxy<'_>, limit: f32| -> f32 {
        let mut t: f32 = 0.0;
        let mut size: f32 = 1.0;
        let mut pa = whole;
        let mut turning: f32 = 0.0;
        for _ in 0..30 {
            let q = Quat::slerp(q0, q1, t);
            let c = c0 + (c1 - c0) * t;
            let bxf = Transform::new(c - rotate(q, local_center), q);
            let xf = bxf.mul(shape_local);
            let out = p3_distance_default(&pa, pb, xf.inv_mul(xf_b));
            let d = if out.overlap { -1.0 } else { out.distance };
            if d <= target + tolerance {
                if t > 0.0 {
                    return t;
                }
                if size < 0.02 || centered {
                    return 1.0;
                }
                size *= 0.7;
                pa = shape_proxy(shape_a, polys, geometry, size);
                let axis = inv_rotate(q0, turn);
                turning = 0.0;
                for k in 0..pa.count() {
                    let arm = shape_local.apply(pa.vertex(k)) - local_center;
                    turning = turning.max(axis.cross(arm).len());
                }
                continue;
            }
            let approach = if size == 1.0 {
                bound
            } else {
                0.0f32.max((c1 - c0).dot(rotate(xf.q, out.normal))) + turning
            };
            t += (d - target) / approach;
            if t >= limit {
                return 1.0;
            }
        }
        t
    };
    let start = Transform::new(c0 - rotate(q0, local_center), q0).mul(shape_local);
    let aabb = whole
        .bounds(xf_b.inv_mul(start))
        .inflated(d_angle * extent + target + tolerance);
    let mut earliest = t_max;
    visit_heightfield_proxies(
        patch,
        samples,
        aabb,
        inv_rotate(xf_b.q, c1 - c0) * t_max,
        |triangle| {
            earliest = earliest.min(advance(&triangle, earliest));
        },
    );
    earliest
}

#[allow(clippy::too_many_arguments)]
pub fn heightfield_toi(
    shape_a: &ShapeData,
    patch: &HeightfieldPatch,
    samples: &HeightSamples,
    polys: &[PolyData],
    geometry: GeometryRows<'_>,
    xf_a0: Transform,
    xf_a1: Transform,
    xf_b: Transform,
    t_max: f32,
) -> f32 {
    heightfield_toi_body(
        shape_a,
        xf_a0.p,
        xf_a0.q,
        xf_a1.p,
        xf_a1.q,
        V3::ZERO,
        Transform::IDENTITY,
        patch,
        samples,
        polys,
        geometry,
        xf_b,
        t_max,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn heightfield_toi_sim(
    shape_a: &ShapeData,
    sim: &BodySim,
    patch: &HeightfieldPatch,
    samples: &HeightSamples,
    polys: &[PolyData],
    geometry: GeometryRows<'_>,
    xf_b: Transform,
    t_max: f32,
) -> f32 {
    heightfield_toi_body(
        shape_a,
        sim.c0,
        sim.q0,
        sim.c,
        sim.q,
        sim.local_center,
        shape_a.local,
        patch,
        samples,
        polys,
        geometry,
        xf_b,
        t_max,
    )
}
