use glam::IVec3;

/// Leaves in one page: 8 x 8 x 8, the size of a chunk.
const PAGE: usize = 512;

/// One 64-bit mask per leaf for a box of leaves. Only touched parts use memory, reading and
/// writing take a few steps, and the order of [`LeafMap::iter`] is always the same.
#[derive(Clone, Debug, Default)]
pub struct LeafMap {
    origin: IVec3, // in pages
    size: IVec3,   // in pages
    /// Page number plus one, 0 = no page.
    table: Vec<u32>,
    pages: Vec<u64>,
    used: Vec<u32>,
    leaves: u32,
}

impl LeafMap {
    /// For the leaves from `lo` up to, but not including, `hi`.
    pub fn new(lo: IVec3, hi: IVec3) -> LeafMap {
        let origin: IVec3 = lo >> 3;
        let pages_hi: IVec3 = (hi + 7) >> 3;
        let size = (pages_hi - origin).max(IVec3::ZERO);
        LeafMap {
            origin,
            size,
            table: vec![0; size.element_product() as usize],
            ..LeafMap::default()
        }
    }

    #[inline]
    fn slot(&self, leaf: IVec3) -> Option<(usize, usize)> {
        let page: IVec3 = leaf >> 3;
        let p = page - self.origin;
        let s = self.size;
        let ok = (p.x as u32) < s.x as u32 && (p.y as u32) < s.y as u32 && (p.z as u32) < s.z as u32;
        let q: IVec3 = leaf & 7;
        ok.then(|| ((p.x + s.x * (p.z + s.z * p.y)) as usize, (q.x + 8 * q.z + 64 * q.y) as usize))
    }

    /// 0 for leaves that were never written or lie outside the box.
    #[inline]
    pub fn get(&self, leaf: IVec3) -> u64 {
        match self.slot(leaf) {
            Some((t, i)) if self.table[t] != 0 => {
                self.pages[(self.table[t] as usize - 1) * PAGE + i]
            }
            _ => 0,
        }
    }

    pub fn set(&mut self, leaf: IVec3, mask: u64) {
        let Some((t, i)) = self.slot(leaf) else { return };
        if self.table[t] == 0 {
            if mask == 0 {
                return;
            }
            self.used.push(t as u32);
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
        for &t in &self.used {
            self.table[t as usize] = 0;
        }
        self.pages[..self.used.len() * PAGE].fill(0);
        self.used.clear();
        self.leaves = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = (IVec3, u64)> + '_ {
        self.used.iter().enumerate().flat_map(move |(n, &t)| {
            let (t, s) = (t as i32, self.size);
            let page = IVec3::new(t % s.x, t / (s.x * s.z), t / s.x % s.z) + self.origin;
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
