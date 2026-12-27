//! The round planet: six climates, a Topplestone in each of them, lakes, ruins, caves, ore
//! and everything that the packs let grow.
//!
//! The order matters: first it is decided where everything lies (`sites`), then the ground is
//! made with level places for it, then the caves are dug, then the things are built, and in
//! the end the plants fill what is left free.

use crate::build::Build;
use crate::climate::{Climate, Grounds};
use crate::plan::{Frame, Plan, SEA_LAYER, cell_of, middle_of};
use crate::round::{Round, START, Shape, Site, Tops};
use crate::spread::Free;
use crate::stones::{self, Scale, Way};
use crate::terrain::{Land, Mats, Pond};
use crate::{Landmarks, PlanetSize, Region, WorldSize, caves, plan, round, ruins, scatter, spread};
use glam::{DVec3, IVec2, IVec3, Vec2, Vec3};
use tp_core::{Mat, VOXEL_M, VoxelGrid, hash_u64, hash01};
use tp_data::{ItemKind, PackSet};

/// What stands on a site.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Use {
    Stone(Climate),
    Lake(Climate),
    Ruin(Climate, u32),
}

/// Numbers for each size of the planet.
struct Amount {
    ruins: u32,
    caves: usize,
    ore: i32,
    /// Creatures in each climate besides the start.
    creatures: usize,
    lake: f32,
}

impl Amount {
    fn of(size: PlanetSize) -> Amount {
        match size {
            PlanetSize::Big => Amount { ruins: 4, caves: 5, ore: 160, creatures: 3, lake: 9.0 },
            PlanetSize::Small => Amount { ruins: 2, caves: 2, ore: 45, creatures: 2, lake: 6.0 },
            PlanetSize::Test => Amount { ruins: 1, caves: 1, ore: 10, creatures: 1, lake: 3.2 },
        }
    }
}

/// The start country is the plan of an island of the first version.
fn start_plan(size: PlanetSize) -> &'static Plan {
    match size {
        PlanetSize::Test => Plan::of(WorldSize::Test),
        _ => Plan::of(WorldSize::Small),
    }
}

/// Chooses the places on all faces. The Topplestones come first and lie near the middles of
/// the faces; everything else looks for room.
fn sites(r: &mut Round<'_>, amount: &Amount, scale: &Scale) -> Vec<Use> {
    let n = r.shape.face;
    let small = scale.tower < 96;
    let seed = r.seed;
    let mut uses = Vec::new();
    let layers = |m: f32| (m / VOXEL_M).round() as i32;

    for climate in Climate::ALL {
        let face = climate.face();
        if face == START {
            continue; // it has the tower of the start country
        }
        let q = |s: u32| hash01(seed, 0, IVec3::new(face as i32, 0, 0), 2700 + s) * 2.0 - 1.0;
        // Up to an eighth of the face away from its middle, on whole blocks.
        let off = |s: u32| (q(s) * n as f32 * 0.11) as i32 / 4 * 4;
        let cell = IVec2::new(n / 2 + off(0), n / 2 + off(1));
        let up = r.up(face, cell.x, cell.y);
        let wild = layers(r.natural(up));
        let sky = r.shape.layers - r.sea;
        let flat = |level: i32, flat: f32, fade: f32| Site {
            face,
            cell,
            up,
            shape: Shape::Flat,
            flat,
            fade,
            level: r.sea + level,
        };
        let site = match Way::of(climate) {
            Way::Walks => flat(wild.clamp(10, sky / 6), 9.0, if small { 6.0 } else { 14.0 }),
            Way::Roots => flat(wild.clamp(10, sky / 6), if small { 6.5 } else { 9.0 }, if small { 6.0 } else { 12.0 }),
            Way::Frozen => flat(wild.clamp(10, sky / 5), if small { 7.0 } else { 9.0 }, if small { 6.0 } else { 12.0 }),
            Way::Drowned => flat(-scale.water, if small { 7.0 } else { 11.0 }, if small { 7.0 } else { 20.0 }),
            Way::Buried => Site {
                shape: Shape::Chimney { depth: scale.shaft, rise: scale.rim },
                flat: stones::CHIMNEY as f32 * VOXEL_M,
                ..flat(14, 0.0, scale.slope as f32 * VOXEL_M)
            },
            Way::Plain | Way::Chained => flat(wild.max(8), 8.0, 12.0),
        };
        r.sites.push(site);
        uses.push(Use::Stone(climate));
    }

    // Lakes and ruins: the first of many random places that has room.
    for climate in Climate::ALL {
        let face = climate.face();
        let mut want: Vec<(Use, f32, f32)> = Vec::new();
        if face != START && climate != Climate::Lagoon {
            want.push((Use::Lake(climate), amount.lake, 7.0 * r.wide.max(0.5)));
        }
        let ruins = if face == START && small { 0 } else { amount.ruins };
        want.extend((0..ruins).map(|n| (Use::Ruin(climate, n), ruins::ROOM, 8.0 * r.wide.max(0.5))));
        for (k, (what, flat, fade)) in want.into_iter().enumerate() {
            for i in 0..400 {
                let q = |s: u32| hash01(seed, k as u64, IVec3::new(i, face as i32, 0), 2720 + s);
                let place = |s: u32| ((0.1 + 0.8 * q(s)) * n as f32) as i32 / 4 * 4;
                let cell = IVec2::new(place(0), place(1));
                let up = r.up(face, cell.x, cell.y);
                let wild = layers(r.natural(up));
                let near = r.sites.iter().any(|s| {
                    r.apart(up, s.up) < flat + fade * 0.7 + s.flat + s.fade * 0.8
                });
                let start = r.apart(up, Vec3::Y) < r.start_ends().1 + flat + 1.0;
                let corner = up.abs().min_element() > 0.0
                    && r.apart(up, up.signum() / 3f32.sqrt()) < r.corner_reach() + flat;
                // The islands of the lagoon are low, and mountains are no place for a house.
                let low = if climate == Climate::Lagoon { 2 } else { 7 };
                let high = layers(r.sky * 0.42);
                let relax = i > 250;
                if near || start || corner || (!relax && !(low..=high).contains(&wild)) {
                    continue;
                }
                let (shape, wild) = match what {
                    // A lake lies as low as the lowest place of its shore, so its bank does not
                    // stand up like the wall of a tub.
                    Use::Lake(_) => {
                        let [x, z] = tp_core::sides_of(up);
                        let shore = (0..8).map(|k| {
                            let (a, b) = [(1.0, 0.0), (0.7, 0.7), (0.0, 1.0), (-0.7, 0.7), (-1.0, 0.0), (-0.7, -0.7), (0.0, -1.0), (0.7, -0.7)][k];
                            let to = (up * r.radius + (x * a + z * b) * (flat + 2.5)).normalize();
                            layers(r.natural(to))
                        });
                        let (shore, most) = shore.fold((wild, wild), |a, h| (a.0.min(h), a.1.max(h)));
                        if !relax && (most - shore > 14 || shore < low) {
                            continue;
                        }
                        (Shape::Lake { depth: if small { 6 } else { 10 } }, shore)
                    }
                    _ => (Shape::Flat, wild),
                };
                let level = r.sea + wild.clamp(low + 2, high);
                r.sites.push(Site { face, cell, up, shape, flat, fade, level });
                uses.push(what);
                break;
            }
        }
    }
    uses
}

fn frame_of(r: &Round<'_>, s: &Site, salt: u32) -> Frame {
    let v = r.shape.atlas(s.face, IVec3::new(s.cell.x, 0, s.cell.y));
    Frame::at(IVec2::new(v.x, v.z), s.level, hash_u64(r.seed, 0, v, salt))
}

/// Gives everything solid in a square at the layer `floor`, or just below it, something to
/// stand on: dark stone down to the ground.
fn footing(b: &mut Build<'_>, c: IVec2, half: i32, floor: i32) {
    for n in 0..(half * 2) * (half * 2) {
        let (x, z) = (c.x - half + n % (half * 2), c.y - half + n / (half * 2));
        let Some(mut y) = [floor, floor - 1].into_iter().find(|&y| {
            let m = b.get(x, y, z);
            (m == b.mats.dark_stone || m == b.mats.old_stone) && !built_on(b.get(x, y - 1, z))
        }) else {
            continue;
        };
        while y > floor - 24 && !built_on(b.get(x, y - 1, z)) {
            y -= 1;
            b.set(x, y, z, b.mats.dark_stone);
        }
    }
}

fn built_on(m: Mat) -> bool {
    !m.is_air() && m != Mat::SEA && m != Mat::WATER
}

/// The wet sand of the bay: the first sandy place at the water, going out from the Hearth.
fn beach(r: &Round<'_>, tops: &Tops, w: &VoxelGrid) -> (Vec2, i32) {
    let plan = r.land.plan;
    let out = plan.hearth.normalize_or(Vec2::NEG_X);
    let mut last = (plan.hearth, (plan.floor / VOXEL_M) as i32);
    for i in 0..120 {
        let p = plan.hearth + out * (7.0 + i as f32 * 0.25);
        let c = cell_of(p);
        let v = r.land.frame.voxel(c.x, 0, c.y);
        let Some(top) = tops.top(&r.shape, v) else { break };
        if top <= r.sea {
            break;
        }
        if w.get(v.with_y(top - 1)) == r.mats.sand && w.get(v.with_y(top)).is_air() {
            last = (middle_of(c), top - r.land.frame.lift);
            if top <= r.sea + 1 {
                break;
            }
        }
    }
    last
}

pub(crate) fn generate(seed: u64, size: PlanetSize, packs: &PackSet) -> (VoxelGrid, Landmarks) {
    let shape = size.shape();
    let sea = shape.natural_sea();
    let sky = shape.layers - sea;
    let mut w = VoxelGrid::planet(shape);
    w.set_sea_level(sea);
    let radius = shape.radius(sea) as f32;
    let (amount, scale) = (Amount::of(size), Scale::of(sky));
    let plan = start_plan(size);
    let mats = Mats::find(packs);
    let grounds = Grounds::find(packs);

    // The middle of the start country is the middle of face 2.
    let middle = shape.atlas(START, IVec3::new(shape.face / 2, 0, shape.face / 2));
    let frame = Frame::at(IVec2::new(middle.x, middle.z), round::lift(sea), hash_u64(seed, 0, IVec3::ZERO, 900));
    let mut r = Round {
        shape,
        seed,
        mats,
        grounds,
        land: Land { plan, seed, frame, pond: Pond::new(plan) },
        sites: Vec::new(),
        sea,
        radius,
        sky: sky as f32 * VOXEL_M,
        high: sky as f32 / 256.0,
        wide: (radius / 203.0).max(0.3),
    };
    let uses = sites(&mut r, &amount, &scale);
    let r = r;
    let tops = r.tops();
    r.write(&mut w, &tops);

    let mouths = caves::dig(&mut w, &r, &tops, amount.caves);
    caves::ore(&mut w, &r, &tops, amount.ore);

    let jars: Vec<String> =
        packs.items.iter().filter(|i| i.kind == ItemKind::Thrown).map(|i| i.key.clone()).collect();

    // The start country, as on the island.
    let floor = (plan.floor / VOXEL_M) as i32;
    let foot = (plan.stone_top / VOXEL_M) as i32;
    let mut b = Build { w: &mut w, mats, frame, plan, seed };
    let top = |cell: IVec2| {
        let v = frame.voxel(cell.x, 0, cell.y);
        tops.top(&shape, v).unwrap_or(0) - frame.lift
    };
    let (cave_chest, cave_layer) = b.cave(&r.land, jars.iter().take(1).cloned().collect());
    b.iron(&r.land, &top);
    b.fallen_blocks(&top);
    let first = stones::build(&mut b, &grounds, Way::Chained, cell_of(plan.stone), foot, &scale);
    let bell = b.hearth(floor);
    let [door, hut_chest] = b.hut(cell_of(plan.hut), floor, jars.clone());
    let [gate, lever] = b.sluice(&r.land, 2);
    // Where the start country already falls off toward the wild land, walls reach down to it.
    footing(&mut b, cell_of(plan.hearth), 48, floor);
    footing(&mut b, cell_of(plan.hut), 14, floor);
    let mut fixtures = vec![door, hut_chest, gate, lever, cave_chest];

    // Everything on the other sites.
    let info = *w.info();
    let mut regions: Vec<Region> = Climate::ALL
        .map(|climate| Region { climate, middle: climate.middle() * radius, stone: 0, lake: None })
        .into();
    let mut stones = vec![first];
    let mut found = Vec::new();
    for (s, what) in r.sites.iter().zip(&uses) {
        let frame = frame_of(&r, s, 2800);
        let place = info.point(frame.address(Vec2::ZERO, 0.0));
        let mut b = Build { w: &mut w, mats, frame, plan, seed };
        match *what {
            Use::Stone(climate) => {
                regions[climate.face()].stone = stones.len();
                stones.push(stones::build(&mut b, &grounds, Way::of(climate), IVec2::ZERO, 0, &scale));
            }
            Use::Lake(climate) => regions[climate.face()].lake = Some(place),
            Use::Ruin(climate, n) => {
                fixtures.extend(ruins::build(&mut b, &grounds, climate, n, jars.clone()));
                found.push(place);
            }
        }
    }

    // Creatures: the start country has the places of the island, the others a few each.
    let mut keep = scatter::Keep::new(&r.land);
    let mut creatures = start_creatures(&r, &tops, &w, &mut keep);
    for climate in Climate::ALL {
        if climate != Climate::Meadow && climate != Climate::Lagoon {
            creatures.extend(spread::creatures(&w, &r, &tops, climate, amount.creatures));
        }
    }
    let mut more: Vec<Free> = creatures.iter().map(|c| Free { up: c.normalize_or(Vec3::Y), radius: 2.0 }).collect();
    more.extend(mouths.iter().map(|m| Free { up: m.normalize_or(Vec3::Y), radius: 3.0 }));
    if let Some(s) = r.sites.iter().zip(&uses).find(|(_, u)| **u == Use::Stone(Climate::Jungle)).map(|s| s.0) {
        // Nothing grows through the roots.
        more.push(Free { up: s.up, radius: s.flat });
    }
    spread::scatter(&mut w, &r, &tops, packs, &keep, &more);

    let at = |p: Vec2, y: f32| info.point(frame.address(p, y));
    let (beach, beach_top) = beach(&r, &tops, &w);
    let marks = Landmarks {
        player: at(plan.hearth + Vec2::new(-4.0, 1.5), plan.floor),
        player_look: at(plan.stone, plan.stone_top + 13.0),
        hearth: at(plan.hearth, plan.floor),
        hearth_radius: 10.0,
        bell: at(Vec2::new(bell.x as f32, bell.z as f32) * VOXEL_M, bell.y as f32 * VOXEL_M),
        beach: at(beach, beach_top as f32 * VOXEL_M),
        hut: at(plan.hut, plan.floor),
        pond: at(plan::middle_of(r.land.pond.middle), r.land.pond.level as f32 * VOXEL_M),
        cave: at(plan.cave, cave_layer as f32 * VOXEL_M),
        stones,
        creatures: creatures.into_iter().map(|p| ("core:tumbleback".to_string(), p)).collect(),
        fixtures,
        regions,
        ruins: found,
        caves: mouths,
    };
    (w, marks)
}

/// The first creature stands beside the first Topplestone, the others on level grass.
fn start_creatures(r: &Round<'_>, tops: &Tops, w: &VoxelGrid, keep: &mut scatter::Keep) -> Vec<Vec3> {
    let frame = r.land.frame;
    let look = |p: Vec2| -> Option<i32> {
        let c = cell_of(p);
        let at = |x: i32, z: i32| tops.top(&r.shape, frame.voxel(c.x + x, 0, c.y + z));
        let top = at(0, 0)?;
        let v = frame.voxel(c.x, 0, c.y).with_y(top);
        let level = (0..9).all(|n| at((n % 3 - 1) * 3, (n / 3 - 1) * 3).is_some_and(|t| (t - top).abs() <= 2));
        let open = (0..5).all(|y| w.get(v + IVec3::Y * y).is_air());
        (w.get(v - IVec3::Y) == r.mats.grass && level && open).then_some(top)
    };
    scatter::places(&r.land, look, keep)
        .into_iter()
        .map(|(p, top)| {
            let a = frame.address(middle_of(cell_of(p)), 0.0);
            r.shape.point(DVec3::new(a.x, top as f64, a.z)).as_vec3()
        })
        .collect()
}

const _: () = assert!(SEA_LAYER == 64, "the plan of the start country counts from here");
