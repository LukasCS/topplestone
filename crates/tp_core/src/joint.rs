use crate::BodyId;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Number of a live joint. Numbers are never used twice in one run.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JointId(pub u32);

/// What a joint holds on to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JointEnd {
    /// A fixed place in the world. Physics does not look whether the voxels there still
    /// exist: whoever made the joint removes it when they break.
    World,
    Body(BodyId),
}

/// How the second end can move against the first one. The axis is x of the joint's place.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum JointKind {
    /// Turns around the axis: hinge, windmill, wheel. `limits` = lowest and highest angle in
    /// radians against the pose at the start.
    Pivot { limits: Option<[f32; 2]> },
    /// Slides along the axis: rail, lift. `limits` in metres.
    Slide { limits: Option<[f32; 2]> },
    /// The two places are never further apart than this. Turning is free.
    Rope { length: f32 },
    /// The two places stay together. Turning is free: a hanging lamp.
    Ball,
    /// Nothing moves.
    Fixed,
}

/// Turns or slides by its own strength.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motor {
    /// Radians or metres per second.
    pub speed: f32,
    /// The most it can do: newton metres or newton.
    pub strength: f32,
}

/// A place with a direction on one end: position and turn in the own metres of a body, or in
/// world metres for [`JointEnd::World`]. The axis of the joint is `turn * Vec3::X`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointPlace {
    pub at: Vec3,
    pub turn: Quat,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub first: JointEnd,
    pub second: BodyId,
    pub on_first: JointPlace,
    pub on_second: JointPlace,
    pub kind: JointKind,
    pub motor: Option<Motor>,
    /// Do the two ends hit each other? False for a wheel in its own frame.
    pub touch: bool,
}

/// How a joint stands now.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct JointState {
    /// Pivot: angle in radians, from -pi to pi. Slide: metres. Rope: distance in metres.
    pub value: f32,
    /// Force in newton that the joint carried in the last step. A strong hit shows up here,
    /// so whoever owns the joint can let it break.
    pub load: f32,
}
