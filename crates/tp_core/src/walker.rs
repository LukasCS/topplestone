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
    /// Written by `move_box`: unit vector away from the ground, in world metres.
    #[serde(with = "up_in_saves")]
    pub up: Vec3,
}

/// Saves of the first version hold one of six directions at this place. They stay readable,
/// and an island save still looks the same.
mod up_in_saves {
    use crate::Down;
    use glam::Vec3;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// The first six are `Down`, in its order.
    #[derive(Serialize, Deserialize)]
    enum Saved {
        NegX,
        PosX,
        NegY,
        PosY,
        NegZ,
        PosZ,
        Free(Vec3),
    }

    pub fn serialize<S: Serializer>(up: &Vec3, s: S) -> Result<S::Ok, S::Error> {
        let saved = match Down::ALL.into_iter().find(|d| d.up() == *up) {
            Some(Down::NegX) => Saved::NegX,
            Some(Down::PosX) => Saved::PosX,
            Some(Down::NegY) => Saved::NegY,
            Some(Down::PosY) => Saved::PosY,
            Some(Down::NegZ) => Saved::NegZ,
            Some(Down::PosZ) => Saved::PosZ,
            None => Saved::Free(*up),
        };
        saved.serialize(s)
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<Vec3, D::Error> {
        Ok(match Saved::deserialize(d)? {
            Saved::NegX => Down::NegX.up(),
            Saved::PosX => Down::PosX.up(),
            Saved::NegY => Down::NegY.up(),
            Saved::PosY => Down::PosY.up(),
            Saved::NegZ => Down::NegZ.up(),
            Saved::PosZ => Down::PosZ.up(),
            // A damaged file must not give a walker without a direction.
            Saved::Free(up) => up.try_normalize().unwrap_or(Vec3::Y),
        })
    }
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
            up: Vec3::Y,
        }
    }

    /// Eye height of the player above the feet, in metres.
    pub const EYE: f32 = 1.62;

    pub fn eye(&self) -> Vec3 {
        self.pos + self.up * Self::EYE
    }

    /// Middle of the box.
    pub fn center(&self) -> Vec3 {
        self.pos + self.up * (self.height * 0.5)
    }

    /// The one of the six directions that is nearest to down, for code that still works along
    /// the axes of a straight world. Right on the island, not on the planet.
    pub fn grid_down(&self) -> Down {
        Down::below(self.up)
    }
}

/// The signature of `tp_physics::move_box`. Crates that must not depend on the physics
/// crate (creatures) take the function as an argument. `wish` is the wanted speed in
/// metres per second.
pub type MoveFn = fn(&VoxelGrid, &MatTable, &mut Walker, wish: Vec3, dt: f32);
