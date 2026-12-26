use glam::{IVec3, UVec3};

/// How safe each 1 m block is, for a box of leaves near the player.
/// `tp_break` fills it, `tp_sim` hands it out, `tp_render` colours the picture with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SupportView {
    pub min_leaf: IVec3,
    /// At most 32 x 32 x 32 leaves.
    pub size: UVec3,
    /// One byte per leaf, order x + size.x * (z + size.z * y).
    /// 0 = safe (green), 254 = at the limit (red), 255 = nothing to show.
    pub levels: Vec<u8>,
}

impl SupportView {
    pub const NOTHING: u8 = 255;
    pub const LIMIT: u8 = 254;
    pub const MAX_SIZE: u32 = 32;

    /// 255 outside the box.
    pub fn level(&self, leaf: IVec3) -> u8 {
        let p = leaf - self.min_leaf;
        let s = self.size.as_ivec3();
        if p.cmplt(IVec3::ZERO).any() || p.cmpge(s).any() {
            return Self::NOTHING;
        }
        let i = p.x + s.x * (p.z + s.z * p.y);
        self.levels.get(i as usize).copied().unwrap_or(Self::NOTHING)
    }
}
