use crate::types::*;
use glam::Vec3;

/// The door between scripts and the game. Scripts only look through it; everything they change
/// comes back as an [`Action`].
///
/// Material numbers go from 0 (air) to `mat_count() - 1` and stay the same while the game runs.
pub trait ScriptWorld {
    fn mat_count(&self) -> u16;
    /// Finds a material by its full name, "core:stone".
    fn mat_id(&self, key: &str) -> Option<u16>;
    fn mat_key(&self, id: u16) -> Option<&str>;
    /// Blocks movement and rays.
    fn is_solid(&self, id: u16) -> bool;
    /// The material at a point. Air outside of the world.
    fn mat_at(&self, p: Vec3) -> u16;
    /// Unit vector toward the ground.
    fn down_at(&self, p: Vec3) -> Vec3;

    /// A frame for building at this point, lined up with the voxels there as well as possible.
    /// Its voxel (0, 0, 0) is the world voxel that contains `p`: where the frame does not lie
    /// along the grid, at least the middles of these two are the same.
    fn frame_at(&self, p: Vec3) -> Frame;

    fn player(&self) -> Option<PlayerInfo>;

    /// Creatures around a point, the nearest first.
    fn creatures(&self, at: Vec3, radius: f32) -> Vec<CreatureInfo>;

    /// Fills `out` with the materials of a box, in the order of [`index`]. Override it if the
    /// world can do it faster than one point at a time.
    fn read_box(&self, frame: &Frame, size: [u32; 3], out: &mut Vec<u16>) {
        out.clear();
        for y in 0..size[1] {
            for z in 0..size[2] {
                out.extend((0..size[0]).map(|x| self.mat_at(frame.middle(x, y, z))));
            }
        }
    }

    /// First solid voxel along a ray. Override it if the world has an exact one: this one takes
    /// steps of a fifth of a voxel and can miss a corner.
    fn ray(&self, from: Vec3, dir: Vec3, max: f32) -> Option<RayHit> {
        let step = VOXEL_M / 5.0;
        for i in 0..=(max / step) as u32 {
            let at = from + dir * (i as f32 * step);
            let mat = self.mat_at(at);
            if !self.is_solid(mat) {
                continue;
            }
            // The side it came through: the open one that was crossed last.
            let f = self.frame_at(at);
            let inside = f.voxels(at) - 0.5;
            let back = |n: Vec3| {
                let local = Vec3::new(n.dot(f.side), n.dot(f.up), n.dot(f.front));
                (0.5 - inside.dot(local)) / -n.dot(dir)
            };
            let normal = [f.side, -f.side, f.up, -f.up, f.front, -f.front]
                .into_iter()
                .filter(|&n| n.dot(dir) < -1e-6 && !self.is_solid(self.mat_at(at + n * VOXEL_M)))
                .min_by(|&a, &b| back(a).total_cmp(&back(b)))
                .unwrap_or(-dir);
            return Some(RayHit { at, normal, mat });
        }
        None
    }
}
