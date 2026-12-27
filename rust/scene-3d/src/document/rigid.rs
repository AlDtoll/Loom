use super::*;
use crate::tree::rigid::{Form, Spec};
use loom_physics::math::{Quat, V3};
use loom_physics::world_types::{BodyDef, BodyType, ShapeDef};

impl Record<'_> {
    pub(super) fn collision_bits(self) -> (u32, u32) {
        let bits = |name, fallback| {
            self.get(name)
                .and_then(|v| self.values.double(v))
                .filter(|n| n.is_finite())
                .map_or(fallback, |n| n as u32)
        };
        if !self.boolean("collide", true) {
            (0, 0)
        } else {
            (bits("category", 1), bits("mask", u32::MAX))
        }
    }
    pub(super) fn rigid(self, node: Node, trust: Trust) -> Option<Spec> {
        if self.text("kind") != Some("mesh") {
            return None;
        }
        let r = Record::new(self.values, self.get("body")?);
        let kind = r.text("type")?;
        let body_type = match kind {
            "static" | "sensor" => BodyType::Static,
            "kinematic" => BodyType::Kinematic,
            "dynamic" | "custom" | "breakable" | "vehicle" => BodyType::Dynamic,
            _ => return None,
        };
        let form = match r.text("shape").or_else(|| self.text("shape")) {
            Some("sphere") => Form::Sphere,
            Some("capsule") => Form::Capsule,
            Some("cylinder") => Form::Cylinder,
            _ => Form::Box,
        };
        let mut body = BodyDef::new(body_type, V3::ZERO, Quat::IDENTITY);
        body.linear_velocity =
            V3::from_array(r.vector("velocity", [0.; 3]).map(|v| v.clamp(-400., 400.)));
        body.angular_velocity = V3::from_array(
            r.vector("spin", [0.; 3])
                .map(|v| v.clamp(-36000., 36000.) * (PI / 180.)),
        );
        body.linear_damping = r.float("linearDamping", 0.).clamp(0., 100.);
        body.angular_damping = r.float("angularDamping", 0.05).clamp(0., 100.);
        body.gravity_scale = r.float("gravityScale", 1.).clamp(-100., 100.);
        body.bullet = r.boolean("bullet", false);
        body.fixed_rotation = r.boolean("fixedRotation", false);
        let (density, friction, restitution) = match r.text("material") {
            Some("rubber") => (1.1, 0.85, 0.78),
            Some("ice") => (0.92, 0.025, 0.08),
            Some("wood") => (0.65, 0.55, 0.22),
            Some("metal") => (7.8, 0.35, 0.15),
            Some("jelly") => (1., 0.75, 0.05),
            _ => (1., 0.6, 0.),
        };
        let mut shape = ShapeDef::new(
            r.float("density", density).clamp(0.001, 1000.),
            r.float("friction", friction).clamp(0., 10.),
            r.float("restitution", restitution)
                .clamp(0., trust.body_limits().max_restitution),
            kind == "sensor" || r.boolean("sensor", false),
            r.boolean("events", false),
        );
        (shape.category, shape.mask) = r.collision_bits();
        Some(Spec {
            body,
            shape,
            form,
            pose: node.pose,
            size: node.size,
        })
    }
}
