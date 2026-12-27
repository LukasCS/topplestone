//! Which voxels come loose and what a blast or an impact breaks (design chapters 6.1 to 6.5, 7.1).
//!
//! Three rules run after every edit, in this order:
//! 1. **Cut:** what is no longer connected to bedrock falls. Voxel exact.
//! 2. **Balance:** what stands on too little footing falls toward the side that was cut.
//! 3. **Reach:** each material hangs out only so many blocks from its support.
//!
//! Agreed with the other crates:
//! - Only solids can become loose. Grains (sand) carry what rests on them, but they never
//!   hold anything from the side or from above, and they fall by the rules of `tp_cells`.
//!   Liquids and air hold nothing.
//! - Nothing here changes the world, except `take_out`.
//!
//! - Every leaf (1 m block) that this crate hands out has its true address. On the planet the
//!   functions also understand addresses beside a face. There the lowest block takes the place
//!   of bedrock: it holds everything that is connected to it, but it can be broken.
//!
//! How the rules read in detail:
//! - Balance runs only where voxels lost their footing. Placing a block never tips anything,
//!   because the preview of the builder shows only Reach. A quake is the exception.
//! - A block that *rests* on another one takes over its span and never breaks because of its
//!   own reach. Reach limits only what hangs from the side or from above. So a carpet or a
//!   lamp may lie at the end of a long wooden deck.
//! - `grip` counts for a full block. A block with fewer voxels needs less, at least one
//!   touching pair. So a single chiselled voxel can stand.
//! - Adding voxels never makes a "just held" block fall. Removing voxels that touch it does.
//!   Parts that fall away count as removed too, so an overhang or a cave roof that was larger
//!   than allowed comes down as a whole, up to the length that the material can hold.

mod balance;
mod bits;
mod blast;
#[cfg(test)]
mod checks;
mod flood;
mod leafmap;
mod near;
mod parts;
mod reader;
mod rules;
mod spans;

pub use balance::HILL_LEAVES;
pub use blast::MAX_BLAST_M;

use glam::{IVec3, UVec3, Vec3};
use reader::Reader;
use serde::{Deserialize, Serialize};
use spans::{Infos, Mood, Spans};
use tp_core::{
    Blast, Caps, Cause, Change, Crush, Edits, Mat, MatTable, Piece, SupportView, VoxelGrid,
};

/// How much work one call of [`after_edit`] may do.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Leaves the searches of Cut and Balance may visit. One balance check is never stopped in
    /// the middle, so a call can visit up to `HILL_LEAVES` more.
    pub leaves: u32,
    /// Blocks the reach rule may update.
    pub spans: u32,
}

impl From<Caps> for Budget {
    fn from(c: Caps) -> Budget {
        Budget { leaves: c.leaves_per_tick, spans: c.spans_per_tick }
    }
}

impl Default for Budget {
    fn default() -> Self {
        Caps::here().into()
    }
}

/// The mood of the ground. While a quake runs, near its centre reach is one third lower
/// (rounded down) and the outline of the balance rule is 2 voxels smaller.
#[derive(Copy, Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Quake {
    #[default]
    Calm,
    Shaking { center: Vec3, radius: f32 },
}

/// A part that lost its support but is still in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Loose {
    /// The leaf (1 m block) and which of its voxels belong to the part,
    /// in the bit order of `VoxelGrid::leaf_mask`. Each leaf appears once.
    pub leaves: Vec<(IVec3, u64)>,
    pub cause: Cause,
}

impl Loose {
    pub fn count(&self) -> u32 {
        self.leaves.iter().map(|l| l.1.count_ones()).sum()
    }

    /// All voxels of the part, in world voxels.
    pub fn voxels(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.leaves
            .iter()
            .flat_map(|&(leaf, mask)| bits::each(mask).map(move |b| bits::voxel(leaf, b)))
    }
}

/// The span of every 1 m block (rule 3), plus everything the rules must remember between
/// two ticks: searches that ran out of budget and blocks that count as "just held".
#[derive(Clone, Debug, Default)]
pub struct ReachMap {
    spans: Spans,
    waiting: rules::Waiting,
}

impl ReachMap {
    /// Reads the whole world. Blocks without enough support count as "just held",
    /// so a new or loaded world stays quiet until somebody edits it. Do not save a world
    /// while the map is [`ReachMap::busy`]: a part that was about to fall would hang for ever.
    pub fn new(w: &VoxelGrid, t: &MatTable) -> ReachMap {
        let r = Reader::new(w, t);
        ReachMap {
            spans: Spans::read(&mut Infos::new(&r), Mood::default()),
            waiting: rules::Waiting::default(),
        }
    }

    fn is_for(&self, w: &VoxelGrid) -> bool {
        self.spans.size == w.size_leaves() && self.spans.near == near::Near::of(w.info())
    }

    /// Call this instead of `after_edit` for voxels that a landed body wrote into the world.
    /// They become "just held" and no rule runs on them until the next edit near them.
    pub fn settle(&mut self, w: &VoxelGrid, t: &MatTable, landed: &[Change]) {
        let r = Reader::new(w, t);
        if !self.is_for(w) {
            *self = ReachMap::new(w, t);
        }
        for c in landed.iter().filter(|c| w.contains(c.at) && w.get(c.at) == c.new) {
            if !r.is_solid(c.new) && !r.is_grain(c.new) {
                continue;
            }
            let Some(at) = w.info().canon(c.at) else { continue };
            let leaf = at >> 2;
            if r.is_solid(c.new) {
                self.spans.pin(leaf);
            }
            match self.waiting.landed.last_mut() {
                Some(l) if l.0 == leaf => l.1 |= bits::bit(at),
                _ => self.waiting.landed.push((leaf, bits::bit(at))),
            }
        }
    }

    /// Material values changed (hot reload). Nothing falls because of it, but searches that
    /// were still running go on.
    pub fn refresh(&mut self, w: &VoxelGrid, t: &MatTable) {
        let r = Reader::new(w, t);
        self.spans = Spans::read(&mut Infos::new(&r), self.spans.mood);
    }

    /// True while unfinished work waits for the next call of `after_edit`.
    pub fn busy(&self) -> bool {
        self.waiting.any() || self.spans.busy()
    }

    /// The span of a block: how many blocks it is away from its support. 0 = rests on the
    /// ground. `None` = no solids, or not held. If the solids of a block are in several
    /// parts that do not touch, the worst one counts.
    pub fn span(&self, leaf: IVec3) -> Option<u8> {
        self.spans.worst(self.spans.near.canon(leaf).0)
    }

    /// How safe a block is, or would be if it were placed now: 0 = safe, 254 = at the limit,
    /// 255 = it would fall. For the preview of the builder. Voxels of `mask` that are already
    /// taken by solids or grains are left out.
    pub fn level_if_placed(&self, w: &VoxelGrid, t: &MatTable, leaf: IVec3, mask: u64, m: Mat) -> u8 {
        if !self.is_for(w) {
            return 0;
        }
        let r = Reader::new(w, t);
        let (leaf, turn) = r.near.canon(leaf);
        let mask = turn.mask(mask);
        self.spans.level_with(&mut Infos::new(&r), leaf, mask, m)
    }

    /// Safety colours for a box of blocks, each edge at most 32.
    pub fn view(&self, w: &VoxelGrid, t: &MatTable, min_leaf: IVec3, size: UVec3) -> SupportView {
        let size = size.min(UVec3::splat(SupportView::MAX_SIZE));
        let r = Reader::new(w, t);
        let mut infos = Infos::new(&r);
        let mut levels = Vec::with_capacity(size.element_product() as usize);
        let s = size.as_ivec3();
        for y in 0..s.y {
            for z in 0..s.z {
                for x in 0..s.x {
                    let leaf = min_leaf + IVec3::new(x, y, z);
                    levels.push(if self.is_for(w) {
                        self.spans.view_level(&mut infos, r.near.canon(leaf).0)
                    } else {
                        SupportView::NOTHING
                    });
                }
            }
        }
        SupportView { min_leaf, size, levels }
    }
}

/// Runs the rules Cut, Balance and Reach after the edits `e` are in the world.
/// Call it once per world tick, also with empty edits, so that waiting work continues.
///
/// Every returned part is ready to become a body: at most `Caps::MAX_BODY_VOXELS` voxels and
/// at most `Caps::MAX_BODY_AXIS` voxels long. Parts below `Caps::MIN_BODY_VOXELS` are
/// returned too; the caller turns them into crumbs. Parts never overlap. The parts are still
/// in the world: the caller must use `take_out` on each of them in the same tick. The next
/// call knows about that by itself; the edits of `take_out` may be in its `e` or not.
///
/// The cause is `Cut`, `Balance` or `Reach`. This function cannot know that a blast or an
/// impact made the edit; the caller may write that into `Loose::cause`.
pub fn after_edit(
    w: &VoxelGrid,
    t: &MatTable,
    reach: &mut ReachMap,
    e: &Edits,
    b: Budget,
    mood: Quake,
) -> Vec<Loose> {
    let mood = Mood(mood);
    if !reach.is_for(w) {
        *reach = ReachMap::new(w, t);
    }
    if e.is_empty() && !reach.busy() && mood == reach.spans.mood {
        return Vec::new();
    }
    let r = Reader::new(w, t);
    rules::run(&r, &mut reach.spans, &mut reach.waiting, e, b, mood)
}

/// Plans what a blast changes in a grid: broken voxels and converted materials. Nothing is
/// changed yet. Fire (`sets_fire`, `puts_out_fire`) is done by `tp_cells`, pushes by the
/// simulation. For a body, give the centre in the body's own space. The radius is at most
/// [`MAX_BLAST_M`]. Bedrock and Hearts are never broken or converted.
pub fn blast(w: &VoxelGrid, t: &MatTable, b: &Blast) -> Vec<Change> {
    blast::blast(w, t, b)
}

/// Plans what one hard contact breaks in a grid (world or body, `c.at` in its own space).
pub fn crush(g: &VoxelGrid, t: &MatTable, c: &Crush) -> Vec<Change> {
    blast::crush(g, t, c)
}

/// Cuts a loose part out of the world. `burning` of the piece stays empty; the simulation
/// moves the fire over with `tp_cells::take_fire`.
pub fn take_out(w: &mut VoxelGrid, l: &Loose, e: &mut Edits) -> Piece {
    parts::take_out(w, l, e)
}

/// Splits a body into its connected parts (through faces). No ground is involved.
/// `origin` is the place of each part inside `g`. One part means the body is still whole; it
/// then keeps its grid and has the origin zero. Otherwise the largest part comes first and
/// every grid is tight. An empty grid gives no parts.
/// Parts that break the size limits of a body are cut further. The cause is `Impact`.
pub fn split(g: &VoxelGrid) -> Vec<Piece> {
    parts::split(g)
}
