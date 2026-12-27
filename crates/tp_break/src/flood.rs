use crate::bits::{at_or_above, cross, dir_of, fill_resting};
use crate::leafmap::LeafMap;
use crate::near::Near;
use crate::reader::Reader;
use glam::IVec3;
use tp_core::Down;

#[derive(Copy, Clone, Debug)]
struct Item {
    leaf: IVec3,
    /// Reached from a neighbour in any direction: only solids take part.
    touched: u64,
    /// Reached from something directly above: grains take part too, because they carry.
    rested_on: u64,
    /// Look again at everything already seen here: the world has changed.
    again: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// It reached bedrock, a place in `stop`, or more leaves than allowed.
    Stopped,
    /// Everything it can reach was seen, and none of it is bedrock.
    Closed,
    /// Out of budget.
    Unfinished,
}

/// A search through everything that could hold a start voxel: solids lead to the solids that
/// touch them, and everything leads down to what it rests on. Low places come first, because
/// bedrock is there. With a floor there is no way to it; then high places come first, because
/// that is where a hill is already known. If it ends without bedrock, nothing that it saw is held.
#[derive(Clone, Debug)]
pub struct Flood {
    pub seen: LeafMap,
    pub down: Down,
    /// Voxel layers below this one do not take part.
    floor: Option<i32>,
    /// It went through a grain. Then not every solid it saw is connected to the start.
    pub crossed: bool,
    // One list per height, in the order of the search.
    queue: Vec<Vec<Item>>,
    lowest: usize,
    waiting: usize,
    pub size: IVec3,
}

impl Flood {
    pub fn new(size_leaves: IVec3) -> Flood {
        Flood {
            seen: LeafMap::new(IVec3::ZERO, size_leaves),
            down: Down::NegY,
            floor: None,
            crossed: false,
            queue: Vec::new(),
            lowest: 0,
            waiting: 0,
            size: size_leaves,
        }
    }

    pub fn start(&mut self, leaf: IVec3, bits: u64, down: Down, floor: Option<i32>) {
        self.seen.clear();
        self.queue.iter_mut().for_each(Vec::clear);
        self.queue.resize(self.size[down.axis()] as usize, Vec::new());
        self.lowest = self.queue.len();
        self.waiting = 0;
        self.down = down;
        self.floor = floor;
        self.crossed = false;
        self.push(Item { leaf, touched: bits, rested_on: 0, again: false });
    }

    fn push(&mut self, item: Item) {
        if item.leaf.cmplt(IVec3::ZERO).any() || item.leaf.cmpge(self.size).any() {
            return;
        }
        let layer = self.down.layer(item.leaf);
        let height = if layer < 0 || dir_of(self.down) & 1 == 1 {
            layer + self.queue.len() as i32 - 1
        } else {
            layer
        } as usize;
        let height = if self.floor.is_some() { self.queue.len() - 1 - height } else { height };
        self.queue[height].push(item);
        self.lowest = self.lowest.min(height);
        self.waiting += 1;
    }

    /// Voxels of this leaf or next to it changed while the search waits.
    pub fn look_again(&mut self, near: Near, leaf: IVec3) {
        for n in std::iter::once(leaf).chain((0..6).map(|d| near.next(leaf, d).0)) {
            if self.seen.get(n) != 0 {
                self.push(Item { leaf: n, touched: 0, rested_on: 0, again: true });
            }
        }
    }

    /// `gone` are voxels that already belong to a loose part. Every visited leaf costs 1 of
    /// the budget.
    pub fn run(
        &mut self,
        r: &Reader,
        gone: &LeafMap,
        stop: &LeafMap,
        max_leaves: u32,
        budget: &mut u32,
    ) -> End {
        let down = dir_of(self.down);
        while self.waiting > 0 {
            let Some(item) = self.queue[self.lowest].pop() else {
                self.lowest += 1;
                continue;
            };
            self.waiting -= 1;
            let leaf = item.leaf;
            let old = self.seen.get(leaf);
            if !item.again && (item.touched | item.rested_on) & !old == 0 {
                continue;
            }
            let cell = r.cell(leaf);
            let part = self.floor.map_or(u64::MAX, |f| at_or_above(leaf, self.down, f));
            let s = cell.solid & part & !gone.get(leaf);
            let g = cell.grain & part;
            let seed = item.touched & s | item.rested_on & (s | g);
            if !item.again && seed & !old == 0 {
                continue;
            }
            if *budget == 0 {
                self.push(item);
                return End::Unfinished;
            }
            *budget -= 1;
            let v = fill_resting(seed | old, s, g, down);
            self.crossed |= v & g != 0;
            self.seen.set(leaf, v);
            if v & cell.anchor != 0 || v & s & stop.get(leaf) != 0 || self.seen.leaves() > max_leaves {
                return End::Stopped;
            }
            let fresh = if item.again { v } else { v & !old };
            for d in 0..6 {
                let touched = cross(fresh & s, d);
                let rested_on = if d == down { cross(fresh, d) } else { 0 };
                if touched | rested_on == 0 {
                    continue;
                }
                let (next, turn) = r.near.next(leaf, d);
                let touched = turn.mask(touched);
                if (touched | rested_on) & !self.seen.get(next) != 0 {
                    self.push(Item { leaf: next, touched, rested_on, again: false });
                }
            }
        }
        End::Closed
    }

    /// The solids that were seen and still exist.
    pub fn solids<'a>(
        &'a self,
        r: &'a Reader,
        gone: &'a LeafMap,
    ) -> impl Iterator<Item = (IVec3, u64)> + 'a {
        self.seen.iter().filter_map(move |(leaf, mask)| {
            let m = mask & r.cell(leaf).solid & !gone.get(leaf);
            (m != 0).then_some((leaf, m))
        })
    }
}
