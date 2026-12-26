use core::ops::Mul;

use crate::hull_lanes::{QuatW, V3W};
use crate::islands::BodyFlags;
use crate::math::{F4, M3, V3, rotate, transpose4, world_inertia};
use crate::shapes::LANES;
use crate::softness::ContactSoftness;
use crate::solver::{
    gather_velocities, gather_velocities_atomic, scatter_velocities, scatter_velocities_atomic,
};
use crate::workers::AtomicBodyState;
use crate::world_types::{BodySim, BodyState, BodyType, Joint, JointType};

pub struct JointKind;

impl JointKind {
    pub const MOTOR: i32 = 1;
    pub const SPRING: i32 = 2;
    pub const LIMIT: i32 = 4;
    pub const COUNT: i32 = 48;

    #[inline(always)]
    pub fn key(j: &Joint) -> i32 {
        ((j.joint_type as i32) << 3)
            | if j.motor_enabled { Self::MOTOR } else { 0 }
            | if j.has_spring() { Self::SPRING } else { 0 }
            | if j.enable_limit { Self::LIMIT } else { 0 }
    }
}

pub struct JointSlot;

impl JointSlot {
    pub const LINEAR: usize = 0;
    pub const ANGULAR: usize = 3;
    pub const AXIAL: usize = 6;
    pub const LOWER: usize = 7;
    pub const UPPER: usize = 8;
    pub const SPRING: usize = 9;
    pub const COUNT: usize = 10;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointPlace {
    pub joint: i32,
    pub kind: i32,
    pub level: i32,
}

impl Default for JointPlace {
    #[inline(always)]
    fn default() -> Self {
        Self {
            joint: -1,
            kind: 0,
            level: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct M3W {
    pub c0: V3W,
    pub c1: V3W,
    pub c2: V3W,
}

impl M3W {
    pub const ZERO: Self = Self {
        c0: V3W::ZERO,
        c1: V3W::ZERO,
        c2: V3W::ZERO,
    };
}

impl Mul<V3W> for M3W {
    type Output = V3W;

    #[inline(always)]
    fn mul(self, v: V3W) -> V3W {
        v.x * self.c0 + v.y * self.c1 + v.z * self.c2
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointBundle {
    pub a: [i32; 4],
    pub b: [i32; 4],
    pub joint: [i32; 4],
    pub write_a: u32,
    pub write_b: u32,
    pub joint_type: JointType,
    pub has_motor: bool,
    pub has_spring: bool,
    pub has_limit: bool,
    pub lanes: i32,
    pub first_row: i32,
    pub end_row: i32,
    pub m_a: F4,
    pub m_b: F4,
    pub i_a: M3W,
    pub i_b: M3W,
    pub r_a0: V3W,
    pub r_b0: V3W,
    pub axis_a0: V3W,
    pub axis_b0: V3W,
    pub d_center: V3W,
    pub q_a0: QuatW,
    pub q_b0: QuatW,
    pub rest: QuatW,
    pub local_axis: V3W,
    pub length: F4,
    pub lower: F4,
    pub upper: F4,
    pub speed: F4,
    pub force: F4,
    pub spring_rate: F4,
    pub spring_mass: F4,
    pub spring_impulse: F4,
    pub arm_a: V3W,
    pub arm_b: V3W,
    pub axis: V3W,
    pub u1: V3W,
    pub u2: V3W,
    pub push_a: V3W,
    pub turn_a: V3W,
    pub push_b: V3W,
    pub turn_b: V3W,
}

impl Default for JointBundle {
    #[inline(always)]
    fn default() -> Self {
        Self {
            a: [0; 4],
            b: [0; 4],
            joint: [-1; 4],
            write_a: 0,
            write_b: 0,
            joint_type: JointType::Ball,
            has_motor: false,
            has_spring: false,
            has_limit: false,
            lanes: 0,
            first_row: 0,
            end_row: 0,
            m_a: F4::ZERO,
            m_b: F4::ZERO,
            i_a: M3W::ZERO,
            i_b: M3W::ZERO,
            r_a0: V3W::ZERO,
            r_b0: V3W::ZERO,
            axis_a0: V3W::ZERO,
            axis_b0: V3W::ZERO,
            d_center: V3W::ZERO,
            q_a0: QuatW::default(),
            q_b0: QuatW::default(),
            rest: QuatW::default(),
            local_axis: V3W::ZERO,
            length: F4::ZERO,
            lower: F4::ZERO,
            upper: F4::ZERO,
            speed: F4::ZERO,
            force: F4::ZERO,
            spring_rate: F4::ZERO,
            spring_mass: F4::ZERO,
            spring_impulse: F4::ZERO,
            arm_a: V3W::ZERO,
            arm_b: V3W::ZERO,
            axis: V3W::ZERO,
            u1: V3W::ZERO,
            u2: V3W::ZERO,
            push_a: V3W::ZERO,
            turn_a: V3W::ZERO,
            push_b: V3W::ZERO,
            turn_b: V3W::ZERO,
        }
    }
}

impl JointBundle {
    #[inline(always)]
    pub fn has_point(&self) -> bool {
        matches!(
            self.joint_type,
            JointType::Ball | JointType::Hinge | JointType::Fixed
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JointGain {
    pub bias: F4,
    pub gain: F4,
    pub decay: F4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JointRow {
    pub line: V3W,
    pub angular_a: V3W,
    pub angular_b: V3W,
    pub response_a: V3W,
    pub response_b: V3W,
    pub biased: JointGain,
    pub relaxed: JointGain,
    pub target: F4,
    pub lower: F4,
    pub upper: F4,
    pub impulse: usize,
}

#[derive(Clone, Debug, Default)]
pub struct JointWorkspace {
    pub active_joints: Vec<i32>,
    pub joint_impulses: Vec<f32>,
    pub joint_levels: Vec<i32>,
    pub joint_starts: Vec<i32>,
    pub joint_order: Vec<JointPlace>,
    pub joint_sort: Vec<JointPlace>,
    pub joint_bundles: Vec<JointBundle>,
    pub joint_rows: Vec<JointRow>,
    pub wide_impulses: Vec<F4>,
}

impl JointWorkspace {
    pub const fn new() -> Self {
        Self {
            active_joints: Vec::new(),
            joint_impulses: Vec::new(),
            joint_levels: Vec::new(),
            joint_starts: Vec::new(),
            joint_order: Vec::new(),
            joint_sort: Vec::new(),
            joint_bundles: Vec::new(),
            joint_rows: Vec::new(),
            wide_impulses: Vec::new(),
        }
    }

    #[inline(always)]
    pub fn resize_joint_impulses(&mut self, joint_count: usize) {
        self.joint_impulses
            .resize(joint_count * JointSlot::COUNT, 0.0);
    }

    #[inline(always)]
    pub fn clear_joint_impulse(&mut self, joint_index: usize) {
        let base = joint_index * JointSlot::COUNT;
        if base + JointSlot::COUNT <= self.joint_impulses.len() {
            for slot in 0..JointSlot::COUNT {
                self.joint_impulses[base + slot] = 0.0;
            }
        }
    }

    #[inline(always)]
    pub fn bytes(&self) -> usize {
        self.active_joints.capacity() * core::mem::size_of::<i32>()
            + self.joint_impulses.capacity() * core::mem::size_of::<f32>()
            + self.joint_levels.capacity() * core::mem::size_of::<i32>()
            + self.joint_starts.capacity() * core::mem::size_of::<i32>()
            + self.joint_order.capacity() * core::mem::size_of::<JointPlace>()
            + self.joint_sort.capacity() * core::mem::size_of::<JointPlace>()
            + self.joint_bundles.capacity() * core::mem::size_of::<JointBundle>()
            + self.joint_rows.capacity() * core::mem::size_of::<JointRow>()
            + self.wide_impulses.capacity() * core::mem::size_of::<F4>()
    }
}

#[derive(Clone, Copy)]
struct JointLine {
    line: V3W,
    angular_a: V3W,
    angular_b: V3W,
    response_a: V3W,
    response_b: V3W,
    mass: F4,
}

impl JointLine {
    #[inline(always)]
    fn new(on: &JointBundle, line: V3W, angular_a: V3W, angular_b: V3W) -> Self {
        let response_a = on.i_a * angular_a;
        let response_b = on.i_b * angular_b;
        let k = on.m_a + on.m_b + angular_a.dot(response_a) + angular_b.dot(response_b);
        let mass = replace_f4(F4::ZERO, F4::ONE / k, mask_gt(k, F4::splat(1e-12)));
        Self {
            line,
            angular_a,
            angular_b,
            response_a,
            response_b,
            mass,
        }
    }

    #[inline(always)]
    fn flip(&mut self) {
        self.line = -self.line;
        self.angular_a = -self.angular_a;
        self.angular_b = -self.angular_b;
        self.response_a = -self.response_a;
        self.response_b = -self.response_b;
    }
}

struct JointRows<'a> {
    rows: &'a mut Vec<JointRow>,
    impulses: usize,
    soft: ContactSoftness,
    h: f32,
}

impl<'a> JointRows<'a> {
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn append(
        &mut self,
        line: JointLine,
        slot: usize,
        biased: JointGain,
        relaxed: JointGain,
        target: F4,
        lower: F4,
        upper: F4,
    ) {
        self.rows.push(JointRow {
            line: line.line,
            angular_a: line.angular_a,
            angular_b: line.angular_b,
            response_a: line.response_a,
            response_b: line.response_b,
            biased,
            relaxed,
            target,
            lower,
            upper,
            impulse: self.impulses + slot,
        });
    }

    #[inline(always)]
    fn softened(&self, c: F4, mass: F4) -> JointGain {
        JointGain {
            bias: c * self.soft.bias_rate,
            gain: (-self.soft.mass_scale) * mass,
            decay: replace_f4(
                F4::splat(self.soft.impulse_scale),
                F4::ZERO,
                mask_eq(mass, F4::ZERO),
            ),
        }
    }

    #[inline(always)]
    fn hold(&mut self, slot: usize, line: JointLine, c: F4) {
        let biased = self.softened(c, line.mass);
        let relaxed = JointGain {
            bias: F4::ZERO,
            gain: -line.mass,
            decay: F4::ZERO,
        };
        self.append(
            line,
            slot,
            biased,
            relaxed,
            F4::ZERO,
            F4::splat(f32::NEG_INFINITY),
            F4::splat(f32::INFINITY),
        );
    }

    #[inline(always)]
    fn drive(&mut self, on: &JointBundle, line: JointLine) {
        let gain = JointGain {
            bias: F4::ZERO,
            gain: -line.mass,
            decay: F4::ZERO,
        };
        self.append(
            line,
            JointSlot::AXIAL,
            gain,
            gain,
            on.speed,
            -on.force,
            on.force,
        );
    }

    #[inline(always)]
    fn spring(&mut self, on: &JointBundle, line: JointLine, c: F4) {
        let gain = JointGain {
            bias: c * on.spring_rate,
            gain: -on.spring_mass * line.mass,
            decay: replace_f4(on.spring_impulse, F4::ZERO, mask_eq(line.mass, F4::ZERO)),
        };
        self.append(
            line,
            JointSlot::SPRING,
            gain,
            gain,
            F4::ZERO,
            F4::splat(f32::NEG_INFINITY),
            F4::splat(f32::INFINITY),
        );
    }

    #[inline(always)]
    fn stop(&mut self, slot: usize, line: JointLine, c: F4) {
        let free = mask_gt(c, F4::ZERO);
        let held = self.softened(c, line.mass);
        let ahead = JointGain {
            bias: replace_f4(F4::ZERO, c / self.h, free),
            gain: -line.mass,
            decay: F4::ZERO,
        };
        let biased = JointGain {
            bias: replace_f4(held.bias, ahead.bias, free),
            gain: replace_f4(held.gain, ahead.gain, free),
            decay: replace_f4(held.decay, F4::ZERO, free),
        };
        self.append(
            line,
            slot,
            biased,
            ahead,
            F4::ZERO,
            F4::ZERO,
            F4::splat(f32::INFINITY),
        );
    }

    #[inline(always)]
    fn limit(&mut self, on: &JointBundle, mut line: JointLine, position: F4) {
        self.stop(JointSlot::LOWER, line, position - on.lower);
        line.flip();
        self.stop(JointSlot::UPPER, line, on.upper - position);
    }
}

#[inline(always)]
fn mask_gt(a: F4, b: F4) -> [bool; 4] {
    [
        a.0[0] > b.0[0],
        a.0[1] > b.0[1],
        a.0[2] > b.0[2],
        a.0[3] > b.0[3],
    ]
}

#[inline(always)]
fn mask_lt(a: F4, b: F4) -> [bool; 4] {
    [
        a.0[0] < b.0[0],
        a.0[1] < b.0[1],
        a.0[2] < b.0[2],
        a.0[3] < b.0[3],
    ]
}

#[inline(always)]
fn mask_le(a: F4, b: F4) -> [bool; 4] {
    [
        a.0[0] <= b.0[0],
        a.0[1] <= b.0[1],
        a.0[2] <= b.0[2],
        a.0[3] <= b.0[3],
    ]
}

#[inline(always)]
fn mask_eq(a: F4, b: F4) -> [bool; 4] {
    [
        a.0[0] == b.0[0],
        a.0[1] == b.0[1],
        a.0[2] == b.0[2],
        a.0[3] == b.0[3],
    ]
}

#[inline(always)]
fn replace_f4(base: F4, with: F4, mask: [bool; 4]) -> F4 {
    F4([
        if mask[0] { with.0[0] } else { base.0[0] },
        if mask[1] { with.0[1] } else { base.0[1] },
        if mask[2] { with.0[2] } else { base.0[2] },
        if mask[3] { with.0[3] } else { base.0[3] },
    ])
}

#[inline(always)]
fn replace_v3w(base: V3W, with: V3W, mask: [bool; 4]) -> V3W {
    V3W::new(
        replace_f4(base.x, with.x, mask),
        replace_f4(base.y, with.y, mask),
        replace_f4(base.z, with.z, mask),
    )
}

#[inline(always)]
fn unit_v3w(v: V3W) -> V3W {
    let l = v.dot(v).sqrt();
    V3W::new(v.x / l, v.y / l, v.z / l)
}

#[inline(always)]
fn tangent_basis_wide(n: V3W) -> (V3W, V3W) {
    let zero = F4::ZERO;
    let one = F4::ONE;
    let edge = F4::splat(0.57735);
    let use_x = mask_lt(n.x.abs(), edge);
    let use_y = mask_lt(n.y.abs(), edge);
    let ex = replace_f4(zero, one, use_x);
    let ey = replace_f4(replace_f4(zero, one, use_y), zero, use_x);
    let t1 = unit_v3w(n.cross(V3W::new(ex, ey, one - ex - ey)));
    (t1, n.cross(t1))
}

#[inline(always)]
fn arc(y: F4, x: F4, lanes: i32) -> F4 {
    let mut out = F4::ZERO;
    for lane in 0..(lanes as usize) {
        out.0[lane] = y.0[lane].atan2(x.0[lane]);
    }
    out
}

fn group_joints(ws: &mut JointWorkspace, states: &[BodyState], joints: &[Joint]) {
    let mut levels: i32 = 0;
    ws.joint_levels.resize(states.len(), 0);
    ws.active_joints.clear();
    ws.joint_sort.clear();
    for (j, jt) in joints.iter().enumerate() {
        if !jt.alive {
            continue;
        }
        let a = jt.body_a as usize;
        let b = jt.body_b as usize;
        if ((states[a].flags() | states[b].flags()) & BodyFlags::AWAKE) == 0 {
            continue;
        }
        ws.active_joints.push(j as i32);
        ws.joint_levels[a] = 0;
        ws.joint_levels[b] = 0;
    }
    for &jid in &ws.active_joints {
        let jt = &joints[jid as usize];
        let a = jt.body_a as usize;
        let b = jt.body_b as usize;
        let level = ws.joint_levels[a].max(ws.joint_levels[b]);
        if (states[a].flags() & BodyFlags::DYNAMIC) != 0 {
            ws.joint_levels[a] = level + 1;
        }
        if (states[b].flags() & BodyFlags::DYNAMIC) != 0 {
            ws.joint_levels[b] = level + 1;
        }
        levels = levels.max(level + 1);
        ws.joint_sort.push(JointPlace {
            joint: jid,
            kind: JointKind::key(jt),
            level,
        });
    }
    ws.joint_order
        .resize(ws.joint_sort.len(), JointPlace::default());
    ws.joint_starts
        .resize(levels.max(JointKind::COUNT) as usize + 1, 0);

    spread_places(
        &ws.joint_sort,
        &mut ws.joint_order,
        &mut ws.joint_starts,
        JointKind::COUNT as usize,
        |p| p.kind as usize,
    );
    spread_places(
        &ws.joint_order,
        &mut ws.joint_sort,
        &mut ws.joint_starts,
        levels as usize,
        |p| p.level as usize,
    );
    core::mem::swap(&mut ws.joint_sort, &mut ws.joint_order);
}

#[inline(always)]
fn spread_places<F: Fn(JointPlace) -> usize>(
    from: &[JointPlace],
    to: &mut [JointPlace],
    starts: &mut [i32],
    buckets: usize,
    bucket: F,
) {
    for s in starts.iter_mut().take(buckets + 1) {
        *s = 0;
    }
    for &item in from {
        starts[bucket(item) + 1] += 1;
    }
    for i in 0..buckets {
        starts[i + 1] += starts[i];
    }
    for &item in from {
        let place = bucket(item);
        let dst = starts[place] as usize;
        to[dst] = item;
        starts[place] += 1;
    }
}

#[inline(always)]
fn body_inertia(body: usize, states: &[BodyState], sims: &[BodySim]) -> M3 {
    if sims[body].body_type != BodyType::Dynamic {
        return M3::ZERO;
    }
    if (states[body].flags() & BodyFlags::AWAKE) != 0 {
        sims[body].inv_inertia_world
    } else {
        world_inertia(sims[body].q, sims[body].inv_inertia_local)
    }
}

#[inline(always)]
fn prepare_lane(
    bundle: &mut JointBundle,
    lane: usize,
    joint: i32,
    jt: &Joint,
    states: &[BodyState],
    sims: &[BodySim],
    h: f32,
) {
    let a = jt.body_a;
    let b = jt.body_b;
    let au = a as usize;
    let bu = b as usize;
    let q_a = sims[au].q;
    let q_b = sims[bu].q;

    bundle.joint[lane] = joint;
    bundle.a[lane] = a;
    bundle.b[lane] = b;
    if sims[au].body_type == BodyType::Dynamic {
        bundle.write_a |= 1u32 << (lane as u32);
        bundle.m_a.0[lane] = sims[au].inv_mass;
    }
    if sims[bu].body_type == BodyType::Dynamic {
        bundle.write_b |= 1u32 << (lane as u32);
        bundle.m_b.0[lane] = sims[bu].inv_mass;
    }
    let i_a = body_inertia(au, states, sims);
    let i_b = body_inertia(bu, states, sims);
    bundle.i_a.c0.set_lane(lane, i_a.cols[0]);
    bundle.i_a.c1.set_lane(lane, i_a.cols[1]);
    bundle.i_a.c2.set_lane(lane, i_a.cols[2]);
    bundle.i_b.c0.set_lane(lane, i_b.cols[0]);
    bundle.i_b.c1.set_lane(lane, i_b.cols[1]);
    bundle.i_b.c2.set_lane(lane, i_b.cols[2]);
    bundle
        .r_a0
        .set_lane(lane, rotate(q_a, jt.local_a - sims[au].local_center));
    bundle
        .r_b0
        .set_lane(lane, rotate(q_b, jt.local_b - sims[bu].local_center));
    bundle.axis_a0.set_lane(lane, rotate(q_a, jt.local_axis_a));
    bundle.axis_b0.set_lane(lane, rotate(q_b, jt.local_axis_b));
    bundle.d_center.set_lane(lane, sims[bu].c - sims[au].c);
    bundle.q_a0.set(lane, q_a);
    bundle.q_b0.set(lane, q_b);
    bundle.rest.set(lane, jt.ref_q.conjugate());
    bundle.local_axis.set_lane(lane, jt.local_axis_a);
    bundle.length.0[lane] = jt.length;
    bundle.lower.0[lane] = jt.lower;
    bundle.upper.0[lane] = jt.upper;
    bundle.speed.0[lane] = jt.motor_speed;
    bundle.force.0[lane] = jt.max_motor_force * h;
    let spring = ContactSoftness::from_frequency(jt.hertz, jt.damping_ratio, h);
    bundle.spring_rate.0[lane] = spring.bias_rate;
    bundle.spring_mass.0[lane] = spring.mass_scale;
    bundle.spring_impulse.0[lane] = spring.impulse_scale;
}

pub fn prepare_joints(
    ws: &mut JointWorkspace,
    states: &[BodyState],
    sims: &[BodySim],
    joints: &[Joint],
    h: f32,
    soft: ContactSoftness,
) {
    if ws.joint_impulses.len() < joints.len() * JointSlot::COUNT {
        ws.resize_joint_impulses(joints.len());
    }
    group_joints(ws, states, joints);
    ws.joint_bundles.clear();
    let order_len = ws.joint_order.len();
    let mut k = 0usize;
    while k < order_len {
        let first = ws.joint_order[k];
        let mut bundle = JointBundle {
            joint_type: joints[first.joint as usize].joint_type,
            has_motor: (first.kind & JointKind::MOTOR) != 0,
            has_spring: (first.kind & JointKind::SPRING) != 0,
            has_limit: (first.kind & JointKind::LIMIT) != 0,
            ..JointBundle::default()
        };
        let mut lane = 0usize;
        while lane < LANES
            && k < order_len
            && ws.joint_order[k].level == first.level
            && ws.joint_order[k].kind == first.kind
        {
            let jid = ws.joint_order[k].joint;
            prepare_lane(
                &mut bundle,
                lane,
                jid,
                &joints[jid as usize],
                states,
                sims,
                h,
            );
            lane += 1;
            k += 1;
        }
        bundle.lanes = lane as i32;
        for empty in lane..LANES {
            bundle.a[empty] = bundle.a[0];
            bundle.b[empty] = bundle.b[0];
        }
        ws.joint_bundles.push(bundle);
    }
    let bundle_count = ws.joint_bundles.len();
    ws.wide_impulses.clear();
    ws.wide_impulses.resize(bundle_count * JointSlot::COUNT, F4::ZERO);
    for (k, bundle) in ws.joint_bundles.iter().enumerate() {
        for lane in 0..(bundle.lanes as usize) {
            let base = (bundle.joint[lane] as usize) * JointSlot::COUNT;
            for slot in 0..JointSlot::COUNT {
                ws.wide_impulses[k * JointSlot::COUNT + slot].0[lane] =
                    ws.joint_impulses[base + slot];
            }
        }
    }
    place_joints(ws, states, h, soft);
}

#[inline(always)]
fn place_bundle_from_pose(
    on: &mut JointBundle,
    dq_a: QuatW,
    dq_b: QuatW,
    dp_a: V3W,
    dp_b: V3W,
    out: &mut JointRows<'_>,
) {
    let zero = V3W::ZERO;
    let r_a = dq_a.rotate(on.r_a0);
    let r_b = dq_b.rotate(on.r_b0);
    let reach = on.d_center + dp_b - dp_a + r_b;
    let d = reach - r_a;
    let arm = d + r_a;
    let slides = matches!(on.joint_type, JointType::Slider | JointType::Wheel);
    on.arm_a = if slides { reach } else { r_a };
    on.arm_b = r_b;
    if on.joint_type == JointType::Hinge || slides {
        on.axis = dq_a.rotate(on.axis_a0);
        let (u1, u2) = tangent_basis_wide(on.axis);
        on.u1 = u1;
        on.u2 = u2;
    }
    match on.joint_type {
        JointType::Ball | JointType::Fixed => {}
        JointType::Distance => {
            let len = d.dot(d).sqrt();
            let n = V3W::new(d.x / len, d.y / len, d.z / len);
            on.axis = replace_v3w(n, zero, mask_lt(len, F4::splat(1e-12)));
            let line = replace_v3w(
                n,
                V3W::new(F4::ZERO, F4::ONE, F4::ZERO),
                mask_le(len, F4::splat(1e-6)),
            );
            let along = JointLine::new(on, line, r_a.cross(line), r_b.cross(line));
            if !on.has_spring && !on.has_limit {
                out.hold(JointSlot::LINEAR, along, len - on.length);
            }
            if on.has_spring {
                out.spring(on, along, len - on.length);
            }
            if on.has_limit {
                out.limit(on, along, len);
            }
        }
        JointType::Hinge => {
            if on.has_motor || on.has_spring || on.has_limit {
                let around = JointLine::new(on, zero, on.axis, on.axis);
                if on.has_motor {
                    out.drive(on, around);
                }
                if on.has_spring || on.has_limit {
                    let twist = (dq_a * on.q_a0).conjugate() * (dq_b * on.q_b0) * on.rest;
                    let angle = F4::splat(2.0) * arc(twist.v.dot(on.local_axis), twist.w, on.lanes);
                    if on.has_spring {
                        out.spring(on, around, angle);
                    }
                    if on.has_limit {
                        out.limit(on, around, angle);
                    }
                }
            }
        }
        JointType::Slider | JointType::Wheel => {
            if on.has_motor || on.has_spring || on.has_limit {
                let along = JointLine::new(on, on.axis, arm.cross(on.axis), r_b.cross(on.axis));
                let position = on.axis.dot(d);
                if on.has_motor {
                    let motor_line = if on.joint_type == JointType::Wheel {
                        JointLine::new(on, zero, on.axis, on.axis)
                    } else {
                        along
                    };
                    out.drive(on, motor_line);
                }
                if on.has_spring {
                    out.spring(on, along, position);
                }
                if on.has_limit {
                    out.limit(on, along, position);
                }
            }
        }
    }
    if matches!(on.joint_type, JointType::Hinge | JointType::Wheel) {
        let e = on.axis.cross(dq_b.rotate(on.axis_b0));
        out.hold(
            JointSlot::ANGULAR,
            JointLine::new(on, zero, on.u1, on.u1),
            on.u1.dot(e),
        );
        out.hold(
            JointSlot::ANGULAR + 1,
            JointLine::new(on, zero, on.u2, on.u2),
            on.u2.dot(e),
        );
    }
    let one = F4::ONE;
    let x = V3W::new(one, F4::ZERO, F4::ZERO);
    let y = V3W::new(F4::ZERO, one, F4::ZERO);
    let z = V3W::new(F4::ZERO, F4::ZERO, one);
    if matches!(on.joint_type, JointType::Fixed | JointType::Slider) {
        let q_a = dq_a * on.q_a0;
        let turn = q_a.conjugate() * (dq_b * on.q_b0) * on.rest;
        let back = mask_lt(turn.w, F4::ZERO);
        let v = replace_v3w(turn.v, -turn.v, back);
        let w = replace_f4(turn.w, -turn.w, back);
        let s = v.dot(v).sqrt();
        let angle = F4::splat(2.0) * arc(s, w, on.lanes);
        let e = q_a.rotate(replace_f4(angle / s, F4::splat(2.0), mask_lt(s, F4::splat(1e-7))) * v);
        out.hold(JointSlot::ANGULAR, JointLine::new(on, zero, x, x), e.x);
        out.hold(JointSlot::ANGULAR + 1, JointLine::new(on, zero, y, y), e.y);
        out.hold(JointSlot::ANGULAR + 2, JointLine::new(on, zero, z, z), e.z);
    }
    if slides {
        out.hold(
            JointSlot::LINEAR,
            JointLine::new(on, on.u1, arm.cross(on.u1), r_b.cross(on.u1)),
            on.u1.dot(d),
        );
        out.hold(
            JointSlot::LINEAR + 1,
            JointLine::new(on, on.u2, arm.cross(on.u2), r_b.cross(on.u2)),
            on.u2.dot(d),
        );
    } else if on.has_point() {
        out.hold(
            JointSlot::LINEAR,
            JointLine::new(
                on,
                x,
                V3W::new(F4::ZERO, r_a.z, -r_a.y),
                V3W::new(F4::ZERO, r_b.z, -r_b.y),
            ),
            d.x,
        );
        out.hold(
            JointSlot::LINEAR + 1,
            JointLine::new(
                on,
                y,
                V3W::new(-r_a.z, F4::ZERO, r_a.x),
                V3W::new(-r_b.z, F4::ZERO, r_b.x),
            ),
            d.y,
        );
        out.hold(
            JointSlot::LINEAR + 2,
            JointLine::new(
                on,
                z,
                V3W::new(r_a.y, -r_a.x, F4::ZERO),
                V3W::new(r_b.y, -r_b.x, F4::ZERO),
            ),
            d.z,
        );
    }
}

pub fn place_joints(ws: &mut JointWorkspace, states: &[BodyState], h: f32, soft: ContactSoftness) {
    ws.joint_rows.clear();
    let mut out = JointRows {
        rows: &mut ws.joint_rows,
        impulses: 0,
        soft,
        h,
    };
    for (k, bundle) in ws.joint_bundles.iter_mut().enumerate() {
        bundle.first_row = out.rows.len() as i32;
        out.impulses = k * JointSlot::COUNT;
        let a = bundle.a;
        let b = bundle.b;
        let dq_a = QuatW::from_rows(transpose4(
            states[a[0] as usize].dq,
            states[a[1] as usize].dq,
            states[a[2] as usize].dq,
            states[a[3] as usize].dq,
        ));
        let dq_b = QuatW::from_rows(transpose4(
            states[b[0] as usize].dq,
            states[b[1] as usize].dq,
            states[b[2] as usize].dq,
            states[b[3] as usize].dq,
        ));
        let (ax, ay, az, _) = transpose4(
            states[a[0] as usize].dp4,
            states[a[1] as usize].dp4,
            states[a[2] as usize].dp4,
            states[a[3] as usize].dp4,
        );
        let (bx, by, bz, _) = transpose4(
            states[b[0] as usize].dp4,
            states[b[1] as usize].dp4,
            states[b[2] as usize].dp4,
            states[b[3] as usize].dp4,
        );
        place_bundle_from_pose(
            bundle,
            dq_a,
            dq_b,
            V3W::new(ax, ay, az),
            V3W::new(bx, by, bz),
            &mut out,
        );
        bundle.end_row = out.rows.len() as i32;
    }
}

pub fn place_joints_atomic(
    ws: &mut JointWorkspace,
    states: &[AtomicBodyState],
    h: f32,
    soft: ContactSoftness,
) {
    ws.joint_rows.clear();
    let mut out = JointRows {
        rows: &mut ws.joint_rows,
        impulses: 0,
        soft,
        h,
    };
    for (k, bundle) in ws.joint_bundles.iter_mut().enumerate() {
        bundle.first_row = out.rows.len() as i32;
        out.impulses = k * JointSlot::COUNT;
        let a = bundle.a;
        let b = bundle.b;
        let dq_a = QuatW::from_rows(transpose4(
            states[a[0] as usize].dq.load(),
            states[a[1] as usize].dq.load(),
            states[a[2] as usize].dq.load(),
            states[a[3] as usize].dq.load(),
        ));
        let dq_b = QuatW::from_rows(transpose4(
            states[b[0] as usize].dq.load(),
            states[b[1] as usize].dq.load(),
            states[b[2] as usize].dq.load(),
            states[b[3] as usize].dq.load(),
        ));
        let (ax, ay, az, _) = transpose4(
            states[a[0] as usize].dp4.load(),
            states[a[1] as usize].dp4.load(),
            states[a[2] as usize].dp4.load(),
            states[a[3] as usize].dp4.load(),
        );
        let (bx, by, bz, _) = transpose4(
            states[b[0] as usize].dp4.load(),
            states[b[1] as usize].dp4.load(),
            states[b[2] as usize].dp4.load(),
            states[b[3] as usize].dp4.load(),
        );
        place_bundle_from_pose(
            bundle,
            dq_a,
            dq_b,
            V3W::new(ax, ay, az),
            V3W::new(bx, by, bz),
            &mut out,
        );
        bundle.end_row = out.rows.len() as i32;
    }
}

fn compute_warm_start_pushes(ws: &mut JointWorkspace) {
    let impulses = &ws.wide_impulses;
    for (k, bundle) in ws.joint_bundles.iter_mut().enumerate() {
        let i = k * JointSlot::COUNT;
        let axis = bundle.axis;
        let u1 = bundle.u1;
        let u2 = bundle.u2;
        let linear = V3W::new(impulses[i], impulses[i + 1], impulses[i + 2]);
        let angular = V3W::new(impulses[i + 3], impulses[i + 4], impulses[i + 5]);
        let axial = impulses[i + JointSlot::AXIAL];
        let lower = impulses[i + JointSlot::LOWER];
        let upper = impulses[i + JointSlot::UPPER];
        let spring = impulses[i + JointSlot::SPRING];
        let mut p = linear;
        let mut l = V3W::ZERO;
        match bundle.joint_type {
            JointType::Ball => {}
            JointType::Fixed => {
                l = angular;
            }
            JointType::Hinge => {
                l = angular.x * u1 + angular.y * u2 + (axial + lower - upper + spring) * axis;
            }
            JointType::Distance => {
                p = (linear.x + lower - upper + spring) * axis;
            }
            JointType::Slider => {
                p = linear.x * u1 + linear.y * u2 + (axial + lower - upper + spring) * axis;
                l = angular;
            }
            JointType::Wheel => {
                p = linear.x * u1 + linear.y * u2 + (lower - upper + spring) * axis;
                l = angular.x * u1 + angular.y * u2 + axial * axis;
            }
        }
        bundle.push_a = -bundle.m_a * p;
        bundle.turn_a = bundle.i_a * -(bundle.arm_a.cross(p) + l);
        bundle.push_b = bundle.m_b * p;
        bundle.turn_b = bundle.i_b * (bundle.arm_b.cross(p) + l);
    }
}

#[inline(always)]
fn push_velocities(
    states: &mut [BodyState],
    bodies: [i32; 4],
    mask: u32,
    linear: V3W,
    angular: V3W,
) {
    let (v0, v1, v2, v3) = transpose4(linear.x, linear.y, linear.z, F4::ZERO);
    let (w0, w1, w2, w3) = transpose4(angular.x, angular.y, angular.z, F4::ZERO);
    if (mask & 1) != 0 {
        let idx = bodies[0] as usize;
        states[idx].v4 += v0;
        states[idx].w4 += w0;
    }
    if (mask & 2) != 0 {
        let idx = bodies[1] as usize;
        states[idx].v4 += v1;
        states[idx].w4 += w1;
    }
    if (mask & 4) != 0 {
        let idx = bodies[2] as usize;
        states[idx].v4 += v2;
        states[idx].w4 += w2;
    }
    if (mask & 8) != 0 {
        let idx = bodies[3] as usize;
        states[idx].v4 += v3;
        states[idx].w4 += w3;
    }
}

#[inline(always)]
fn push_velocities_atomic(
    states: &[AtomicBodyState],
    bodies: [i32; 4],
    mask: u32,
    linear: V3W,
    angular: V3W,
) {
    let (v0, v1, v2, v3) = transpose4(linear.x, linear.y, linear.z, F4::ZERO);
    let (w0, w1, w2, w3) = transpose4(angular.x, angular.y, angular.z, F4::ZERO);
    if (mask & 1) != 0 {
        let s = &states[bodies[0] as usize];
        s.v4.store(s.v4.load() + v0);
        s.w4.store(s.w4.load() + w0);
    }
    if (mask & 2) != 0 {
        let s = &states[bodies[1] as usize];
        s.v4.store(s.v4.load() + v1);
        s.w4.store(s.w4.load() + w1);
    }
    if (mask & 4) != 0 {
        let s = &states[bodies[2] as usize];
        s.v4.store(s.v4.load() + v2);
        s.w4.store(s.w4.load() + w2);
    }
    if (mask & 8) != 0 {
        let s = &states[bodies[3] as usize];
        s.v4.store(s.v4.load() + v3);
        s.w4.store(s.w4.load() + w3);
    }
}

pub fn warm_start_joints(ws: &mut JointWorkspace, states: &mut [BodyState]) {
    compute_warm_start_pushes(ws);
    for bundle in &ws.joint_bundles {
        push_velocities(states, bundle.a, bundle.write_a, bundle.push_a, bundle.turn_a);
        push_velocities(states, bundle.b, bundle.write_b, bundle.push_b, bundle.turn_b);
    }
}

pub fn warm_start_joints_atomic(ws: &mut JointWorkspace, states: &[AtomicBodyState]) {
    compute_warm_start_pushes(ws);
    for bundle in &ws.joint_bundles {
        push_velocities_atomic(
            states,
            bundle.a,
            bundle.write_a,
            bundle.push_a,
            bundle.turn_a,
        );
        push_velocities_atomic(
            states,
            bundle.b,
            bundle.write_b,
            bundle.push_b,
            bundle.turn_b,
        );
    }
}

#[inline(always)]
fn solve_bundle_rows(
    bundle: &JointBundle,
    rows: &[JointRow],
    impulses: &mut [F4],
    vel_a: &mut crate::solver::VelW,
    vel_b: &mut crate::solver::VelW,
    use_bias: bool,
) {
    let m_a = bundle.m_a;
    let m_b = bundle.m_b;
    for row in &rows[(bundle.first_row as usize)..(bundle.end_row as usize)] {
        let line = row.line;
        let angular_a = row.angular_a;
        let angular_b = row.angular_b;
        let vx = vel_b.vx - vel_a.vx;
        let vy = vel_b.vy - vel_a.vy;
        let vz = vel_b.vz - vel_a.vz;
        let plane = line.x * vx + line.y * vy;
        let along = plane + line.z * vz;
        let turn_b = angular_b.x * vel_b.wx + angular_b.y * vel_b.wy + angular_b.z * vel_b.wz;
        let turn_a = angular_a.x * vel_a.wx + angular_a.y * vel_a.wy + angular_a.z * vel_a.wz;
        let gain = if use_bias { row.biased } else { row.relaxed };
        let old = impulses[row.impulse];
        let speed = along + turn_b - turn_a;
        let error = speed - row.target + gain.bias;
        let lambda = gain.gain * error - gain.decay * old;
        let next = (old + lambda).max(row.lower).min(row.upper);
        let applied = next - old;
        impulses[row.impulse] = next;
        let push_a = m_a * applied;
        let push_b = m_b * applied;
        vel_a.vx -= push_a * line.x;
        vel_a.vy -= push_a * line.y;
        vel_a.vz -= push_a * line.z;
        vel_b.vx += push_b * line.x;
        vel_b.vy += push_b * line.y;
        vel_b.vz += push_b * line.z;
        let response_a = row.response_a;
        let response_b = row.response_b;
        vel_a.wx -= applied * response_a.x;
        vel_a.wy -= applied * response_a.y;
        vel_a.wz -= applied * response_a.z;
        vel_b.wx += applied * response_b.x;
        vel_b.wy += applied * response_b.y;
        vel_b.wz += applied * response_b.z;
    }
}

pub fn solve_joints(ws: &mut JointWorkspace, states: &mut [BodyState], use_bias: bool) {
    let rows = &ws.joint_rows;
    let impulses = &mut ws.wide_impulses;
    for bundle in &ws.joint_bundles {
        let mut vel_a = gather_velocities(states, bundle.a);
        let mut vel_b = gather_velocities(states, bundle.b);
        solve_bundle_rows(bundle, rows, impulses, &mut vel_a, &mut vel_b, use_bias);
        scatter_velocities(states, bundle.a, bundle.write_a, vel_a);
        scatter_velocities(states, bundle.b, bundle.write_b, vel_b);
    }
}

pub fn solve_joints_atomic(ws: &mut JointWorkspace, states: &[AtomicBodyState], use_bias: bool) {
    let rows = &ws.joint_rows;
    let impulses = &mut ws.wide_impulses;
    for bundle in &ws.joint_bundles {
        let mut vel_a = gather_velocities_atomic(states, bundle.a);
        let mut vel_b = gather_velocities_atomic(states, bundle.b);
        solve_bundle_rows(bundle, rows, impulses, &mut vel_a, &mut vel_b, use_bias);
        scatter_velocities_atomic(states, bundle.a, bundle.write_a, vel_a);
        scatter_velocities_atomic(states, bundle.b, bundle.write_b, vel_b);
    }
}

pub fn store_joints(ws: &mut JointWorkspace) {
    for (k, bundle) in ws.joint_bundles.iter().enumerate() {
        for lane in 0..(bundle.lanes as usize) {
            let base = (bundle.joint[lane] as usize) * JointSlot::COUNT;
            for slot in 0..JointSlot::COUNT {
                ws.joint_impulses[base + slot] =
                    ws.wide_impulses[k * JointSlot::COUNT + slot].0[lane];
            }
        }
    }
}

#[inline(always)]
pub fn joint_impulse_magnitude(ws: &JointWorkspace, id: usize) -> f32 {
    let first = id * JointSlot::COUNT;
    if first + JointSlot::COUNT > ws.joint_impulses.len() {
        return 0.0;
    }
    let imp = &ws.joint_impulses;
    let linear = V3::new(imp[first], imp[first + 1], imp[first + 2]).len();
    let angular = V3::new(imp[first + 3], imp[first + 4], imp[first + 5]).len();
    let axial = imp[first + JointSlot::AXIAL].abs();
    let lower = imp[first + JointSlot::LOWER].abs();
    let upper = imp[first + JointSlot::UPPER].abs();
    let spring = imp[first + JointSlot::SPRING].abs();
    linear
        .max(angular)
        .max(axial)
        .max(lower)
        .max(upper)
        .max(spring)
}
