use crate::Mat;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// What a blast does. Packs describe these in `items.toml`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Effect {
    /// Metres.
    pub radius: f32,
    /// A voxel breaks if `power * (1 - distance / radius)` is above its toughness.
    pub power: f32,
    pub sets_fire: bool,
    pub puts_out_fire: bool,
    /// Every voxel of the first material inside the radius becomes the second.
    pub convert: Vec<(Mat, Mat)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Blast {
    /// Centre in metres.
    pub at: Vec3,
    pub effect: Effect,
}

/// Damage at one contact point. Every voxel whose middle is inside the radius and
/// whose toughness is below the power breaks. Power does not get weaker with distance.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crush {
    /// Metres, in the space of the grid that is damaged.
    pub at: Vec3,
    pub radius_voxels: f32,
    pub power: f32,
}

impl Crush {
    /// Impact rule of design chapter 6.5: radius = cube root of (energy / 20,000 J), at most 4.
    /// `None` when not even one voxel would be reached.
    pub fn from_energy(at: Vec3, joule: f32) -> Option<Crush> {
        let radius_voxels = (joule.max(0.0) / 20_000.0).cbrt().min(4.0);
        (radius_voxels >= 0.5).then_some(Crush { at, radius_voxels, power: 20.0 * radius_voxels })
    }
}
