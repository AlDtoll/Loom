use core::ops::Range;
use std::sync::{Mutex, OnceLock};

use crate::coloring::ContactColoring;
use crate::islands::BodyFlags;
use crate::joint_solver::{
    JointWorkspace, place_joints, place_joints_atomic, prepare_joints, solve_joints,
    solve_joints_atomic, store_joints, warm_start_joints, warm_start_joints_atomic,
};
use crate::math::{
    F4, M3, Quat, SWIFT_FLOAT_PI, V3, any_perpendicular, fused_mul_add_f4, fused_neg_mul_add_f4,
    integrate_quat, transpose4, world_inertia,
};
use crate::shapes::LANES;
use crate::softness::ContactSoftness;
use crate::workers::{
    AtomicBodyState, AtomicF4, StageRunner, StageSync, ThreadPool, default_max_workers,
};
use crate::world_types::{
    BodySim, BodyState, BodyType, Contact, ContactFlags, Joint, ManifoldPoint, VelocityStep,
    WorldDef,
};

pub struct BundleFlags;

impl BundleFlags {
    pub const RESTITUTION: u32 = 1;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointW {
    pub cr_ax: F4,
    pub cr_ay: F4,
    pub cr_az: F4,
    pub cr_bx: F4,
    pub cr_by: F4,
    pub cr_bz: F4,
    pub icr_ax: F4,
    pub icr_ay: F4,
    pub icr_az: F4,
    pub icr_bx: F4,
    pub icr_by: F4,
    pub icr_bz: F4,
    pub base: F4,
    pub n_imp: F4,
    pub n_mass: F4,
    pub rel_v: F4,
    pub max_n: F4,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bundle {
    pub a: [i32; 4],
    pub b: [i32; 4],
    pub contact: [i32; 4],
    pub write_a: u32,
    pub write_b: u32,
    pub flags: u32,
    pub point: i32,
    pub point_count: i32,
    pub nx: F4,
    pub ny: F4,
    pub nz: F4,
    pub t1x: F4,
    pub t1y: F4,
    pub t1z: F4,
    pub t2x: F4,
    pub t2y: F4,
    pub t2z: F4,
    pub friction: F4,
    pub restitution: F4,
    pub m_a: F4,
    pub m_b: F4,
    pub bias_rate: F4,
    pub mass_scale: F4,
    pub impulse_scale: F4,
    pub c1_ax: F4,
    pub c1_ay: F4,
    pub c1_az: F4,
    pub c1_bx: F4,
    pub c1_by: F4,
    pub c1_bz: F4,
    pub c2_ax: F4,
    pub c2_ay: F4,
    pub c2_az: F4,
    pub c2_bx: F4,
    pub c2_by: F4,
    pub c2_bz: F4,
    pub ic1_ax: F4,
    pub ic1_ay: F4,
    pub ic1_az: F4,
    pub ic1_bx: F4,
    pub ic1_by: F4,
    pub ic1_bz: F4,
    pub ic2_ax: F4,
    pub ic2_ay: F4,
    pub ic2_az: F4,
    pub ic2_bx: F4,
    pub ic2_by: F4,
    pub ic2_bz: F4,
    pub t1_mass: F4,
    pub t2_mass: F4,
    pub t1_imp: F4,
    pub t2_imp: F4,
    pub in_ax: F4,
    pub in_ay: F4,
    pub in_az: F4,
    pub in_bx: F4,
    pub in_by: F4,
    pub in_bz: F4,
    pub twist_mass: F4,
    pub twist_imp: F4,
    pub twist_r: F4,
}

impl Default for Bundle {
    #[inline(always)]
    fn default() -> Self {
        Self {
            a: [0; 4],
            b: [0; 4],
            contact: [-1; 4],
            write_a: 0,
            write_b: 0,
            flags: 0,
            point: 0,
            point_count: 0,
            nx: F4::ZERO,
            ny: F4::ZERO,
            nz: F4::ZERO,
            t1x: F4::ZERO,
            t1y: F4::ZERO,
            t1z: F4::ZERO,
            t2x: F4::ZERO,
            t2y: F4::ZERO,
            t2z: F4::ZERO,
            friction: F4::ZERO,
            restitution: F4::ZERO,
            m_a: F4::ZERO,
            m_b: F4::ZERO,
            bias_rate: F4::ZERO,
            mass_scale: F4::ZERO,
            impulse_scale: F4::ZERO,
            c1_ax: F4::ZERO,
            c1_ay: F4::ZERO,
            c1_az: F4::ZERO,
            c1_bx: F4::ZERO,
            c1_by: F4::ZERO,
            c1_bz: F4::ZERO,
            c2_ax: F4::ZERO,
            c2_ay: F4::ZERO,
            c2_az: F4::ZERO,
            c2_bx: F4::ZERO,
            c2_by: F4::ZERO,
            c2_bz: F4::ZERO,
            ic1_ax: F4::ZERO,
            ic1_ay: F4::ZERO,
            ic1_az: F4::ZERO,
            ic1_bx: F4::ZERO,
            ic1_by: F4::ZERO,
            ic1_bz: F4::ZERO,
            ic2_ax: F4::ZERO,
            ic2_ay: F4::ZERO,
            ic2_az: F4::ZERO,
            ic2_bx: F4::ZERO,
            ic2_by: F4::ZERO,
            ic2_bz: F4::ZERO,
            t1_mass: F4::ZERO,
            t2_mass: F4::ZERO,
            t1_imp: F4::ZERO,
            t2_imp: F4::ZERO,
            in_ax: F4::ZERO,
            in_ay: F4::ZERO,
            in_az: F4::ZERO,
            in_bx: F4::ZERO,
            in_by: F4::ZERO,
            in_bz: F4::ZERO,
            twist_mass: F4::ZERO,
            twist_imp: F4::ZERO,
            twist_r: F4::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VelW {
    pub vx: F4,
    pub vy: F4,
    pub vz: F4,
    pub flags: F4,
    pub wx: F4,
    pub wy: F4,
    pub wz: F4,
    pub pad: F4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RotW {
    pub dpx: F4,
    pub dpy: F4,
    pub dpz: F4,
    pub tx: F4,
    pub ty: F4,
    pub tz: F4,
}

#[inline(always)]
pub fn gather_velocities(st: &[BodyState], i: [i32; 4]) -> VelW {
    let s0 = &st[i[0] as usize];
    let s1 = &st[i[1] as usize];
    let s2 = &st[i[2] as usize];
    let s3 = &st[i[3] as usize];
    let (vx, vy, vz, flags) = transpose4(s0.v4, s1.v4, s2.v4, s3.v4);
    let (wx, wy, wz, pad) = transpose4(s0.w4, s1.w4, s2.w4, s3.w4);
    VelW {
        vx,
        vy,
        vz,
        flags,
        wx,
        wy,
        wz,
        pad,
    }
}

#[inline(always)]
pub fn gather_velocities_atomic(st: &[AtomicBodyState], i: [i32; 4]) -> VelW {
    let s0 = &st[i[0] as usize];
    let s1 = &st[i[1] as usize];
    let s2 = &st[i[2] as usize];
    let s3 = &st[i[3] as usize];
    let (vx, vy, vz, flags) = transpose4(s0.v4.load(), s1.v4.load(), s2.v4.load(), s3.v4.load());
    let (wx, wy, wz, pad) = transpose4(s0.w4.load(), s1.w4.load(), s2.w4.load(), s3.w4.load());
    VelW {
        vx,
        vy,
        vz,
        flags,
        wx,
        wy,
        wz,
        pad,
    }
}

#[inline(always)]
pub fn gather_deltas(st: &[BodyState], i: [i32; 4]) -> RotW {
    let s0 = &st[i[0] as usize];
    let s1 = &st[i[1] as usize];
    let s2 = &st[i[2] as usize];
    let s3 = &st[i[3] as usize];
    let (dpx, dpy, dpz, _) = transpose4(s0.dp4, s1.dp4, s2.dp4, s3.dp4);
    let (qx, qy, qz, _) = transpose4(s0.dq, s1.dq, s2.dq, s3.dq);
    let two = F4::splat(2.0);
    RotW {
        dpx,
        dpy,
        dpz,
        tx: two * qx,
        ty: two * qy,
        tz: two * qz,
    }
}

#[inline(always)]
pub fn gather_deltas_atomic(st: &[AtomicBodyState], i: [i32; 4]) -> RotW {
    let s0 = &st[i[0] as usize];
    let s1 = &st[i[1] as usize];
    let s2 = &st[i[2] as usize];
    let s3 = &st[i[3] as usize];
    let (dpx, dpy, dpz, _) = transpose4(
        s0.dp4.load(),
        s1.dp4.load(),
        s2.dp4.load(),
        s3.dp4.load(),
    );
    let (qx, qy, qz, _) = transpose4(s0.dq.load(), s1.dq.load(), s2.dq.load(), s3.dq.load());
    let two = F4::splat(2.0);
    RotW {
        dpx,
        dpy,
        dpz,
        tx: two * qx,
        ty: two * qy,
        tz: two * qz,
    }
}

#[cold]
#[inline(never)]
fn scatter_velocities_partial(st: &mut [BodyState], i: [i32; 4], mask: u32, v: &VelW) {
    let (r0, r1, r2, r3) = transpose4(v.vx, v.vy, v.vz, v.flags);
    let (s0, s1, s2, s3) = transpose4(v.wx, v.wy, v.wz, v.pad);
    if (mask & 1) != 0 {
        let s = &mut st[i[0] as usize];
        s.v4 = r0;
        s.w4 = s0;
    }
    if (mask & 2) != 0 {
        let s = &mut st[i[1] as usize];
        s.v4 = r1;
        s.w4 = s1;
    }
    if (mask & 4) != 0 {
        let s = &mut st[i[2] as usize];
        s.v4 = r2;
        s.w4 = s2;
    }
    if (mask & 8) != 0 {
        let s = &mut st[i[3] as usize];
        s.v4 = r3;
        s.w4 = s3;
    }
}

#[inline(always)]
pub fn scatter_velocities(st: &mut [BodyState], i: [i32; 4], mask: u32, v: VelW) {
    if mask == 0 {
        return;
    }
    if mask == 15 {
        let (r0, r1, r2, r3) = transpose4(v.vx, v.vy, v.vz, v.flags);
        let (s0, s1, s2, s3) = transpose4(v.wx, v.wy, v.wz, v.pad);
        let s = &mut st[i[0] as usize];
        s.v4 = r0;
        s.w4 = s0;
        let s = &mut st[i[1] as usize];
        s.v4 = r1;
        s.w4 = s1;
        let s = &mut st[i[2] as usize];
        s.v4 = r2;
        s.w4 = s2;
        let s = &mut st[i[3] as usize];
        s.v4 = r3;
        s.w4 = s3;
    } else {
        scatter_velocities_partial(st, i, mask, &v);
    }
}

#[cold]
#[inline(never)]
fn scatter_velocities_atomic_partial(st: &[AtomicBodyState], i: [i32; 4], mask: u32, v: &VelW) {
    let (r0, r1, r2, r3) = transpose4(v.vx, v.vy, v.vz, v.flags);
    let (s0, s1, s2, s3) = transpose4(v.wx, v.wy, v.wz, v.pad);
    if (mask & 1) != 0 {
        let s = &st[i[0] as usize];
        s.v4.store(r0);
        s.w4.store(s0);
    }
    if (mask & 2) != 0 {
        let s = &st[i[1] as usize];
        s.v4.store(r1);
        s.w4.store(s1);
    }
    if (mask & 4) != 0 {
        let s = &st[i[2] as usize];
        s.v4.store(r2);
        s.w4.store(s2);
    }
    if (mask & 8) != 0 {
        let s = &st[i[3] as usize];
        s.v4.store(r3);
        s.w4.store(s3);
    }
}

#[inline(always)]
pub fn scatter_velocities_atomic(st: &[AtomicBodyState], i: [i32; 4], mask: u32, v: VelW) {
    if mask == 0 {
        return;
    }
    if mask == 15 {
        let (r0, r1, r2, r3) = transpose4(v.vx, v.vy, v.vz, v.flags);
        let (s0, s1, s2, s3) = transpose4(v.wx, v.wy, v.wz, v.pad);
        let s = &st[i[0] as usize];
        s.v4.store(r0);
        s.w4.store(s0);
        let s = &st[i[1] as usize];
        s.v4.store(r1);
        s.w4.store(s1);
        let s = &st[i[2] as usize];
        s.v4.store(r2);
        s.w4.store(s2);
        let s = &st[i[3] as usize];
        s.v4.store(r3);
        s.w4.store(s3);
    } else {
        scatter_velocities_atomic_partial(st, i, mask, &v);
    }
}

#[inline(always)]
fn vmax(a: F4, b: F4) -> F4 {
    a.max(b)
}

#[inline(always)]
fn vmin(a: F4, b: F4) -> F4 {
    a.min(b)
}

#[inline(always)]
fn vstep(edge: F4, x: F4) -> F4 {
    F4::step(edge, x)
}

#[inline(always)]
fn mad(a: F4, b: F4, c: F4) -> F4 {
    fused_mul_add_f4(a, b, c)
}

#[inline(always)]
fn nmad(a: F4, b: F4, c: F4) -> F4 {
    fused_neg_mul_add_f4(a, b, c)
}

#[inline(always)]
fn dot3w(ax: F4, ay: F4, az: F4, bx: F4, by: F4, bz: F4) -> F4 {
    mad(ax, bx, mad(ay, by, az * bz))
}

#[inline(always)]
fn apply_linear(a: &mut VelW, b: &mut VelW, m_a: F4, m_b: F4, px: F4, py: F4, pz: F4) {
    a.vx = nmad(m_a, px, a.vx);
    a.vy = nmad(m_a, py, a.vy);
    a.vz = nmad(m_a, pz, a.vz);
    b.vx = mad(m_b, px, b.vx);
    b.vy = mad(m_b, py, b.vy);
    b.vz = mad(m_b, pz, b.vz);
}

#[inline(never)]
fn warm_start_bundles(st: &mut [BodyState], bundles: &[Bundle], points: &[PointW], range: Range<usize>) {
    for c in &bundles[range] {
        let mut a = gather_velocities(st, c.a);
        let mut b = gather_velocities(st, c.b);
        let nx = c.nx;
        let ny = c.ny;
        let nz = c.nz;
        let m_a = c.m_a;
        let m_b = c.m_b;
        let first = c.point as usize;
        let count = c.point_count as usize;
        let mut total = F4::ZERO;
        for p in &points[first..first + count] {
            let imp = p.n_imp;
            total += imp;
            a.wx = nmad(imp, p.icr_ax, a.wx);
            a.wy = nmad(imp, p.icr_ay, a.wy);
            a.wz = nmad(imp, p.icr_az, a.wz);
            b.wx = mad(imp, p.icr_bx, b.wx);
            b.wy = mad(imp, p.icr_by, b.wy);
            b.wz = mad(imp, p.icr_bz, b.wz);
        }
        let i1 = c.t1_imp;
        let i2 = c.t2_imp;
        let px = mad(total, nx, mad(i1, c.t1x, i2 * c.t2x));
        let py = mad(total, ny, mad(i1, c.t1y, i2 * c.t2y));
        let pz = mad(total, nz, mad(i1, c.t1z, i2 * c.t2z));
        apply_linear(&mut a, &mut b, m_a, m_b, px, py, pz);
        let tw = c.twist_imp;
        a.wx = nmad(i1, c.ic1_ax, nmad(i2, c.ic2_ax, nmad(tw, c.in_ax, a.wx)));
        a.wy = nmad(i1, c.ic1_ay, nmad(i2, c.ic2_ay, nmad(tw, c.in_ay, a.wy)));
        a.wz = nmad(i1, c.ic1_az, nmad(i2, c.ic2_az, nmad(tw, c.in_az, a.wz)));
        b.wx = mad(i1, c.ic1_bx, mad(i2, c.ic2_bx, mad(tw, c.in_bx, b.wx)));
        b.wy = mad(i1, c.ic1_by, mad(i2, c.ic2_by, mad(tw, c.in_by, b.wy)));
        b.wz = mad(i1, c.ic1_bz, mad(i2, c.ic2_bz, mad(tw, c.in_bz, b.wz)));
        scatter_velocities(st, c.a, c.write_a, a);
        scatter_velocities(st, c.b, c.write_b, b);
    }
}

#[inline(never)]
fn solve_bundles<const USE_BIAS: bool>(
    st: &mut [BodyState],
    bundles: &mut [Bundle],
    points: &mut [PointW],
    range: Range<usize>,
    inv_h: f32,
    max_bias: f32,
) {
    let zero = F4::ZERO;
    let one = F4::ONE;
    let neg_max_bias = F4::splat(-max_bias);
    let inv_h_w = F4::splat(inv_h);
    let eps = F4::splat(1e-30);
    for c in &mut bundles[range] {
        let mut a = gather_velocities(st, c.a);
        let mut b = gather_velocities(st, c.b);
        let nx = c.nx;
        let ny = c.ny;
        let nz = c.nz;
        let m_a = c.m_a;
        let m_b = c.m_b;
        let mut dpn = zero;
        let mut d_a = RotW::default();
        let mut d_b = RotW::default();
        if USE_BIAS {
            d_a = gather_deltas(st, c.a);
            d_b = gather_deltas(st, c.b);
            dpn = dot3w(
                d_b.dpx - d_a.dpx,
                d_b.dpy - d_a.dpy,
                d_b.dpz - d_a.dpz,
                nx,
                ny,
                nz,
            );
        }
        let bias_rate = c.bias_rate;
        let mass_scale = c.mass_scale;
        let impulse_scale = c.impulse_scale;
        let first = c.point as usize;
        let count = c.point_count as usize;
        let mut total = zero;
        for p in &mut points[first..first + count] {
            let vn = dot3w(b.vx - a.vx, b.vy - a.vy, b.vz - a.vz, nx, ny, nz)
                + dot3w(b.wx, b.wy, b.wz, p.cr_bx, p.cr_by, p.cr_bz)
                - dot3w(a.wx, a.wy, a.wz, p.cr_ax, p.cr_ay, p.cr_az);
            let old = p.n_imp;
            let impulse = if USE_BIAS {
                let s = dpn
                    + dot3w(d_b.tx, d_b.ty, d_b.tz, p.cr_bx, p.cr_by, p.cr_bz)
                    - dot3w(d_a.tx, d_a.ty, d_a.tz, p.cr_ax, p.cr_ay, p.cr_az)
                    + p.base;
                let soft = vstep(s, zero);
                let hard = one - soft;
                let bias = soft * vmax(bias_rate * s, neg_max_bias) + hard * (s * inv_h_w);
                let ms = mad(soft, mass_scale, hard);
                let isc = soft * impulse_scale;
                nmad(p.n_mass * ms, vn + bias, -(isc * old))
            } else {
                nmad(p.n_mass, vn, zero)
            };
            let new_impulse = vmax(old + impulse, zero);
            let applied = new_impulse - old;
            p.n_imp = new_impulse;
            p.max_n = vmax(p.max_n, applied);
            total += new_impulse;
            apply_linear(
                &mut a,
                &mut b,
                m_a,
                m_b,
                applied * nx,
                applied * ny,
                applied * nz,
            );
            a.wx = nmad(applied, p.icr_ax, a.wx);
            a.wy = nmad(applied, p.icr_ay, a.wy);
            a.wz = nmad(applied, p.icr_az, a.wz);
            b.wx = mad(applied, p.icr_bx, b.wx);
            b.wy = mad(applied, p.icr_by, b.wy);
            b.wz = mad(applied, p.icr_bz, b.wz);
        }
        let max_f = c.friction * total;
        let dvx = b.vx - a.vx;
        let dvy = b.vy - a.vy;
        let dvz = b.vz - a.vz;
        let v1 = dot3w(dvx, dvy, dvz, c.t1x, c.t1y, c.t1z)
            + dot3w(b.wx, b.wy, b.wz, c.c1_bx, c.c1_by, c.c1_bz)
            - dot3w(a.wx, a.wy, a.wz, c.c1_ax, c.c1_ay, c.c1_az);
        let v2 = dot3w(dvx, dvy, dvz, c.t2x, c.t2y, c.t2z)
            + dot3w(b.wx, b.wy, b.wz, c.c2_bx, c.c2_by, c.c2_bz)
            - dot3w(a.wx, a.wy, a.wz, c.c2_ax, c.c2_ay, c.c2_az);
        let o1 = c.t1_imp;
        let o2 = c.t2_imp;
        let mut n1 = nmad(c.t1_mass, v1, o1);
        let mut n2 = nmad(c.t2_mass, v2, o2);
        let mag2 = mad(n1, n1, n2 * n2);
        let limit2 = max_f * max_f;
        let over = vstep(limit2, mag2);
        let scale = over * (max_f * (one / (mag2 + eps)).sqrt()) + (one - over);
        n1 *= scale;
        n2 *= scale;
        c.t1_imp = n1;
        c.t2_imp = n2;
        let a1 = n1 - o1;
        let a2 = n2 - o2;
        apply_linear(
            &mut a,
            &mut b,
            m_a,
            m_b,
            mad(a1, c.t1x, a2 * c.t2x),
            mad(a1, c.t1y, a2 * c.t2y),
            mad(a1, c.t1z, a2 * c.t2z),
        );
        a.wx = nmad(a1, c.ic1_ax, nmad(a2, c.ic2_ax, a.wx));
        a.wy = nmad(a1, c.ic1_ay, nmad(a2, c.ic2_ay, a.wy));
        a.wz = nmad(a1, c.ic1_az, nmad(a2, c.ic2_az, a.wz));
        b.wx = mad(a1, c.ic1_bx, mad(a2, c.ic2_bx, b.wx));
        b.wy = mad(a1, c.ic1_by, mad(a2, c.ic2_by, b.wy));
        b.wz = mad(a1, c.ic1_bz, mad(a2, c.ic2_bz, b.wz));
        let vt = dot3w(b.wx - a.wx, b.wy - a.wy, b.wz - a.wz, nx, ny, nz);
        let max_t = max_f * c.twist_r;
        let ot = c.twist_imp;
        let nt = vmin(vmax(nmad(c.twist_mass, vt, ot), -max_t), max_t);
        c.twist_imp = nt;
        let at = nt - ot;
        a.wx = nmad(at, c.in_ax, a.wx);
        a.wy = nmad(at, c.in_ay, a.wy);
        a.wz = nmad(at, c.in_az, a.wz);
        b.wx = mad(at, c.in_bx, b.wx);
        b.wy = mad(at, c.in_by, b.wy);
        b.wz = mad(at, c.in_bz, b.wz);
        scatter_velocities(st, c.a, c.write_a, a);
        scatter_velocities(st, c.b, c.write_b, b);
    }
}

#[inline(never)]
fn restitution_bundles(
    st: &mut [BodyState],
    bundles: &[Bundle],
    points: &mut [PointW],
    range: Range<usize>,
    threshold: f32,
) {
    let zero = F4::ZERO;
    let one = F4::ONE;
    let neg_threshold = F4::splat(-threshold);
    for c in &bundles[range] {
        if (c.flags & BundleFlags::RESTITUTION) == 0 {
            continue;
        }
        let mut a = gather_velocities(st, c.a);
        let mut b = gather_velocities(st, c.b);
        let nx = c.nx;
        let ny = c.ny;
        let nz = c.nz;
        let m_a = c.m_a;
        let m_b = c.m_b;
        let e = c.restitution;
        let has_e = one - vstep(e, zero);
        let first = c.point as usize;
        let count = c.point_count as usize;
        for p in &mut points[first..first + count] {
            let active = has_e * vstep(p.rel_v, neg_threshold) * (one - vstep(p.max_n, zero));
            let vn = dot3w(b.vx - a.vx, b.vy - a.vy, b.vz - a.vz, nx, ny, nz)
                + dot3w(b.wx, b.wy, b.wz, p.cr_bx, p.cr_by, p.cr_bz)
                - dot3w(a.wx, a.wy, a.wz, p.cr_ax, p.cr_ay, p.cr_az);
            let impulse = -p.n_mass * mad(e, p.rel_v, vn);
            let old = p.n_imp;
            let candidate = vmax(old + impulse, zero);
            let new_impulse = active * candidate + (one - active) * old;
            let applied = new_impulse - old;
            p.n_imp = new_impulse;
            p.max_n = vmax(p.max_n, applied);
            apply_linear(
                &mut a,
                &mut b,
                m_a,
                m_b,
                applied * nx,
                applied * ny,
                applied * nz,
            );
            a.wx = nmad(applied, p.icr_ax, a.wx);
            a.wy = nmad(applied, p.icr_ay, a.wy);
            a.wz = nmad(applied, p.icr_az, a.wz);
            b.wx = mad(applied, p.icr_bx, b.wx);
            b.wy = mad(applied, p.icr_by, b.wy);
            b.wz = mad(applied, p.icr_bz, b.wz);
        }
        scatter_velocities(st, c.a, c.write_a, a);
        scatter_velocities(st, c.b, c.write_b, b);
    }
}

#[inline(always)]
fn warm_start_bundle_atomic(job: &SolveJob, k: usize) {
    let st = &job.atomic_states;
    let c = &job.bundles[k];
    let mut a = gather_velocities_atomic(st, c.a);
    let mut b = gather_velocities_atomic(st, c.b);
    let nx = c.nx;
    let ny = c.ny;
    let nz = c.nz;
    let m_a = c.m_a;
    let m_b = c.m_b;
    let first = c.point as usize;
    let mut total = F4::ZERO;
    for i in 0..(c.point_count as usize) {
        let p = &job.bundle_points[first + i];
        let imp = job.atomic_point_nimp[first + i].load();
        total += imp;
        a.wx = nmad(imp, p.icr_ax, a.wx);
        a.wy = nmad(imp, p.icr_ay, a.wy);
        a.wz = nmad(imp, p.icr_az, a.wz);
        b.wx = mad(imp, p.icr_bx, b.wx);
        b.wy = mad(imp, p.icr_by, b.wy);
        b.wz = mad(imp, p.icr_bz, b.wz);
    }
    let i1 = job.atomic_bundle_t1imp[k].load();
    let i2 = job.atomic_bundle_t2imp[k].load();
    let px = mad(total, nx, mad(i1, c.t1x, i2 * c.t2x));
    let py = mad(total, ny, mad(i1, c.t1y, i2 * c.t2y));
    let pz = mad(total, nz, mad(i1, c.t1z, i2 * c.t2z));
    apply_linear(&mut a, &mut b, m_a, m_b, px, py, pz);
    let tw = job.atomic_bundle_twistimp[k].load();
    a.wx = nmad(i1, c.ic1_ax, nmad(i2, c.ic2_ax, nmad(tw, c.in_ax, a.wx)));
    a.wy = nmad(i1, c.ic1_ay, nmad(i2, c.ic2_ay, nmad(tw, c.in_ay, a.wy)));
    a.wz = nmad(i1, c.ic1_az, nmad(i2, c.ic2_az, nmad(tw, c.in_az, a.wz)));
    b.wx = mad(i1, c.ic1_bx, mad(i2, c.ic2_bx, mad(tw, c.in_bx, b.wx)));
    b.wy = mad(i1, c.ic1_by, mad(i2, c.ic2_by, mad(tw, c.in_by, b.wy)));
    b.wz = mad(i1, c.ic1_bz, mad(i2, c.ic2_bz, mad(tw, c.in_bz, b.wz)));
    scatter_velocities_atomic(st, c.a, c.write_a, a);
    scatter_velocities_atomic(st, c.b, c.write_b, b);
}

#[inline(never)]
fn solve_bundle_atomic<const USE_BIAS: bool>(job: &SolveJob, k: usize) {
    let st = &job.atomic_states;
    let c = &job.bundles[k];
    let mut a = gather_velocities_atomic(st, c.a);
    let mut b = gather_velocities_atomic(st, c.b);
    let nx = c.nx;
    let ny = c.ny;
    let nz = c.nz;
    let m_a = c.m_a;
    let m_b = c.m_b;
    let zero = F4::ZERO;
    let one = F4::ONE;
    let mut dpn = zero;
    let mut d_a = RotW::default();
    let mut d_b = RotW::default();
    if USE_BIAS {
        d_a = gather_deltas_atomic(st, c.a);
        d_b = gather_deltas_atomic(st, c.b);
        dpn = dot3w(
            d_b.dpx - d_a.dpx,
            d_b.dpy - d_a.dpy,
            d_b.dpz - d_a.dpz,
            nx,
            ny,
            nz,
        );
    }
    let bias_rate = c.bias_rate;
    let mass_scale = c.mass_scale;
    let impulse_scale = c.impulse_scale;
    let neg_max_bias = F4::splat(-job.max_bias);
    let inv_h_w = F4::splat(job.inv_h);
    let first = c.point as usize;
    let count = c.point_count as usize;
    let mut total = zero;
    let pts = &job.bundle_points[first..first + count];
    let nimps = &job.atomic_point_nimp[first..first + count];
    let maxns = &job.atomic_point_maxn[first..first + count];
    for ((p, nimp_slot), maxn_slot) in pts.iter().zip(nimps.iter()).zip(maxns.iter()) {
        let vn = dot3w(b.vx - a.vx, b.vy - a.vy, b.vz - a.vz, nx, ny, nz)
            + dot3w(b.wx, b.wy, b.wz, p.cr_bx, p.cr_by, p.cr_bz)
            - dot3w(a.wx, a.wy, a.wz, p.cr_ax, p.cr_ay, p.cr_az);
        let old = nimp_slot.load();
        let impulse = if USE_BIAS {
            let s = dpn
                + dot3w(d_b.tx, d_b.ty, d_b.tz, p.cr_bx, p.cr_by, p.cr_bz)
                - dot3w(d_a.tx, d_a.ty, d_a.tz, p.cr_ax, p.cr_ay, p.cr_az)
                + p.base;
            let soft = vstep(s, zero);
            let hard = one - soft;
            let bias = soft * vmax(bias_rate * s, neg_max_bias) + hard * (s * inv_h_w);
            let ms = mad(soft, mass_scale, hard);
            let isc = soft * impulse_scale;
            nmad(p.n_mass * ms, vn + bias, -(isc * old))
        } else {
            nmad(p.n_mass, vn, zero)
        };
        let new_impulse = vmax(old + impulse, zero);
        let applied = new_impulse - old;
        nimp_slot.store(new_impulse);
        let prev_max_n = maxn_slot.load();
        maxn_slot.store(vmax(prev_max_n, applied));
        total += new_impulse;
        apply_linear(
            &mut a,
            &mut b,
            m_a,
            m_b,
            applied * nx,
            applied * ny,
            applied * nz,
        );
        a.wx = nmad(applied, p.icr_ax, a.wx);
        a.wy = nmad(applied, p.icr_ay, a.wy);
        a.wz = nmad(applied, p.icr_az, a.wz);
        b.wx = mad(applied, p.icr_bx, b.wx);
        b.wy = mad(applied, p.icr_by, b.wy);
        b.wz = mad(applied, p.icr_bz, b.wz);
    }
    let max_f = c.friction * total;
    let dvx = b.vx - a.vx;
    let dvy = b.vy - a.vy;
    let dvz = b.vz - a.vz;
    let v1 = dot3w(dvx, dvy, dvz, c.t1x, c.t1y, c.t1z)
        + dot3w(b.wx, b.wy, b.wz, c.c1_bx, c.c1_by, c.c1_bz)
        - dot3w(a.wx, a.wy, a.wz, c.c1_ax, c.c1_ay, c.c1_az);
    let v2 = dot3w(dvx, dvy, dvz, c.t2x, c.t2y, c.t2z)
        + dot3w(b.wx, b.wy, b.wz, c.c2_bx, c.c2_by, c.c2_bz)
        - dot3w(a.wx, a.wy, a.wz, c.c2_ax, c.c2_ay, c.c2_az);
    let o1 = job.atomic_bundle_t1imp[k].load();
    let o2 = job.atomic_bundle_t2imp[k].load();
    let mut n1 = nmad(c.t1_mass, v1, o1);
    let mut n2 = nmad(c.t2_mass, v2, o2);
    let mag2 = mad(n1, n1, n2 * n2);
    let limit2 = max_f * max_f;
    let over = vstep(limit2, mag2);
    let scale = over * (max_f * (one / (mag2 + F4::splat(1e-30))).sqrt()) + (one - over);
    n1 *= scale;
    n2 *= scale;
    job.atomic_bundle_t1imp[k].store(n1);
    job.atomic_bundle_t2imp[k].store(n2);
    let a1 = n1 - o1;
    let a2 = n2 - o2;
    apply_linear(
        &mut a,
        &mut b,
        m_a,
        m_b,
        mad(a1, c.t1x, a2 * c.t2x),
        mad(a1, c.t1y, a2 * c.t2y),
        mad(a1, c.t1z, a2 * c.t2z),
    );
    a.wx = nmad(a1, c.ic1_ax, nmad(a2, c.ic2_ax, a.wx));
    a.wy = nmad(a1, c.ic1_ay, nmad(a2, c.ic2_ay, a.wy));
    a.wz = nmad(a1, c.ic1_az, nmad(a2, c.ic2_az, a.wz));
    b.wx = mad(a1, c.ic1_bx, mad(a2, c.ic2_bx, b.wx));
    b.wy = mad(a1, c.ic1_by, mad(a2, c.ic2_by, b.wy));
    b.wz = mad(a1, c.ic1_bz, mad(a2, c.ic2_bz, b.wz));
    let vt = dot3w(b.wx - a.wx, b.wy - a.wy, b.wz - a.wz, nx, ny, nz);
    let max_t = max_f * c.twist_r;
    let ot = job.atomic_bundle_twistimp[k].load();
    let nt = vmin(vmax(nmad(c.twist_mass, vt, ot), -max_t), max_t);
    job.atomic_bundle_twistimp[k].store(nt);
    let at = nt - ot;
    a.wx = nmad(at, c.in_ax, a.wx);
    a.wy = nmad(at, c.in_ay, a.wy);
    a.wz = nmad(at, c.in_az, a.wz);
    b.wx = mad(at, c.in_bx, b.wx);
    b.wy = mad(at, c.in_by, b.wy);
    b.wz = mad(at, c.in_bz, b.wz);
    scatter_velocities_atomic(st, c.a, c.write_a, a);
    scatter_velocities_atomic(st, c.b, c.write_b, b);
}

#[inline(always)]
fn restitution_bundle_atomic(job: &SolveJob, k: usize) {
    let c = &job.bundles[k];
    if (c.flags & BundleFlags::RESTITUTION) == 0 {
        return;
    }
    let st = &job.atomic_states;
    let mut a = gather_velocities_atomic(st, c.a);
    let mut b = gather_velocities_atomic(st, c.b);
    let nx = c.nx;
    let ny = c.ny;
    let nz = c.nz;
    let m_a = c.m_a;
    let m_b = c.m_b;
    let e = c.restitution;
    let zero = F4::ZERO;
    let one = F4::ONE;
    let has_e = one - vstep(e, zero);
    let neg_threshold = F4::splat(-job.threshold);
    let first = c.point as usize;
    for i in 0..(c.point_count as usize) {
        let p = &job.bundle_points[first + i];
        let max_n = job.atomic_point_maxn[first + i].load();
        let active = has_e * vstep(p.rel_v, neg_threshold) * (one - vstep(max_n, zero));
        let vn = dot3w(b.vx - a.vx, b.vy - a.vy, b.vz - a.vz, nx, ny, nz)
            + dot3w(b.wx, b.wy, b.wz, p.cr_bx, p.cr_by, p.cr_bz)
            - dot3w(a.wx, a.wy, a.wz, p.cr_ax, p.cr_ay, p.cr_az);
        let impulse = -p.n_mass * mad(e, p.rel_v, vn);
        let old = job.atomic_point_nimp[first + i].load();
        let candidate = vmax(old + impulse, zero);
        let new_impulse = active * candidate + (one - active) * old;
        let applied = new_impulse - old;
        job.atomic_point_nimp[first + i].store(new_impulse);
        job.atomic_point_maxn[first + i].store(vmax(max_n, applied));
        apply_linear(
            &mut a,
            &mut b,
            m_a,
            m_b,
            applied * nx,
            applied * ny,
            applied * nz,
        );
        a.wx = nmad(applied, p.icr_ax, a.wx);
        a.wy = nmad(applied, p.icr_ay, a.wy);
        a.wz = nmad(applied, p.icr_az, a.wz);
        b.wx = mad(applied, p.icr_bx, b.wx);
        b.wy = mad(applied, p.icr_by, b.wy);
        b.wz = mad(applied, p.icr_bz, b.wz);
    }
    scatter_velocities_atomic(st, c.a, c.write_a, a);
    scatter_velocities_atomic(st, c.b, c.write_b, b);
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn prepare_point(
    row: &mut PointW,
    j: usize,
    mp: ManifoldPoint,
    n: V3,
    m_a: f32,
    m_b: f32,
    i_a: M3,
    i_b: M3,
    rel_v: f32,
) {
    let r_a = mp.anchor_a;
    let r_b = mp.anchor_b;
    let cr_a = r_a.cross(n);
    let cr_b = r_b.cross(n);
    let icr_a = if m_a > 0.0 { i_a * cr_a } else { V3::ZERO };
    let icr_b = if m_b > 0.0 { i_b * cr_b } else { V3::ZERO };
    row.cr_ax.0[j] = cr_a.x;
    row.cr_ay.0[j] = cr_a.y;
    row.cr_az.0[j] = cr_a.z;
    row.cr_bx.0[j] = cr_b.x;
    row.cr_by.0[j] = cr_b.y;
    row.cr_bz.0[j] = cr_b.z;
    row.icr_ax.0[j] = icr_a.x;
    row.icr_ay.0[j] = icr_a.y;
    row.icr_az.0[j] = icr_a.z;
    row.icr_bx.0[j] = icr_b.x;
    row.icr_by.0[j] = icr_b.y;
    row.icr_bz.0[j] = icr_b.z;
    row.base.0[j] = mp.separation;
    row.n_imp.0[j] = mp.normal_impulse;
    let k_n = m_a + m_b + cr_a.dot(icr_a) + cr_b.dot(icr_b);
    row.n_mass.0[j] = if k_n > 0.0 { 1.0 / k_n } else { 0.0 };
    row.rel_v.0[j] = rel_v;
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn prepare_lane(
    bundle: &mut Bundle,
    j: usize,
    c: &Contact,
    v_a: V3,
    w_a: V3,
    v_b: V3,
    w_b: V3,
    m_a: f32,
    m_b: f32,
    i_a: M3,
    i_b: M3,
    soft: ContactSoftness,
    static_soft: ContactSoftness,
    point_slice: &mut [PointW],
) {
    bundle.m_a.0[j] = m_a;
    bundle.m_b.0[j] = m_b;
    let s = if m_a == 0.0 || m_b == 0.0 {
        static_soft
    } else {
        soft
    };
    bundle.bias_rate.0[j] = s.bias_rate;
    bundle.mass_scale.0[j] = s.mass_scale;
    bundle.impulse_scale.0[j] = s.impulse_scale;
    let man = &c.manifold;
    let n = man.normal;
    bundle.nx.0[j] = n.x;
    bundle.ny.0[j] = n.y;
    bundle.nz.0[j] = n.z;
    bundle.friction.0[j] = c.friction;
    let e = c.restitution;
    if e > 0.0 {
        bundle.restitution.0[j] = e;
    }
    let mut center_a = V3::ZERO;
    let mut center_b = V3::ZERO;
    let pc = man.count as usize;
    let mpts = &man.points[..pc];
    for (mp, row) in mpts.iter().zip(point_slice.iter_mut()) {
        let r_a = mp.anchor_a;
        let r_b = mp.anchor_b;
        center_a += r_a;
        center_b += r_b;
        let rel_v = if e > 0.0 {
            n.dot(v_b + w_b.cross(r_b) - v_a - w_a.cross(r_a))
        } else {
            0.0
        };
        prepare_point(row, j, *mp, n, m_a, m_b, i_a, i_b, rel_v);
    }
    let inv = 1.0 / (pc.max(1) as f32);
    center_a *= inv;
    center_b *= inv;
    let mut t1 = man.friction_impulse - man.friction_impulse.dot(n) * n;
    let fl = t1.len();
    let mut i1: f32 = 0.0;
    if fl > 1e-9 {
        t1 /= fl;
        i1 = fl;
    } else {
        let rel = v_b + w_b.cross(center_b) - v_a - w_a.cross(center_a);
        let tv = rel - rel.dot(n) * n;
        let tl = tv.len();
        t1 = if tl > 1e-6 {
            tv / tl
        } else {
            any_perpendicular(n)
        };
    }
    let t2 = n.cross(t1);
    bundle.t1x.0[j] = t1.x;
    bundle.t1y.0[j] = t1.y;
    bundle.t1z.0[j] = t1.z;
    bundle.t2x.0[j] = t2.x;
    bundle.t2y.0[j] = t2.y;
    bundle.t2z.0[j] = t2.z;
    let c1_a = center_a.cross(t1);
    let c1_b = center_b.cross(t1);
    let c2_a = center_a.cross(t2);
    let c2_b = center_b.cross(t2);
    let ic1_a = if m_a > 0.0 { i_a * c1_a } else { V3::ZERO };
    let ic1_b = if m_b > 0.0 { i_b * c1_b } else { V3::ZERO };
    let ic2_a = if m_a > 0.0 { i_a * c2_a } else { V3::ZERO };
    let ic2_b = if m_b > 0.0 { i_b * c2_b } else { V3::ZERO };
    bundle.c1_ax.0[j] = c1_a.x;
    bundle.c1_ay.0[j] = c1_a.y;
    bundle.c1_az.0[j] = c1_a.z;
    bundle.c1_bx.0[j] = c1_b.x;
    bundle.c1_by.0[j] = c1_b.y;
    bundle.c1_bz.0[j] = c1_b.z;
    bundle.c2_ax.0[j] = c2_a.x;
    bundle.c2_ay.0[j] = c2_a.y;
    bundle.c2_az.0[j] = c2_a.z;
    bundle.c2_bx.0[j] = c2_b.x;
    bundle.c2_by.0[j] = c2_b.y;
    bundle.c2_bz.0[j] = c2_b.z;
    bundle.ic1_ax.0[j] = ic1_a.x;
    bundle.ic1_ay.0[j] = ic1_a.y;
    bundle.ic1_az.0[j] = ic1_a.z;
    bundle.ic1_bx.0[j] = ic1_b.x;
    bundle.ic1_by.0[j] = ic1_b.y;
    bundle.ic1_bz.0[j] = ic1_b.z;
    bundle.ic2_ax.0[j] = ic2_a.x;
    bundle.ic2_ay.0[j] = ic2_a.y;
    bundle.ic2_az.0[j] = ic2_a.z;
    bundle.ic2_bx.0[j] = ic2_b.x;
    bundle.ic2_by.0[j] = ic2_b.y;
    bundle.ic2_bz.0[j] = ic2_b.z;
    let k1 = m_a + m_b + c1_a.dot(ic1_a) + c1_b.dot(ic1_b);
    let k2 = m_a + m_b + c2_a.dot(ic2_a) + c2_b.dot(ic2_b);
    bundle.t1_mass.0[j] = if k1 > 0.0 { 1.0 / k1 } else { 0.0 };
    bundle.t2_mass.0[j] = if k2 > 0.0 { 1.0 / k2 } else { 0.0 };
    bundle.t1_imp.0[j] = i1;
    let in_a = if m_a > 0.0 { i_a * n } else { V3::ZERO };
    let in_b = if m_b > 0.0 { i_b * n } else { V3::ZERO };
    bundle.in_ax.0[j] = in_a.x;
    bundle.in_ay.0[j] = in_a.y;
    bundle.in_az.0[j] = in_a.z;
    bundle.in_bx.0[j] = in_b.x;
    bundle.in_by.0[j] = in_b.y;
    bundle.in_bz.0[j] = in_b.z;
    let kt = n.dot(in_a) + n.dot(in_b);
    bundle.twist_mass.0[j] = if kt > 0.0 { 1.0 / kt } else { 0.0 };
    bundle.twist_imp.0[j] = man.twist_impulse;
    bundle.twist_r.0[j] = if pc > 1 {
        let mut radius: f32 = 0.0;
        for mp in mpts {
            radius += (mp.anchor_a - center_a).len();
        }
        radius * inv
    } else {
        0.0
    };
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_bundles(
    range: Range<usize>,
    states: &[BodyState],
    sims: &[BodySim],
    coloring: &ContactColoring,
    contacts: &[Contact],
    bundles: &mut [Bundle],
    bundle_points: &mut [PointW],
    soft: ContactSoftness,
    static_soft: ContactSoftness,
) {
    let slots = &coloring.slots;
    for k in range {
        let base = k * LANES;
        let (point, count) = coloring.span(k);
        let c0 = slots[base];
        let c1 = slots[base + 1];
        let c2 = slots[base + 2];
        let c3 = slots[base + 3];
        let full = c0 >= 0 && c1 >= 0 && c2 >= 0 && c3 >= 0;
        let b = &mut bundles[k];
        let point_slice = &mut bundle_points[point..point + count];
        if full {
            b.restitution = F4::ZERO;
            b.t2_imp = F4::ZERO;
            b.point = point as i32;
            b.point_count = count as i32;
            for p in point_slice.iter_mut() {
                p.max_n = F4::ZERO;
            }
        } else {
            *b = Bundle::default();
            b.point = point as i32;
            b.point_count = count as i32;
            for p in point_slice.iter_mut() {
                *p = PointW::default();
            }
        }
        let mut flags: u32 = 0;
        let mut write_a: u32 = 0;
        let mut write_b: u32 = 0;
        let first = &contacts[c0 as usize];
        let lane_contacts = [c0, c1, c2, c3];
        for (j, &ci) in lane_contacts.iter().enumerate() {
            if ci < 0 {
                b.a[j] = first.body_a;
                b.b[j] = first.body_b;
                continue;
            }
            let c = &contacts[ci as usize];
            let ia = c.body_a;
            let ib = c.body_b;
            let a = ia as usize;
            let b_idx = ib as usize;
            b.a[j] = ia;
            b.b[j] = ib;
            b.contact[j] = ci;
            let st_a = &states[a];
            let st_b = &states[b_idx];
            let dyn_a = (st_a.flags() & BodyFlags::DYNAMIC) != 0;
            let dyn_b = (st_b.flags() & BodyFlags::DYNAMIC) != 0;
            if dyn_a {
                write_a |= 1u32 << (j as u32);
            }
            if dyn_b {
                write_b |= 1u32 << (j as u32);
            }
            prepare_lane(
                b,
                j,
                c,
                st_a.v(),
                st_a.w(),
                st_b.v(),
                st_b.w(),
                if dyn_a { sims[a].inv_mass } else { 0.0 },
                if dyn_b { sims[b_idx].inv_mass } else { 0.0 },
                if dyn_a {
                    sims[a].inv_inertia_world
                } else {
                    M3::ZERO
                },
                if dyn_b {
                    sims[b_idx].inv_inertia_world
                } else {
                    M3::ZERO
                },
                soft,
                static_soft,
                point_slice,
            );
            if c.restitution > 0.0 {
                flags |= BundleFlags::RESTITUTION;
            }
        }
        b.write_a = write_a;
        b.write_b = write_b;
        b.flags = flags;
    }
}

pub fn store_bundles(
    range: Range<usize>,
    contacts: &mut [Contact],
    bundles: &[Bundle],
    bundle_points: &[PointW],
) {
    for k in range {
        let b = &bundles[k];
        let point = b.point as usize;
        for lane in 0..LANES {
            let ci = b.contact[lane];
            if ci < 0 {
                continue;
            }
            let contact = &mut contacts[ci as usize];
            let count = contact.manifold.count as usize;
            for i in 0..count {
                let mut mp = contact.manifold.point(i);
                mp.normal_impulse = bundle_points[point + i].n_imp.0[lane];
                mp.max_normal_impulse = bundle_points[point + i].max_n.0[lane];
                contact.manifold.set_point(i, mp);
            }
            let t1 = V3::new(b.t1x.0[lane], b.t1y.0[lane], b.t1z.0[lane]);
            let t2 = V3::new(b.t2x.0[lane], b.t2y.0[lane], b.t2z.0[lane]);
            contact.manifold.friction_impulse = b.t1_imp.0[lane] * t1 + b.t2_imp.0[lane] * t2;
            contact.manifold.twist_impulse = b.twist_imp.0[lane];
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn store_bundles_from_atomic(
    range: Range<usize>,
    contacts: &mut [Contact],
    bundles: &[Bundle],
    point_nimp: &[AtomicF4],
    point_maxn: &[AtomicF4],
    bundle_t1imp: &[AtomicF4],
    bundle_t2imp: &[AtomicF4],
    bundle_twistimp: &[AtomicF4],
) {
    for k in range {
        let b = &bundles[k];
        let point = b.point as usize;
        let t1_imp = bundle_t1imp[k].load();
        let t2_imp = bundle_t2imp[k].load();
        let twist_imp = bundle_twistimp[k].load();
        for lane in 0..LANES {
            let ci = b.contact[lane];
            if ci < 0 {
                continue;
            }
            let contact = &mut contacts[ci as usize];
            let count = contact.manifold.count as usize;
            for i in 0..count {
                let mut mp = contact.manifold.point(i);
                mp.normal_impulse = point_nimp[point + i].load().0[lane];
                mp.max_normal_impulse = point_maxn[point + i].load().0[lane];
                contact.manifold.set_point(i, mp);
            }
            let t1 = V3::new(b.t1x.0[lane], b.t1y.0[lane], b.t1z.0[lane]);
            let t2 = V3::new(b.t2x.0[lane], b.t2y.0[lane], b.t2z.0[lane]);
            contact.manifold.friction_impulse = t1_imp.0[lane] * t1 + t2_imp.0[lane] * t2;
            contact.manifold.twist_impulse = twist_imp.0[lane];
        }
    }
}

pub(crate) struct SolveJob {
    bundles: Vec<Bundle>,
    bundle_points: Vec<PointW>,
    velocity_steps: Vec<VelocityStep>,
    states_in: Vec<BodyState>,
    atomic_states: Vec<AtomicBodyState>,
    atomic_point_nimp: Vec<AtomicF4>,
    atomic_point_maxn: Vec<AtomicF4>,
    atomic_bundle_t1imp: Vec<AtomicF4>,
    atomic_bundle_t2imp: Vec<AtomicF4>,
    atomic_bundle_twistimp: Vec<AtomicF4>,
    coloring: ContactColoring,
    awake: Vec<i32>,
    joints: Mutex<JointWorkspace>,
    has_joints: bool,
    substeps: usize,
    h: f32,
    inv_h: f32,
    max_angular: f32,
    max_linear: f32,
    max_bias: f32,
    threshold: f32,
    joint_soft: ContactSoftness,
}

pub(crate) fn solve_worker_entry(worker: usize, workers: usize, sync: &StageSync, job: &SolveJob) {
    let mut runner = StageRunner::new(sync, worker, workers);
    let state_count = job.states_in.len();
    let bundle_count = job.bundles.len();
    let point_count = job.bundle_points.len();
    let has_joints = job.has_joints;
    if workers == 1 {
        for (dst, &src) in job.atomic_states.iter().zip(&job.states_in) {
            dst.store_state(src);
        }
        for i in 0..point_count {
            job.atomic_point_nimp[i].store(job.bundle_points[i].n_imp);
            job.atomic_point_maxn[i].store(job.bundle_points[i].max_n);
        }
        for k in 0..bundle_count {
            job.atomic_bundle_t1imp[k].store(job.bundles[k].t1_imp);
            job.atomic_bundle_t2imp[k].store(job.bundles[k].t2_imp);
            job.atomic_bundle_twistimp[k].store(job.bundles[k].twist_imp);
        }
    } else {
        let s_blocks = state_count.div_ceil(256);
        let mut b = worker;
        while b < s_blocks {
            let lo = b * 256;
            let hi = state_count.min(lo + 256);
            for (dst, &src) in job.atomic_states[lo..hi].iter().zip(&job.states_in[lo..hi]) {
                dst.store_state(src);
            }
            b += workers;
        }
        let p_blocks = point_count.div_ceil(256);
        let mut b = worker;
        while b < p_blocks {
            let lo = b * 256;
            let hi = point_count.min(lo + 256);
            for i in lo..hi {
                job.atomic_point_nimp[i].store(job.bundle_points[i].n_imp);
                job.atomic_point_maxn[i].store(job.bundle_points[i].max_n);
            }
            b += workers;
        }
        let k_blocks = bundle_count.div_ceil(64);
        let mut b = worker;
        while b < k_blocks {
            let lo = b * 64;
            let hi = bundle_count.min(lo + 64);
            for k in lo..hi {
                job.atomic_bundle_t1imp[k].store(job.bundles[k].t1_imp);
                job.atomic_bundle_t2imp[k].store(job.bundles[k].t2_imp);
                job.atomic_bundle_twistimp[k].store(job.bundles[k].twist_imp);
            }
            b += workers;
        }
        runner.target += workers as i32;
        sync.barrier(runner.target);
    }
    let awake_count = job.awake.len();
    let max_angular = job.max_angular;
    let max_linear = job.max_linear;
    let h = job.h;
    for _ in 0..job.substeps {
        runner.parallel(awake_count, 256, |lo, hi| {
            for k in lo..hi {
                let i = job.awake[k] as usize;
                let st = &job.atomic_states[i];
                let v4 = st.v4.load();
                let flags = v4.0[3].to_bits() & 0x7F_FFFF;
                if (flags & BodyFlags::DYNAMIC) == 0 {
                    continue;
                }
                let w4 = st.w4.load();
                let step = job.velocity_steps[k];
                let mut v = v4.xyz() * step.linear.0[3] + step.linear.xyz();
                let mut w = w4.xyz() * step.angular.0[3] + step.angular.xyz();
                let ww = w.len_sq();
                if ww > max_angular * max_angular {
                    w *= max_angular / ww.sqrt();
                }
                let vv = v.len_sq();
                if vv > max_linear * max_linear {
                    v *= max_linear / vv.sqrt();
                }
                st.v4.store(F4::from_v3(v, v4.0[3]));
                st.w4.store(F4::from_v3(w, 0.0));
            }
        });
        runner.colors(
            &job.coloring,
            4,
            has_joints,
            || {
                if has_joints {
                    let mut jws = job.joints.lock().unwrap();
                    warm_start_joints_atomic(&mut jws, &job.atomic_states);
                }
            },
            |k| warm_start_bundle_atomic(job, k),
        );
        runner.colors(
            &job.coloring,
            4,
            has_joints,
            || {
                if has_joints {
                    let mut jws = job.joints.lock().unwrap();
                    solve_joints_atomic(&mut jws, &job.atomic_states, true);
                }
            },
            |k| solve_bundle_atomic::<true>(job, k),
        );
        runner.parallel(awake_count, 256, |lo, hi| {
            for k in lo..hi {
                let i = job.awake[k] as usize;
                let st = &job.atomic_states[i];
                let v4 = st.v4.load();
                let w = st.w4.load().xyz();
                if w.len_sq() > 0.0 {
                    let dq = Quat::from_f4(st.dq.load());
                    st.dq.store(integrate_quat(dq, w, h).to_f4());
                }
                let dp4 = st.dp4.load() + (h * v4) * F4::new(1.0, 1.0, 1.0, 0.0);
                st.dp4.store(dp4);
            }
        });
        runner.colors(
            &job.coloring,
            4,
            has_joints,
            || {
                if has_joints {
                    let mut jws = job.joints.lock().unwrap();
                    place_joints_atomic(&mut jws, &job.atomic_states, h, job.joint_soft);
                    solve_joints_atomic(&mut jws, &job.atomic_states, false);
                }
            },
            |k| solve_bundle_atomic::<false>(job, k),
        );
    }
    runner.colors(
        &job.coloring,
        4,
        has_joints,
        || {
            if has_joints {
                let mut jws = job.joints.lock().unwrap();
                store_joints(&mut jws);
            }
        },
        |k| restitution_bundle_atomic(job, k),
    );
}

pub struct SolverWorkspace {
    pub bundles: Vec<Bundle>,
    pub bundle_points: Vec<PointW>,
    pub velocity_steps: Vec<VelocityStep>,
    pub atomic_states: Vec<AtomicBodyState>,
    pub atomic_point_nimp: Vec<AtomicF4>,
    pub atomic_point_maxn: Vec<AtomicF4>,
    pub atomic_bundle_t1imp: Vec<AtomicF4>,
    pub atomic_bundle_t2imp: Vec<AtomicF4>,
    pub atomic_bundle_twistimp: Vec<AtomicF4>,
    max_workers: usize,
    pool: OnceLock<ThreadPool<SolveJob>>,
}

impl Default for SolverWorkspace {
    fn default() -> Self {
        Self::new()
    }
}

impl SolverWorkspace {
    pub fn new() -> Self {
        Self {
            bundles: Vec::new(),
            bundle_points: Vec::new(),
            velocity_steps: Vec::new(),
            atomic_states: Vec::new(),
            atomic_point_nimp: Vec::new(),
            atomic_point_maxn: Vec::new(),
            atomic_bundle_t1imp: Vec::new(),
            atomic_bundle_t2imp: Vec::new(),
            atomic_bundle_twistimp: Vec::new(),
            max_workers: default_max_workers(),
            pool: OnceLock::new(),
        }
    }

    #[inline(always)]
    pub fn max_workers(&self) -> usize {
        self.max_workers
    }

    #[inline(always)]
    pub fn bytes(&self) -> usize {
        self.bundles.capacity() * core::mem::size_of::<Bundle>()
            + self.bundle_points.capacity() * core::mem::size_of::<PointW>()
            + self.velocity_steps.capacity() * core::mem::size_of::<VelocityStep>()
            + self.atomic_states.capacity() * core::mem::size_of::<AtomicBodyState>()
            + (self.atomic_point_nimp.capacity()
                + self.atomic_point_maxn.capacity()
                + self.atomic_bundle_t1imp.capacity()
                + self.atomic_bundle_t2imp.capacity()
                + self.atomic_bundle_twistimp.capacity())
                * core::mem::size_of::<AtomicF4>()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn solve_step(
    def: &WorldDef,
    states: &mut [BodyState],
    sims: &mut [BodySim],
    contacts: &mut [Contact],
    joints: &[Joint],
    awake: &mut Vec<i32>,
    solved_contacts: &mut Vec<i32>,
    coloring: &mut ContactColoring,
    joint_ws: &mut JointWorkspace,
    ws: &mut SolverWorkspace,
    dt: f32,
    substeps: usize,
) {
    let mut owned_states = Vec::new();
    let max_workers = ws.max_workers;
    solve_step_core(
        def,
        states,
        &mut owned_states,
        sims,
        contacts,
        joints,
        awake,
        solved_contacts,
        coloring,
        joint_ws,
        ws,
        dt,
        substeps,
        max_workers,
        |workers, job, pool_cell| {
            let pool = pool_cell.get_or_init(|| ThreadPool::new(solve_worker_entry));
            pool.run(workers, job)
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_step_with_runner<R>(
    def: &WorldDef,
    states: &mut Vec<BodyState>,
    sims: &mut [BodySim],
    contacts: &mut [Contact],
    joints: &[Joint],
    awake: &mut Vec<i32>,
    solved_contacts: &mut Vec<i32>,
    coloring: &mut ContactColoring,
    joint_ws: &mut JointWorkspace,
    ws: &mut SolverWorkspace,
    dt: f32,
    substeps: usize,
    max_workers: usize,
    run_job: R,
) where
    R: FnOnce(usize, SolveJob) -> SolveJob,
{
    let mut empty = Vec::new();
    core::mem::swap(&mut empty, states);
    let mut slice_tmp = Vec::new();
    core::mem::swap(&mut slice_tmp, &mut empty);
    let res_states = solve_step_vec(
        def,
        slice_tmp,
        sims,
        contacts,
        joints,
        awake,
        solved_contacts,
        coloring,
        joint_ws,
        ws,
        dt,
        substeps,
        max_workers,
        run_job,
    );
    *states = res_states;
}

#[allow(clippy::too_many_arguments)]
fn solve_step_core<R>(
    def: &WorldDef,
    states: &mut [BodyState],
    scratch_states: &mut Vec<BodyState>,
    sims: &mut [BodySim],
    contacts: &mut [Contact],
    joints: &[Joint],
    awake: &mut Vec<i32>,
    solved_contacts: &mut Vec<i32>,
    coloring: &mut ContactColoring,
    joint_ws: &mut JointWorkspace,
    ws: &mut SolverWorkspace,
    dt: f32,
    substeps: usize,
    max_workers: usize,
    run_job: R,
) where
    R: FnOnce(usize, SolveJob, &OnceLock<ThreadPool<SolveJob>>) -> SolveJob,
{
    scratch_states.clear();
    scratch_states.extend_from_slice(states);
    let moved = core::mem::take(scratch_states);
    let pool_cell = core::mem::take(&mut ws.pool);
    let out = solve_step_vec(
        def,
        moved,
        sims,
        contacts,
        joints,
        awake,
        solved_contacts,
        coloring,
        joint_ws,
        ws,
        dt,
        substeps,
        max_workers,
        |w, job| run_job(w, job, &pool_cell),
    );
    ws.pool = pool_cell;
    states.copy_from_slice(&out);
    *scratch_states = out;
}

#[allow(clippy::too_many_arguments)]
fn solve_step_vec<R>(
    def: &WorldDef,
    mut states: Vec<BodyState>,
    sims: &mut [BodySim],
    contacts: &mut [Contact],
    joints: &[Joint],
    awake: &mut Vec<i32>,
    solved_contacts: &mut Vec<i32>,
    coloring: &mut ContactColoring,
    joint_ws: &mut JointWorkspace,
    ws: &mut SolverWorkspace,
    dt: f32,
    substeps: usize,
    max_workers: usize,
    run_job: R,
) -> Vec<BodyState>
where
    R: FnOnce(usize, SolveJob) -> SolveJob,
{
    let h = dt / (substeps as f32);
    let inv_h = 1.0 / h;
    let contact_hertz = def
        .contact_hertz
        .min(0.25 * (substeps as f32) / dt);
    let soft = ContactSoftness::from_frequency(contact_hertz, def.contact_damping_ratio, h);
    let static_soft =
        ContactSoftness::from_frequency(2.0 * contact_hertz, def.contact_damping_ratio, h);
    let joint_soft =
        ContactSoftness::from_frequency(def.joint_hertz, def.joint_damping_ratio, h);

    let g = def.gravity;
    ws.velocity_steps.clear();
    ws.velocity_steps.reserve(awake.len());
    for &body_id in awake.iter() {
        let i = body_id as usize;
        sims[i].c0 = sims[i].c;
        sims[i].q0 = sims[i].q;
        states[i].set_dp(V3::ZERO);
        states[i].dq = F4::new(0.0, 0.0, 0.0, 1.0);
        if sims[i].body_type == BodyType::Dynamic {
            sims[i].inv_inertia_world = world_inertia(sims[i].q, sims[i].inv_inertia_local);
        }
        let s = &sims[i];
        let dv = h * s.inv_mass * (s.mass * s.gravity_scale * g + s.force);
        let dw = h * (s.inv_inertia_world * s.torque);
        ws.velocity_steps.push(VelocityStep {
            linear: F4::from_v3(dv, 1.0 / (1.0 + h * s.linear_damping)),
            angular: F4::from_v3(dw, 1.0 / (1.0 + h * s.angular_damping)),
        });
    }

    prepare_joints(joint_ws, &states, sims, joints, h, joint_soft);

    let active_mask = ContactFlags::TOUCHING | ContactFlags::SENSOR;
    let (bundle_count, point_count) = coloring.color_contacts(
        contacts,
        &states,
        solved_contacts,
        sims.len(),
        active_mask,
        |c, _| c.manifold.count as usize,
    );
    ws.bundles.resize(bundle_count, Bundle::default());
    ws.bundle_points.resize(point_count, PointW::default());

    prepare_bundles(
        0..bundle_count,
        &states,
        sims,
        coloring,
        contacts,
        &mut ws.bundles,
        &mut ws.bundle_points,
        soft,
        static_soft,
    );

    let max_angular = 0.25 * SWIFT_FLOAT_PI * inv_h;
    let max_linear = def.max_linear_speed;
    let max_bias = def.contact_push_max_velocity;
    let threshold = def.restitution_threshold;
    let workers = if bundle_count >= def.parallel_solve_bundles {
        def.workers.min(max_workers).max(1)
    } else {
        1
    };

    if workers == 1 {
        let overflow = coloring.bundles_of(ContactColoring::OVERFLOW);
        let regular = 0..overflow.start;
        for _ in 0..substeps {
            for (k, &body_id) in awake.iter().enumerate() {
                let i = body_id as usize;
                if (states[i].flags() & BodyFlags::DYNAMIC) == 0 {
                    continue;
                }
                let step = ws.velocity_steps[k];
                let mut v = states[i].v() * step.linear.0[3] + step.linear.xyz();
                let mut w = states[i].w() * step.angular.0[3] + step.angular.xyz();
                let ww = w.len_sq();
                if ww > max_angular * max_angular {
                    w *= max_angular / ww.sqrt();
                }
                let vv = v.len_sq();
                if vv > max_linear * max_linear {
                    v *= max_linear / vv.sqrt();
                }
                states[i].set_v(v);
                states[i].set_w(w);
            }
            warm_start_joints(joint_ws, &mut states);
            if !overflow.is_empty() {
                warm_start_bundles(&mut states, &ws.bundles, &ws.bundle_points, overflow.clone());
            }
            if !regular.is_empty() {
                warm_start_bundles(&mut states, &ws.bundles, &ws.bundle_points, regular.clone());
            }
            solve_joints(joint_ws, &mut states, true);
            if !overflow.is_empty() {
                solve_bundles::<true>(
                    &mut states,
                    &mut ws.bundles,
                    &mut ws.bundle_points,
                    overflow.clone(),
                    inv_h,
                    max_bias,
                );
            }
            if !regular.is_empty() {
                solve_bundles::<true>(
                    &mut states,
                    &mut ws.bundles,
                    &mut ws.bundle_points,
                    regular.clone(),
                    inv_h,
                    max_bias,
                );
            }
            for &body_id in awake.iter() {
                let st = &mut states[body_id as usize];
                let w = st.w();
                if w.len_sq() > 0.0 {
                    let dq = integrate_quat(st.dq_quat(), w, h);
                    st.set_dq_quat(dq);
                }
                let dv = (h * st.v4) * F4::new(1.0, 1.0, 1.0, 0.0);
                st.dp4 += dv;
            }
            place_joints(joint_ws, &states, h, joint_soft);
            solve_joints(joint_ws, &mut states, false);
            if !overflow.is_empty() {
                solve_bundles::<false>(
                    &mut states,
                    &mut ws.bundles,
                    &mut ws.bundle_points,
                    overflow.clone(),
                    inv_h,
                    max_bias,
                );
            }
            if !regular.is_empty() {
                solve_bundles::<false>(
                    &mut states,
                    &mut ws.bundles,
                    &mut ws.bundle_points,
                    regular.clone(),
                    inv_h,
                    max_bias,
                );
            }
        }
        store_joints(joint_ws);
        if !overflow.is_empty() {
            restitution_bundles(
                &mut states,
                &ws.bundles,
                &mut ws.bundle_points,
                overflow.clone(),
                threshold,
            );
        }
        if !regular.is_empty() {
            restitution_bundles(
                &mut states,
                &ws.bundles,
                &mut ws.bundle_points,
                regular,
                threshold,
            );
        }
        store_bundles(0..bundle_count, contacts, &ws.bundles, &ws.bundle_points);
        return states;
    }

    if ws.atomic_states.len() < states.len() {
        ws.atomic_states
            .resize_with(states.len(), AtomicBodyState::default);
    }
    if ws.atomic_point_nimp.len() < point_count {
        ws.atomic_point_nimp
            .resize_with(point_count, AtomicF4::default);
        ws.atomic_point_maxn
            .resize_with(point_count, AtomicF4::default);
    }
    if ws.atomic_bundle_t1imp.len() < bundle_count {
        ws.atomic_bundle_t1imp
            .resize_with(bundle_count, AtomicF4::default);
        ws.atomic_bundle_t2imp
            .resize_with(bundle_count, AtomicF4::default);
        ws.atomic_bundle_twistimp
            .resize_with(bundle_count, AtomicF4::default);
    }

    let most_points = coloring.most_points();
    let has_joints = !joint_ws.joint_bundles.is_empty();
    let job = SolveJob {
        bundles: core::mem::take(&mut ws.bundles),
        bundle_points: core::mem::take(&mut ws.bundle_points),
        velocity_steps: core::mem::take(&mut ws.velocity_steps),
        states_in: states,
        atomic_states: core::mem::take(&mut ws.atomic_states),
        atomic_point_nimp: core::mem::take(&mut ws.atomic_point_nimp),
        atomic_point_maxn: core::mem::take(&mut ws.atomic_point_maxn),
        atomic_bundle_t1imp: core::mem::take(&mut ws.atomic_bundle_t1imp),
        atomic_bundle_t2imp: core::mem::take(&mut ws.atomic_bundle_t2imp),
        atomic_bundle_twistimp: core::mem::take(&mut ws.atomic_bundle_twistimp),
        coloring: core::mem::replace(coloring, ContactColoring::new(most_points)),
        awake: core::mem::take(awake),
        joints: Mutex::new(core::mem::take(joint_ws)),
        has_joints,
        substeps,
        h,
        inv_h,
        max_angular,
        max_linear,
        max_bias,
        threshold,
        joint_soft,
    };

    let done = run_job(workers, job);

    ws.bundles = done.bundles;
    ws.bundle_points = done.bundle_points;
    ws.velocity_steps = done.velocity_steps;
    let mut states_out = done.states_in;
    ws.atomic_states = done.atomic_states;
    ws.atomic_point_nimp = done.atomic_point_nimp;
    ws.atomic_point_maxn = done.atomic_point_maxn;
    ws.atomic_bundle_t1imp = done.atomic_bundle_t1imp;
    ws.atomic_bundle_t2imp = done.atomic_bundle_t2imp;
    ws.atomic_bundle_twistimp = done.atomic_bundle_twistimp;
    *coloring = done.coloring;
    *awake = done.awake;
    *joint_ws = done.joints.into_inner().unwrap();

    for (dst, src) in states_out.iter_mut().zip(ws.atomic_states.iter()) {
        *dst = src.load_state();
    }
    store_bundles_from_atomic(
        0..bundle_count,
        contacts,
        &ws.bundles,
        &ws.atomic_point_nimp,
        &ws.atomic_point_maxn,
        &ws.atomic_bundle_t1imp,
        &ws.atomic_bundle_t2imp,
        &ws.atomic_bundle_twistimp,
    );
    states_out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::joint_solver::{JointSlot, joint_impulse_magnitude};
    use crate::world_types::{JointType, Manifold, SatCache};

    struct TestFixture {
        states: Vec<BodyState>,
        sims: Vec<BodySim>,
        contacts: Vec<Contact>,
        joints: Vec<Joint>,
        awake: Vec<i32>,
    }

    fn make_dynamic_body(c: V3, v: V3, w: V3, mass: f32) -> (BodyState, BodySim) {
        let mut st = BodyState::default();
        st.set_flags(BodyFlags::ALIVE | BodyFlags::AWAKE | BodyFlags::DYNAMIC);
        st.set_v(v);
        st.set_w(w);
        let inv_m = 1.0 / mass;
        let inv_i = M3::from_diagonal(V3::splat(inv_m * 1.5));
        let sim = BodySim {
            c,
            q: Quat::IDENTITY,
            c0: c,
            q0: Quat::IDENTITY,
            local_center: V3::ZERO,
            force: V3::ZERO,
            torque: V3::new(0.1, -0.05, 0.02),
            inv_inertia_local: inv_i,
            inv_inertia_world: inv_i,
            mass,
            inv_mass: inv_m,
            linear_damping: 0.02,
            angular_damping: 0.05,
            gravity_scale: 1.0,
            body_type: BodyType::Dynamic,
            ..BodySim::default()
        };
        (st, sim)
    }

    fn make_static_body(c: V3) -> (BodyState, BodySim) {
        let mut st = BodyState::default();
        st.set_flags(BodyFlags::ALIVE);
        let sim = BodySim {
            c,
            q: Quat::IDENTITY,
            c0: c,
            q0: Quat::IDENTITY,
            body_type: BodyType::Static,
            ..BodySim::default()
        };
        (st, sim)
    }

    fn make_joint(
        joint_type: JointType,
        a: i32,
        b: i32,
        motor: bool,
        spring: bool,
        limit: bool,
    ) -> Joint {
        Joint {
            joint_type,
            alive: true,
            collide_connected: false,
            body_a: a,
            body_b: b,
            next_a: -1,
            next_b: -1,
            local_a: V3::new(0.4, 0.0, 0.0),
            local_b: V3::new(-0.4, 0.0, 0.0),
            local_axis_a: V3::new(0.0, 1.0, 0.0),
            local_axis_b: V3::new(0.0, 1.0, 0.0),
            ref_q: Quat::IDENTITY,
            enable_limit: limit,
            lower: -0.3,
            upper: 0.3,
            motor_enabled: motor,
            motor_speed: 1.5,
            max_motor_force: 25.0,
            enable_spring: spring,
            hertz: if spring { 6.0 } else { 0.0 },
            damping_ratio: if spring { 0.7 } else { 0.0 },
            length: 1.0,
        }
    }

    fn build_fixture() -> TestFixture {
        let mut states = Vec::new();
        let mut sims = Vec::new();
        let mut awake = Vec::new();

        let (st0, sim0) = make_static_body(V3::ZERO);
        states.push(st0);
        sims.push(sim0);

        for i in 1..=26 {
            let x = ((i - 1) % 6) as f32 * 1.1;
            let y = 0.5 + ((i - 1) / 6) as f32 * 1.05;
            let (st, sim) = make_dynamic_body(
                V3::new(x, y, 0.0),
                V3::new(0.2 * (i as f32 % 3.0 - 1.0), -2.5, 0.1),
                V3::new(0.1, -0.2, 0.15),
                1.0 + (i % 3) as f32 * 0.5,
            );
            states.push(st);
            sims.push(sim);
            awake.push(i as i32);
        }

        let mut contacts = Vec::new();
        for (i, sim) in sims.iter().enumerate().skip(1) {
            let mut m = Manifold {
                normal: V3::new(0.0, 1.0, 0.0),
                friction_impulse: V3::new(0.05, 0.0, -0.02),
                points: [ManifoldPoint::default(); 4],
                twist_impulse: 0.01,
                count: 4,
            };
            let offsets = [
                V3::new(-0.3, -0.45, -0.3),
                V3::new(0.3, -0.45, -0.3),
                V3::new(0.3, -0.45, 0.3),
                V3::new(-0.3, -0.45, 0.3),
            ];
            for (pi, &off) in offsets.iter().enumerate() {
                m.points[pi] = ManifoldPoint {
                    anchor_a: sim.c + off,
                    anchor_b: off,
                    separation: -0.02,
                    normal_impulse: 0.1,
                    max_normal_impulse: 0.0,
                    id: pi as u32,
                };
            }
            contacts.push(Contact {
                shape_a: 0,
                shape_b: i as i32,
                body_a: 0,
                body_b: i as i32,
                flags: ContactFlags::TOUCHING,
                color: 0,
                friction: 0.6,
                restitution: if i % 2 == 0 { 0.4 } else { 0.0 },
                manifold: m,
                sat: SatCache::default(),
            });
        }
        for i in 1i32..25 {
            let mut m = Manifold {
                normal: V3::new(1.0, 0.0, 0.0),
                friction_impulse: V3::ZERO,
                points: [ManifoldPoint::default(); 4],
                twist_impulse: 0.0,
                count: 2,
            };
            m.points[0] = ManifoldPoint {
                anchor_a: V3::new(0.45, -0.2, 0.0),
                anchor_b: V3::new(-0.45, -0.2, 0.0),
                separation: -0.015,
                normal_impulse: 0.05,
                max_normal_impulse: 0.0,
                id: 10,
            };
            m.points[1] = ManifoldPoint {
                anchor_a: V3::new(0.45, 0.2, 0.0),
                anchor_b: V3::new(-0.45, 0.2, 0.0),
                separation: -0.01,
                normal_impulse: 0.05,
                max_normal_impulse: 0.0,
                id: 11,
            };
            contacts.push(Contact {
                shape_a: i,
                shape_b: i + 1,
                body_a: i,
                body_b: i + 1,
                flags: ContactFlags::TOUCHING,
                color: 0,
                friction: 0.5,
                restitution: 0.25,
                manifold: m,
                sat: SatCache::default(),
            });
        }

        let joints = vec![
            make_joint(JointType::Ball, 0, 1, false, false, false),
            make_joint(JointType::Hinge, 1, 2, true, true, true),
            make_joint(JointType::Fixed, 2, 3, false, false, false),
            make_joint(JointType::Slider, 3, 4, true, true, true),
            make_joint(JointType::Distance, 4, 5, false, false, false),
            make_joint(JointType::Distance, 5, 6, false, true, true),
            make_joint(JointType::Wheel, 6, 7, true, true, true),
        ];

        TestFixture {
            states,
            sims,
            contacts,
            joints,
            awake,
        }
    }

    fn run_steps(
        workers: usize,
        parallel_threshold: usize,
        steps: usize,
    ) -> (TestFixture, JointWorkspace, SolverWorkspace) {
        let mut fx = build_fixture();
        let def = WorldDef {
            workers,
            parallel_solve_bundles: parallel_threshold,
            ..WorldDef::default()
        };
        let mut coloring = ContactColoring::new(4);
        let mut solved_contacts = Vec::new();
        let mut joint_ws = JointWorkspace::new();
        joint_ws.resize_joint_impulses(fx.joints.len());
        let mut solver_ws = SolverWorkspace::new();

        for _ in 0..steps {
            solve_step(
                &def,
                &mut fx.states,
                &mut fx.sims,
                &mut fx.contacts,
                &fx.joints,
                &mut fx.awake,
                &mut solved_contacts,
                &mut coloring,
                &mut joint_ws,
                &mut solver_ws,
                1.0 / 60.0,
                4,
            );
        }
        (fx, joint_ws, solver_ws)
    }

    #[test]
    fn single_and_multi_worker_bit_identical() {
        let (fx1, jws1, _) = run_steps(1, 512, 3);
        let (fx4, jws4, _) = run_steps(4, 1, 3);

        assert_eq!(fx1.states.len(), fx4.states.len());
        for (i, (a, b)) in fx1.states.iter().zip(fx4.states.iter()).enumerate() {
            assert_eq!(
                a.v4.0.map(f32::to_bits),
                b.v4.0.map(f32::to_bits),
                "v4 mismatch at body {i}"
            );
            assert_eq!(
                a.w4.0.map(f32::to_bits),
                b.w4.0.map(f32::to_bits),
                "w4 mismatch at body {i}"
            );
            assert_eq!(
                a.dp4.0.map(f32::to_bits),
                b.dp4.0.map(f32::to_bits),
                "dp4 mismatch at body {i}"
            );
            assert_eq!(
                a.dq.0.map(f32::to_bits),
                b.dq.0.map(f32::to_bits),
                "dq mismatch at body {i}"
            );
        }

        assert_eq!(fx1.contacts.len(), fx4.contacts.len());
        for (i, (a, b)) in fx1.contacts.iter().zip(fx4.contacts.iter()).enumerate() {
            assert_eq!(
                a.manifold.friction_impulse.to_array().map(f32::to_bits),
                b.manifold.friction_impulse.to_array().map(f32::to_bits),
                "friction_impulse mismatch at contact {i}"
            );
            assert_eq!(
                a.manifold.twist_impulse.to_bits(),
                b.manifold.twist_impulse.to_bits(),
                "twist_impulse mismatch at contact {i}"
            );
            for p in 0..(a.manifold.count as usize) {
                assert_eq!(
                    a.manifold.points[p].normal_impulse.to_bits(),
                    b.manifold.points[p].normal_impulse.to_bits(),
                    "normal_impulse mismatch at contact {i} point {p}"
                );
                assert_eq!(
                    a.manifold.points[p].max_normal_impulse.to_bits(),
                    b.manifold.points[p].max_normal_impulse.to_bits(),
                    "max_normal_impulse mismatch at contact {i} point {p}"
                );
            }
        }

        assert_eq!(jws1.joint_impulses.len(), fx1.joints.len() * JointSlot::COUNT);
        for (i, (&a, &b)) in jws1
            .joint_impulses
            .iter()
            .zip(jws4.joint_impulses.iter())
            .enumerate()
        {
            assert_eq!(a.to_bits(), b.to_bits(), "joint impulse mismatch at slot {i}");
        }

        let mut any_joint_impulse = false;
        for j in 0..fx1.joints.len() {
            if joint_impulse_magnitude(&jws1, j) > 0.0 {
                any_joint_impulse = true;
            }
        }
        assert!(any_joint_impulse);
    }

    #[test]
    fn warm_workspaces_do_not_reallocate() {
        let mut fx = build_fixture();
        let def = WorldDef {
            workers: 4,
            parallel_solve_bundles: 1,
            ..WorldDef::default()
        };
        let mut coloring = ContactColoring::new(4);
        let mut solved_contacts = Vec::new();
        let mut joint_ws = JointWorkspace::new();
        joint_ws.resize_joint_impulses(fx.joints.len());
        let mut solver_ws = SolverWorkspace::new();

        solve_step(
            &def,
            &mut fx.states,
            &mut fx.sims,
            &mut fx.contacts,
            &fx.joints,
            &mut fx.awake,
            &mut solved_contacts,
            &mut coloring,
            &mut joint_ws,
            &mut solver_ws,
            1.0 / 60.0,
            4,
        );
        let j_bytes = joint_ws.bytes();
        let s_bytes = solver_ws.bytes();
        assert!(j_bytes > 0);
        assert!(s_bytes > 0);

        solve_step(
            &def,
            &mut fx.states,
            &mut fx.sims,
            &mut fx.contacts,
            &fx.joints,
            &mut fx.awake,
            &mut solved_contacts,
            &mut coloring,
            &mut joint_ws,
            &mut solver_ws,
            1.0 / 60.0,
            4,
        );
        assert_eq!(joint_ws.bytes(), j_bytes);
        assert_eq!(solver_ws.bytes(), s_bytes);
    }
}
