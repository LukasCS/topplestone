//! Builds the example contraptions and writes them as the files of `pack/contraptions`.
//! `cargo run --release -p tp_contraption --example write_pack`

#[path = "../tests/common/mod.rs"]
mod common;

use common::{G, Lab, rigs};
use glam::IVec3;
use std::path::Path;

fn main() {
    let packs = std::env::args().nth(1).unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/pack").into());
    let build: [(&str, fn(&mut Lab)); 6] = [
        ("gate", |l| drop(rigs::gate(l, 40, 40))),
        ("windmill", |l| drop(rigs::windmill(l, 40, 40))),
        ("crane", |l| drop(rigs::crane(l, 40, 40))),
        ("wrecking_ball", |l| drop(rigs::wrecking_ball(l, 40, 40))),
        ("cart", |l| drop(rigs::cart(l, 40, 40))),
        ("mine_cart", |l| drop(rigs::mine_cart(l, 16, 16, 14, 8))),
    ];
    for (name, f) in build {
        let mut l = Lab::new(IVec3::new(128, 128, 128));
        f(&mut l);
        let s = l.m.copy(&l.w, &l.t, &l.bodies, IVec3::new(0, G, 0), IVec3::splat(128)).unwrap();
        let files = s.save(Path::new(&packs), "contraptions", name, &l.t, l.m.defs(), true).unwrap();
        println!("{name}: {} voxels, size {}, {} files", s.cells.len(), s.size, files.len());
    }
}
