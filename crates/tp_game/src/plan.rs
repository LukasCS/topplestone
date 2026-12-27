//! Where a block or a whole wall would go, and how safely it would stand. Changes nothing.

use bevy::math::{IVec3, Vec3};
use tp_core::{BlockShape, Down, Hit, Mat, SupportView, VOXEL_M, VoxelGrid, WorldInfo, WorldShape, voxel_corner};
use tp_sim::{Aim, Sim, Target};

/// Longest edge of a stroke, in blocks.
pub const MAX_STROKE: i32 = 32;

/// The free voxel in front of what the player looks at, and the side that he looks at.
pub fn free_voxel(sim: &Sim, aim: &Aim, eye: Vec3, look: Vec3) -> Option<(IVec3, IVec3)> {
    let (at, normal) = match aim.target {
        Target::World(_) if aim.hit.normal != IVec3::ZERO => (aim.hit.before(), aim.hit.normal),
        // In front of a loose piece: the world does not know its sides.
        Target::Body(..) => {
            let at = sim.world().info().voxel_at(eye + look * (aim.hit.distance - 0.1));
            (at, -sim.world().down_at(at).step())
        }
        _ => return None,
    };
    // On the planet the voxel in front can belong to the next face: its true address counts.
    let (at, turn) = sim.world().info().canon_turned(at)?;
    sim.world().contains(at).then(|| (at, turn.dir(normal)))
}

/// A grid with these voxels of the world and the place where it lies exactly on them. On the
/// planet it is bent like the ground there. Used for previews, so nothing has to be true yet.
pub fn grid_of(info: &WorldInfo, voxels: impl Iterator<Item = (IVec3, Mat)>) -> Option<(VoxelGrid, Vec3)> {
    let mut all: Vec<(IVec3, Mat)> = voxels.filter_map(|(v, m)| Some((info.canon(v)?, m))).collect();
    if let WorldShape::Planet(shape) = &info.shape {
        let mut leaves: Vec<IVec3> = all.iter().map(|v| v.0 >> 2).collect();
        leaves.sort_unstable_by_key(|l| l.to_array());
        leaves.dedup();
        let (patch, size) = shape.patch_around(leaves.iter().copied())?;
        let mut g = VoxelGrid::patch(patch, (size + 1) / 2);
        for (v, m) in all {
            if let Some((v, _)) = patch.from_home(v) {
                g.set(v, m);
            }
        }
        return Some((g, patch.home_point().as_vec3()));
    }
    let first = all.first()?.0;
    let (lo, hi) = all.iter().fold((first, first), |b, v| (b.0.min(v.0), b.1.max(v.0)));
    let mut g = VoxelGrid::for_voxels(hi - lo + 1);
    all.drain(..).for_each(|(v, m)| {
        g.set(v - lo, m);
    });
    Some((g, voxel_corner(lo)))
}

/// `turn` for `BlockShape::mask`. The back of a stair points away from the player, plus the
/// quarter turns that he chose. Under a ceiling, and on the upper half of a wall, low shapes
/// hang at the top of their block.
pub fn turn_for(shape: BlockShape, look: Vec3, hit: &Hit, point: Vec3, down: Down, quarter: u8, tip: u8) -> u8 {
    let [a, b] = down.sides();
    let (x, z) = (look.dot(a.as_vec3()), look.dot(b.as_vec3()));
    let facing = if z.abs() >= x.abs() { if z >= 0.0 { 0 } else { 2 } } else if x >= 0.0 { 1 } else { 3 };
    let up = -down.step();
    let from_below = hit.normal == -up;
    let high = down.height(point).rem_euclid(1.0) >= 0.5;
    let low_shape = matches!(shape, BlockShape::Slab | BlockShape::Step | BlockShape::Wedge);
    let hangs = low_shape && tip == 0 && (from_below || hit.normal.dot(up) == 0 && high);
    if hangs {
        // `mask` turns first and tips over after that, around the x axis: so z changes its side.
        return 4 + (6 - (facing + quarter) % 4) % 4;
    }
    // Slopes seen from below keep the turn that the player sees.
    tip % 6 * 4 + (facing + quarter) % 4
}

/// Which way a stroke grows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub from: IVec3,
    /// The stroke lies in the plane across this axis (0 = x, 1 = y, 2 = z).
    pub across: usize,
    pub to: IVec3,
    /// How its blocks are turned. Fixed at the start, or they would flip on the way.
    pub turn: u8,
}

impl Stroke {
    /// Starts at one block. On a floor it grows into a floor, on a wall into a wall.
    pub fn new(leaf: IVec3, normal: IVec3, turn: u8) -> Stroke {
        let across = (0..3).find(|&k| normal[k] != 0).unwrap_or(1);
        Stroke { from: leaf, across, to: leaf, turn }
    }

    pub fn other_plane(&mut self) {
        self.across = (self.across + 1) % 3;
        self.to = self.from;
    }

    pub fn is_floor(&self, down: Down) -> bool {
        self.across == down.axis()
    }

    /// Follows the view: the far corner is where the view meets the plane. A plane of the planet
    /// is bent, so the view is followed in small steps, on both kinds of world.
    pub fn follow(&mut self, info: &WorldInfo, eye: Vec3, look: Vec3) {
        let at = |t: f32| (info.address(eye + look * t) / 4.0).as_vec3();
        let plane = self.from[self.across] as f32 + 0.5;
        let gap = |t: f32| at(t)[self.across] - plane;
        let mut last = (0.0, gap(0.0));
        let mut found = None;
        for k in 1..=160 {
            let t = k as f32 * 0.5;
            let now = gap(t);
            // On another face of the planet the numbers jump: that is no crossing.
            if last.1 * now <= 0.0 && (last.1 - now).abs() < 4.0 {
                found = Some((last, t));
                break;
            }
            last = (t, now);
        }
        let Some(((mut a, side), mut b)) = found else { return };
        for _ in 0..12 {
            let middle = (a + b) * 0.5;
            if gap(middle) * side > 0.0 { a = middle } else { b = middle }
        }
        let p = at(b).floor().as_ivec3();
        if (p - self.from).abs().max_element() > MAX_STROKE * 4 {
            return;
        }
        let most = IVec3::splat(MAX_STROKE - 1);
        self.to = p.clamp(self.from - most, self.from + most);
        self.to[self.across] = self.from[self.across];
    }

    pub fn lo(&self) -> IVec3 {
        self.from.min(self.to)
    }

    pub fn hi(&self) -> IVec3 {
        self.from.max(self.to)
    }

    pub fn size(&self) -> IVec3 {
        self.hi() - self.lo() + 1
    }
}

/// How safe every block of a box would be, x first, then z, then y: 0 = safe, 254 = at the
/// limit, 255 = it would fall. The rules of the simulation decide in the end; this follows
/// the same idea: standing on a block costs nothing, hanging at one costs one metre of reach.
pub fn levels(sim: &Sim, lo: IVec3, hi: IVec3, shape: BlockShape, turn: u8, mat: Mat) -> Vec<u8> {
    let size = hi - lo + 1;
    let (w, t) = (sim.world(), sim.mats());
    let index = |v: IVec3| (v.x + size.x * (v.z + size.z * v.y)) as usize;
    let inside = |v: IVec3| v.cmpge(IVec3::ZERO).all() && v.cmplt(size).all();
    let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    let mut out = vec![SupportView::NOTHING; size.element_product().max(0) as usize];
    let mut list = Vec::new();
    for y in 0..size.y {
        for z in 0..size.z {
            for x in 0..size.x {
                let v = IVec3::new(x, y, z);
                let leaf = lo + v;
                // Most blocks of a wall touch nothing yet.
                let touches = w.leaf_mask(leaf) != 0 || sides.iter().any(|s| w.leaf_mask(leaf + *s) != 0);
                if touches {
                    let level = sim.preview_level(leaf, shape, turn, mat);
                    if level != SupportView::NOTHING {
                        out[index(v)] = level;
                        list.push(v);
                    }
                }
            }
        }
    }
    let step = 254 / (t.get(mat).reach as i32).max(1);
    while let Some(v) = list.pop() {
        let here = out[index(v)] as i32;
        let up = -w.down_at((lo + v) * 4).step();
        for s in sides {
            let n = v + s;
            if !inside(n) {
                continue;
            }
            let level = here + if s == up { 0 } else { step };
            if level <= 254 && level < out[index(n)] as i32 {
                out[index(n)] = level as u8;
                list.push(n);
            }
        }
    }
    out
}

/// Does the view pass close to this point?
pub fn looks_at(eye: Vec3, look: Vec3, p: Vec3, near: f32) -> bool {
    let along = (p - eye).dot(look);
    along > 0.0 && (eye + look * along).distance(p) < near
}

/// The view and the point that it meets, counted along the grid at this voxel. Blocks are turned
/// by the grid, and on the planet the grid lies another way at each place.
pub fn along(info: &WorldInfo, v: IVec3, look: Vec3, point: Vec3) -> (Vec3, Vec3) {
    let look = tp_sim::along_grid(info, v, look).normalize_or(look);
    (look, info.address(point).as_vec3() * VOXEL_M)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tp_sim::scenes::Robot;
    use tp_sim::{Landmarks, PackSet, SimConfig, WorldSize};

    pub fn flat() -> Robot {
        let packs = PackSet::builtin();
        let w = tp_core::testkit::flat(&packs.mats, tp_core::glam::UVec3::splat(32), 32);
        let marks = Landmarks { player: Vec3::new(32.0, 8.0, 32.0), ..Landmarks::default() };
        Robot::with(Sim::with_world(SimConfig::island(1, WorldSize::Test), packs, w, marks))
    }

    #[test]
    fn game_stroke_follows_the_view() {
        let info = *VoxelGrid::for_voxels(IVec3::splat(64)).info();
        let mut s = Stroke::new(IVec3::new(10, 8, 10), IVec3::Y, 0);
        let eye = Vec3::new(10.5, 10.5, 5.5);
        s.follow(&info, eye, (Vec3::new(14.5, 8.5, 12.5) - eye).normalize());
        assert_eq!((s.lo(), s.hi()), (IVec3::new(10, 8, 10), IVec3::new(14, 8, 12)));
        // Looking at the sky keeps the last corner.
        s.follow(&info, eye, Vec3::Y);
        assert_eq!(s.hi(), IVec3::new(14, 8, 12));
        s.other_plane();
        assert_eq!((s.across, s.size()), (2, IVec3::ONE));
        s.follow(&info, eye, (Vec3::new(500.0, 100.0, 10.5) - eye).normalize());
        assert!(s.size().max_element() <= MAX_STROKE);
    }

    /// On each face of the planet a stroke ends under the crosshair, and its preview lies where
    /// the world will have the blocks.
    #[test]
    fn game_stroke_on_the_planet() {
        let shape = tp_sim::PlanetSize::Test.shape();
        let info = *VoxelGrid::planet(shape).info();
        for face in 0..6 {
            let n = shape.face / 2;
            let home = |x: i32, z: i32| shape.atlas(face, IVec3::new(n + x, shape.natural_sea() + 8, n + z)) >> 2;
            let from = home(4, 4);
            let up = info.up_at(info.center(from * 4));
            let to = home(24, 12);
            let eye = info.center(from * 4) + up * 4.0;
            let mut s = Stroke::new(from, IVec3::Y, 0);
            let end = (info.center(to * 4 + 1) + info.center(to * 4 + 2)) * 0.5;
            s.follow(&info, eye, (end - eye).normalize());
            assert_eq!((s.lo(), s.hi()), (from.min(to), from.max(to)), "face {face}");
            let v = to * 4 + IVec3::new(3, 0, 2);
            let (g, at) = grid_of(&info, [(v, Mat::RUBBLE), (from * 4, Mat::RUBBLE)].into_iter()).unwrap();
            assert_eq!(g.solid_count(), 2);
            let near = |p: Vec3| g.filled().any(|f| (at + g.info().center(f.0)).distance(p) < 0.01);
            assert!(near(info.center(v)) && near(info.center(from * 4)), "face {face}");
        }
    }

    #[test]
    fn game_levels_agree_with_the_rules() {
        let mut r = flat();
        let stone = r.mat("stone");
        // A wall on the ground is safe everywhere.
        let (lo, hi) = (IVec3::new(30, 8, 36), IVec3::new(35, 12, 36));
        assert!(levels(&r.sim, lo, hi, BlockShape::Cube, 0, stone).iter().all(|l| *l == 0));
        // A beam from a post: stone reaches 6 m, the seventh block would fall.
        let post = tp_sim::Command::Fill {
            min: IVec3::new(28, 8, 36),
            max: IVec3::new(28, 10, 36),
            shape: BlockShape::Cube,
            turn: 0,
            mat: stone,
        };
        r.act(&[post]);
        r.wait(0.5);
        let (lo, hi) = (IVec3::new(29, 10, 36), IVec3::new(35, 10, 36));
        let l = levels(&r.sim, lo, hi, BlockShape::Cube, 0, stone);
        assert!(l[..6].windows(2).all(|w| w[0] < w[1]) && l[5] < 255, "{l:?}");
        assert_eq!(l[6], 255, "{l:?}");
        // The simulation says the same.
        r.act(&[tp_sim::Command::Fill { min: lo, max: hi, shape: BlockShape::Cube, turn: 0, mat: stone }]);
        r.wait(1.0);
        let there = |x: i32| r.sim.world().leaf_mask(IVec3::new(x, 10, 36)) != 0;
        assert!((29..35).all(there) && !there(35));
    }

    #[test]
    fn game_stairs_face_the_player() {
        let hit = Hit { voxel: IVec3::ZERO, normal: IVec3::Y, distance: 1.0, mat: Mat::RUBBLE };
        for look in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            for (normal, tip) in [(IVec3::Y, 0), (IVec3::NEG_Y, 1)] {
                let turn = turn_for(BlockShape::Step, look, &Hit { normal, ..hit }, Vec3::ZERO, Down::NegY, 0, 0);
                assert_eq!(turn / 4, tip);
                let g = crate::models::shaped(BlockShape::Step, turn, Mat::RUBBLE);
                // The full half lies behind, seen from the player.
                let mut middle = Vec3::ZERO;
                g.filled().for_each(|(v, _)| middle += v.as_vec3() - 1.5);
                assert!(middle.dot(look) > 1.0, "{look} tip {tip}");
            }
        }
    }
}
