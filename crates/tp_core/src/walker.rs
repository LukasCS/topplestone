use crate::{Down, MatTable, VoxelGrid};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// A box that walks: the player or a creature. Moved only by `tp_physics::move_box`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walker {
    /// Middle of the bottom of the box (the feet), in metres.
    pub pos: Vec3,
    /// Real speed in metres per second. `move_box` writes it.
    pub vel: Vec3,
    /// Edge of the square base, in metres.
    pub width: f32,
    pub height: f32,
    /// Highest step it climbs without jumping, in metres.
    pub step: f32,
    /// Upward speed of a jump, in metres per second.
    pub jump_speed: f32,
    /// Metres per second squared.
    pub gravity: f32,
    /// No gravity; `wish` then also moves up and down.
    pub flying: bool,
    /// The caller sets this to ask for a jump. `move_box` clears it.
    pub jump: bool,
    /// Written by `move_box`.
    pub on_ground: bool,
    /// Written by `move_box`: 0 = dry, 1 = fully under water or sea.
    pub wet: f32,
    /// Written by `move_box`: speed lost against a wall in this step, in metres per second.
    pub bumped: f32,
    /// Written by `move_box`.
    pub down: Down,
}

impl Walker {
    /// 0.6 x 0.6 x 1.8 m, jumps 1.25 m at 20 m/s² gravity (v = sqrt(2 * 20 * 1.25)).
    pub fn player(pos: Vec3) -> Walker {
        Walker {
            pos,
            vel: Vec3::ZERO,
            width: 0.6,
            height: 1.8,
            step: 0.5,
            jump_speed: 7.0711,
            gravity: 20.0,
            flying: false,
            jump: false,
            on_ground: false,
            wet: 0.0,
            bumped: 0.0,
            down: Down::NegY,
        }
    }

    /// Eye height of the player above the feet, in metres.
    pub const EYE: f32 = 1.62;

    pub fn eye(&self) -> Vec3 {
        self.pos + self.down.up() * Self::EYE
    }

    /// Middle of the box.
    pub fn center(&self) -> Vec3 {
        self.pos + self.down.up() * (self.height * 0.5)
    }
}

/// The signature of `tp_physics::move_box`. Crates that must not depend on the physics
/// crate (creatures) take the function as an argument. `wish` is the wanted speed in
/// metres per second.
pub type MoveFn = fn(&VoxelGrid, &MatTable, &mut Walker, wish: Vec3, dt: f32);
