//! Where a block or a whole wall would go, and how safely it would stand. Changes nothing.

use bevy::math::{IVec3, Vec3};
use tp_core::{BlockShape, Down, Hit, Mat, SupportView, VOXEL_M, voxel_at};
use tp_sim::{Aim, Sim, Target};

/// Longest edge of a stroke, in blocks.
pub const MAX_STROKE: i32 = 32;

/// The free voxel in front of what the player looks at, and the side that he looks at.
pub fn free_voxel(sim: &Sim, aim: &Aim, eye: Vec3, look: Vec3) -> Option<(IVec3, IVec3)> {
    let (at, normal) = match aim.target {
        Target::World(_) if aim.hit.normal != IVec3::ZERO => (aim.hit.before(), aim.hit.normal),
        // In front of a loose piece: the world does not know its sides.
        Target::Body(..) => {
            let at = voxel_at(eye + look * (aim.hit.distance - 0.1));
            (at, -sim.world().down_at(at).step())
        }
        _ => return None,
    };
    sim.world().contains(at).then_some((at, normal))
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

    /// Follows the view: the far corner is where the view meets the plane.
    pub fn follow(&mut self, eye: Vec3, look: Vec3) {
        let plane = self.from[self.across] as f32 + 0.5;
        let toward = look[self.across];
        let t = (plane - eye[self.across]) / toward;
        if toward.abs() < 1e-4 || !(0.0..80.0).contains(&t) {
            return;
        }
        let p = (eye + look * t).floor().as_ivec3();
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

/// Middle of the free voxel, for things that are put down.
pub fn middle(v: IVec3) -> Vec3 {
    (v.as_vec3() + 0.5) * VOXEL_M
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
        let cfg = SimConfig { size: WorldSize::Test, ..SimConfig::default() };
        Robot::with(Sim::with_world(cfg, packs, w, marks))
    }

    #[test]
    fn game_stroke_follows_the_view() {
        let mut s = Stroke::new(IVec3::new(10, 8, 10), IVec3::Y, 0);
        let eye = Vec3::new(10.5, 10.5, 5.5);
        s.follow(eye, (Vec3::new(14.5, 8.5, 12.5) - eye).normalize());
        assert_eq!((s.lo(), s.hi()), (IVec3::new(10, 8, 10), IVec3::new(14, 8, 12)));
        // Looking at the sky keeps the last corner.
        s.follow(eye, Vec3::Y);
        assert_eq!(s.hi(), IVec3::new(14, 8, 12));
        s.other_plane();
        assert_eq!((s.across, s.size()), (2, IVec3::ONE));
        s.follow(eye, (Vec3::new(500.0, 100.0, 10.5) - eye).normalize());
        assert!(s.size().max_element() <= MAX_STROKE);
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
