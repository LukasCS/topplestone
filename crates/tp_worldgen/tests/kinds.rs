//! World kinds: which world a save belongs to, and a start place on each planet.

use glam::Vec3;
use tp_core::testkit;
use tp_data::PackSet;
use tp_worldgen::{PlanetSize, WorldKind, generate_world};

#[test]
fn gen_kinds_have_their_own_size() {
    for k in WorldKind::all() {
        assert_eq!(WorldKind::of_bricks(k.bricks()), Some(k));
    }
}

#[test]
fn gen_planet_start_stands_on_the_ground() {
    let packs = PackSet { mats: testkit::materials(), ..PackSet::default() };
    for size in [PlanetSize::Small, PlanetSize::Test] {
        let (w, marks) = generate_world(5, WorldKind::Planet(size), &packs);
        assert_eq!(w.size_bricks().as_uvec3(), WorldKind::Planet(size).bricks());
        let up = w.info().up_at(marks.player);
        // The start country lies around the middle of the face whose up is +Y.
        assert!(up.dot(Vec3::Y) > 0.85, "{up}");
        let solid = |p: Vec3| packs.mats.is_solid(w.get(w.info().voxel_at(p)));
        assert!(solid(marks.player - up * 0.1) && !solid(marks.player + up * 0.1));
        assert_eq!(w.hash(), generate_world(5, WorldKind::Planet(size), &packs).0.hash());
    }
}
