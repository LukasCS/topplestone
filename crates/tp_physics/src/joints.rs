//! Joints between bodies, or between a body and the world: hinges, wheels, ropes, rails.
//!
//! A body with a joint never appears in `PhysOut::rested`, so it is not stamped. When one of
//! its bodies is removed, a joint ends, and `PhysOut::ended` names it after the next step.

use crate::{Bodies, STEP};
use glam::{Quat, Vec3};
use rapier3d::prelude::*;
use std::collections::BTreeMap;
use tp_core::{BodyId, Joint, JointEnd, JointId, JointKind, JointPlace, JointState, Motor};

struct Live {
    joint: Joint,
    handle: ImpulseJointHandle,
}

#[derive(Default)]
pub(crate) struct Joints {
    next: u32,
    all: BTreeMap<JointId, Live>,
    /// A body that never moves, for joints with the world.
    world: Option<RigidBodyHandle>,
    pub ended: Vec<JointId>,
}

impl Joints {
    pub fn of(&self, id: BodyId) -> impl Iterator<Item = JointId> + '_ {
        self.all.iter().filter(move |(_, l)| l.joint.holds(id)).map(|(&j, _)| j)
    }
}

trait Holds {
    fn holds(&self, id: BodyId) -> bool;
}

impl Holds for Joint {
    fn holds(&self, id: BodyId) -> bool {
        self.second == id || self.first == JointEnd::Body(id)
    }
}

fn free_axis(k: &JointKind) -> Option<JointAxis> {
    match k {
        JointKind::Pivot { .. } => Some(JointAxis::AngX),
        JointKind::Slide { .. } => Some(JointAxis::LinX),
        _ => None,
    }
}

fn set_motor(g: &mut GenericJoint, kind: &JointKind, motor: Option<Motor>) {
    let Some(axis) = free_axis(kind) else { return };
    let Motor { speed, strength } = motor.unwrap_or(Motor { speed: 0.0, strength: 0.0 });
    g.set_motor_model(axis, MotorModel::ForceBased);
    // The factor is how hard it pulls for each unit of missing speed.
    g.set_motor_velocity(axis, speed, strength.max(0.0) * 4.0);
    g.set_motor_max_force(axis, strength.max(0.0));
}

impl Bodies {
    /// Describes a joint at the place where both ends are now: `at` and `axis` in the world.
    /// The pose of this moment has the angle or the way 0. Keep the result for saving; it
    /// stays right when the bodies move. `None` = a body does not exist.
    pub fn joint_here(
        &self,
        first: JointEnd,
        second: BodyId,
        at: Vec3,
        axis: Vec3,
        kind: JointKind,
    ) -> Option<Joint> {
        let turn = Quat::from_rotation_arc(Vec3::X, axis.try_normalize()?);
        let on = |(pos, rot): (Vec3, Quat)| {
            let back = rot.inverse();
            JointPlace { at: back * (at - pos), turn: (back * turn).normalize() }
        };
        let on_first = match first {
            JointEnd::World => JointPlace { at, turn },
            JointEnd::Body(id) if self.contains(id) && id != second => on(self.pose(id)),
            JointEnd::Body(_) => return None,
        };
        self.contains(second).then(|| Joint {
            first,
            second,
            on_first,
            on_second: on(self.pose(second)),
            kind,
            motor: None,
            touch: false,
        })
    }

    /// `None` = a body does not exist or a number is not finite.
    pub fn add_joint(&mut self, j: Joint) -> Option<JointId> {
        let frame = |p: &JointPlace| {
            let ok = p.at.is_finite() && p.turn.is_finite() && p.turn.length_squared() > 0.1;
            ok.then(|| Pose::from_parts(p.at, p.turn.normalize()))
        };
        let (on_first, on_second) = (frame(&j.on_first)?, frame(&j.on_second)?);
        let second = self.all.get(&j.second)?.rb;
        let first = match j.first {
            JointEnd::Body(id) if id == j.second => return None,
            JointEnd::Body(id) => self.all.get(&id)?.rb,
            JointEnd::World => {
                let p = &mut self.p;
                *self.joints.world.get_or_insert_with(|| p.insert_body(RigidBodyBuilder::fixed()))
            }
        };
        let mut g = match j.kind {
            JointKind::Pivot { .. } => GenericJoint::new(JointAxesMask::LOCKED_REVOLUTE_AXES),
            JointKind::Slide { .. } => GenericJoint::new(JointAxesMask::LOCKED_PRISMATIC_AXES),
            JointKind::Rope { length } => RopeJoint::new(length.max(0.05)).data,
            JointKind::Ball => GenericJoint::new(JointAxesMask::LOCKED_SPHERICAL_AXES),
            JointKind::Fixed => GenericJoint::new(JointAxesMask::LOCKED_FIXED_AXES),
        };
        g.set_local_frame1(on_first);
        g.set_local_frame2(on_second);
        g.set_contacts_enabled(j.touch);
        if let (Some(axis), JointKind::Pivot { limits } | JointKind::Slide { limits }) =
            (free_axis(&j.kind), j.kind)
            && let Some([lo, hi]) = limits
        {
            g.set_limits(axis, [lo.min(hi), hi.max(lo)]);
        }
        if j.motor.is_some() {
            set_motor(&mut g, &j.kind, j.motor);
        }
        let handle = self.p.insert_impulse_joint(first, second, g);
        self.joints.next += 1;
        let id = JointId(self.joints.next);
        self.joints.all.insert(id, Live { joint: j, handle });
        for b in [Some(j.second), body_of(j.first)].into_iter().flatten() {
            let _ = self.rigid_mut(b);
        }
        Some(id)
    }

    /// Lets go. Both bodies wake up. Gives the description back, for example to save it.
    pub fn remove_joint(&mut self, id: JointId) -> Option<Joint> {
        let l = self.joints.all.remove(&id)?;
        self.p.remove_impulse_joint(l.handle);
        for b in [Some(l.joint.second), body_of(l.joint.first)].into_iter().flatten() {
            let _ = self.rigid_mut(b);
        }
        Some(l.joint)
    }

    pub fn joint(&self, id: JointId) -> Option<&Joint> {
        self.joints.all.get(&id).map(|l| &l.joint)
    }

    /// All joints in rising order.
    pub fn joints(&self) -> impl Iterator<Item = (JointId, &Joint)> {
        self.joints.all.iter().map(|(&id, l)| (id, &l.joint))
    }

    pub fn joints_of(&self, id: BodyId) -> Vec<JointId> {
        self.joints.of(id).collect()
    }

    /// Changes speed and strength of a pivot or a rail. `None` = it moves freely.
    pub fn set_motor(&mut self, id: JointId, motor: Option<Motor>) {
        let Some(l) = self.joints.all.get_mut(&id) else { return };
        if l.joint.motor == motor {
            return;
        }
        l.joint.motor = motor;
        let second = l.joint.second;
        if let Some(j) = self.p.impulse_joints.get_mut(l.handle, true) {
            set_motor(&mut j.data, &l.joint.kind, motor);
        }
        let _ = self.rigid_mut(second);
    }

    /// Changes the length of a rope: a winch.
    pub fn set_rope(&mut self, id: JointId, length: f32) {
        let Some(l) = self.joints.all.get_mut(&id) else { return };
        let JointKind::Rope { length: old } = &mut l.joint.kind else { return };
        if !length.is_finite() || *old == length.max(0.05) {
            return;
        }
        *old = length.max(0.05);
        let (new, second) = (*old, l.joint.second);
        if let Some(j) = self.p.impulse_joints.get_mut(l.handle, true) {
            j.data.set_limits(JointAxis::LinX, [0.0, new]);
        }
        let _ = self.rigid_mut(second);
    }

    pub fn joint_state(&self, id: JointId) -> Option<JointState> {
        let l = self.joints.all.get(&id)?;
        let place = |end: JointEnd, p: &JointPlace| {
            let (pos, rot) = match end {
                JointEnd::World => (Vec3::ZERO, Quat::IDENTITY),
                JointEnd::Body(b) => self.pose(b),
            };
            (pos + rot * p.at, rot * p.turn)
        };
        let (a, ra) = place(l.joint.first, &l.joint.on_first);
        let (b, rb) = place(JointEnd::Body(l.joint.second), &l.joint.on_second);
        let value = match l.joint.kind {
            JointKind::Pivot { .. } => {
                let q = ra.inverse() * rb;
                let angle = 2.0 * q.x.atan2(q.w);
                (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
            }
            JointKind::Slide { .. } => (ra.inverse() * (b - a)).x,
            _ => a.distance(b),
        };
        // rapier keeps the push of the last of its small steps, not of the whole step.
        let parts = self.p.integration_parameters.num_solver_iterations as f32;
        let load = self.p.impulse_joints.get(l.handle).map_or(0.0, |j| {
            let i = &j.impulses;
            Vec3::new(i[0], i[1], i[2]).length() * parts / STEP
        });
        Some(JointState { value, load })
    }

    /// Ends the joints of a body that is about to go.
    pub(crate) fn end_joints(&mut self, id: BodyId) {
        for j in self.joints_of(id) {
            self.remove_joint(j);
            self.joints.ended.push(j);
        }
    }
}

fn body_of(e: JointEnd) -> Option<BodyId> {
    match e {
        JointEnd::World => None,
        JointEnd::Body(b) => Some(b),
    }
}
