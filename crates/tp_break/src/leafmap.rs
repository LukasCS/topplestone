use glam::IVec3;

/// Leaves in one page: 8 x 8 x 8, the size of a chunk.
const PAGE: usize = 512;
/// Pages whose numbers lie in one table: 8 x 8 x 8 pages.
const TABLE: usize = 512;

/// One 64-bit mask per leaf for a box of leaves. Only touched parts use memory, reading and
/// writing take a few steps, and the order of [`LeafMap::iter`] is always the same.
///
/// A map for the large planet (130 million leaves) starts with 16 KB: the numbers of the pages
/// lie in tables that are made when a leaf near them is written for the first time.
#[derive(Clone, Debug, Default)]
pub struct LeafMap {
    origin: IVec3, // in pages
    size: IVec3,   // in pages
    /// Number of the table for each 8 x 8 x 8 pages plus one, 0 = no table.
    top: Vec<u32>,
    /// Page number plus one, 0 = no page.
    table: Vec<u32>,
    pages: Vec<u64>,
    /// The place in `table` and the position of every page, in the order of the first writing.
    used: Vec<(u32, IVec3)>,
    leaves: u32,
}

impl LeafMap {
    /// For the leaves from `lo` up to, but not including, `hi`.
    pub fn new(lo: IVec3, hi: IVec3) -> LeafMap {
        let origin: IVec3 = lo >> 3;
        let pages_hi: IVec3 = (hi + 7) >> 3;
        let size = (pages_hi - origin).max(IVec3::ZERO);
        let tables: IVec3 = (size + 7) >> 3;
        LeafMap {
            origin,
            size,
            top: vec![0; tables.element_product() as usize],
            ..LeafMap::default()
        }
    }

    /// Place in `top`, place in the table, place in the page.
    #[inline]
    fn slot(&self, leaf: IVec3) -> Option<(usize, usize, usize)> {
        let page: IVec3 = leaf >> 3;
        let p = page - self.origin;
        let s = self.size;
        let ok = (p.x as u32) < s.x as u32 && (p.y as u32) < s.y as u32 && (p.z as u32) < s.z as u32;
        let inside = |v: IVec3| {
            let q: IVec3 = v & 7;
            (q.x + 8 * q.z + 64 * q.y) as usize
        };
        ok.then(|| {
            let (t, n): (IVec3, IVec3) = (p >> 3, (s + 7) >> 3);
            ((t.x + n.x * (t.z + n.z * t.y)) as usize, inside(p), inside(leaf))
        })
    }

    /// 0 for leaves that were never written or lie outside the box.
    #[inline]
    pub fn get(&self, leaf: IVec3) -> u64 {
        let Some((top, t, i)) = self.slot(leaf) else { return 0 };
        match self.top[top] {
            0 => 0,
            n => match self.table[(n as usize - 1) * TABLE + t] {
                0 => 0,
                page => self.pages[(page as usize - 1) * PAGE + i],
            },
        }
    }

    pub fn set(&mut self, leaf: IVec3, mask: u64) {
        let Some((top, t, i)) = self.slot(leaf) else { return };
        if self.top[top] == 0 {
            if mask == 0 {
                return;
            }
            self.table.resize(self.table.len() + TABLE, 0);
            self.top[top] = (self.table.len() / TABLE) as u32;
        }
        let t = (self.top[top] as usize - 1) * TABLE + t;
        if self.table[t] == 0 {
            if mask == 0 {
                return;
            }
            self.used.push((t as u32, leaf >> 3));
            self.table[t] = self.used.len() as u32;
            if self.pages.len() < self.used.len() * PAGE {
                self.pages.resize(self.used.len() * PAGE, 0);
            }
        }
        let p = &mut self.pages[(self.table[t] as usize - 1) * PAGE + i];
        self.leaves = self.leaves + (mask != 0) as u32 - (*p != 0) as u32;
        *p = mask;
    }

    pub fn add(&mut self, leaf: IVec3, mask: u64) {
        self.set(leaf, self.get(leaf) | mask);
    }

    pub fn add_all(&mut self, other: &LeafMap) {
        for (leaf, mask) in other.iter() {
            self.add(leaf, mask);
        }
    }

    /// An empty map for a whole world. Takes the memory of `old` if it fits.
    pub fn reuse(old: &mut LeafMap, size_leaves: IVec3) -> LeafMap {
        let mut m = std::mem::take(old);
        if m.origin != IVec3::ZERO || m.size != (size_leaves + 7) >> 3 {
            return LeafMap::new(IVec3::ZERO, size_leaves);
        }
        m.clear();
        m
    }

    /// Number of leaves that are not empty.
    pub fn leaves(&self) -> u32 {
        self.leaves
    }

    /// Empties the map and keeps its memory.
    pub fn clear(&mut self) {
        for &(t, _) in &self.used {
            self.table[t as usize] = 0;
        }
        self.pages[..self.used.len() * PAGE].fill(0);
        self.used.clear();
        self.leaves = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = (IVec3, u64)> + '_ {
        self.used.iter().enumerate().flat_map(move |(n, &(_, page))| {
            self.pages[n * PAGE..(n + 1) * PAGE].iter().enumerate().filter(|p| *p.1 != 0).map(
                move |(i, &mask)| {
                    let i = i as i32;
                    (page * 8 + IVec3::new(i & 7, i >> 6, i >> 3 & 7), mask)
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leafmap_works() {
        let mut m = LeafMap::new(IVec3::new(-3, 0, 5), IVec3::new(20, 9, 30));
        let places = [IVec3::new(-3, 0, 5), IVec3::new(19, 8, 29), IVec3::new(4, 4, 9)];
        for round in 1..3 {
            for (i, &p) in places.iter().enumerate() {
                m.add(p, round << i);
                m.add(p, 1 << 63);
            }
            assert_eq!(m.leaves(), 3);
            let all: Vec<_> = m.iter().collect();
            assert_eq!(all.len(), 3);
            for (i, &p) in places.iter().enumerate() {
                assert_eq!(all[i], (p, round << i | 1 << 63));
                assert_eq!(m.get(p), round << i | 1 << 63);
            }
            m.set(places[0], 0);
            assert_eq!(m.leaves(), 2);
            m.clear();
            assert_eq!((m.leaves(), m.iter().count(), m.get(places[1])), (0, 0, 0));
        }
        assert_eq!(m.get(IVec3::splat(1000)), 0);
    }
}
