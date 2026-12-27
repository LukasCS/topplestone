//! What is in the bag, as small voxel models: tools, food, seeds, shields, crafting tables.
//! One model is used three times: in the hand, as a picture in the bag, and for the heap on the
//! ground. A thing of a mod that nobody has drawn gets a model that fits what it does.

use crate::models::{Held, Model, boxes, mat};
use bevy::math::{EulerRot, IVec3, Quat, Vec3};
use tp_core::{BlockShape, Mat, MatTable, VoxelGrid};
use tp_sim::tp_adventure::Rules;
use tp_sim::tp_adventure::defs::{StationDef, ToolKind};

/// The model of a thing or material, by its name.
pub fn model(key: &str, rules: &Rules, t: &MatTable) -> Held {
    let named = |s: &str| key.rsplit(':').next().unwrap_or(key).contains(s);
    let m = |name: &str| mat(t, name);
    if let Some(d) = rules.tools.get(key) {
        return tool(d.kind, head(key, t), t);
    }
    if let Some(d) = rules.stations.get(key) {
        return small(station(d, t), 0.09);
    }
    if let Some(d) = rules.items.get(key) {
        if let Some(jar) = &d.places
            && jar.ends_with("jar")
        {
            return Model::Jar { cold: jar.contains("frost") }.build(t);
        }
        if d.light.is_some() {
            return Model::Torch.build(t);
        }
        if d.guard.is_some() {
            return shield(head(key, t), t);
        }
        let grid = if d.plant.is_some() {
            seed(m(if named("acorn") { "core:oak_log" } else { "core:leaves" }), m("core:dirt"))
        } else if named("berry") {
            berries(m("core:wool_red"), m("core:leaves"))
        } else if named("egg") {
            egg(m("core:wool_white"), m("core:sand"))
        } else if named("root") && !named("stew") {
            let baked = named("baked");
            root(if baked { m("core:oak_log") } else { m("core:wool_white") }, m("core:leaves"))
        } else if d.food.is_some() {
            bowl(m("core:planks"), m(if named("omelette") { "core:wool_yellow" } else { "core:clay" }))
        } else if named("fibre") {
            bundle(m("core:thatch"), m("core:leaves"))
        } else if named("cart") {
            cart(t)
        } else if named("harness") {
            ring(m("core:hide"), m("core:copper"))
        } else if named("stone") {
            splinter(m("core:dark_stone"), m("core:wool_purple"))
        } else {
            parcel(m("core:hide"), m("core:thatch"))
        };
        let is_small = d.food.is_some() || d.plant.is_some();
        return small(grid, if is_small { 0.014 } else { 0.032 });
    }
    match t.find(key) {
        Some(m) => Model::Block(m, BlockShape::Cube, 0).build(t),
        None if key.ends_with("jar") => Model::Jar { cold: key.contains("frost") }.build(t),
        None => small(parcel(m("core:hide"), m("core:thatch")), 0.032),
    }
}

/// What the head of a tool or the face of a shield is made of, from its name.
fn head(key: &str, t: &MatTable) -> Mat {
    let of = [("wood", "core:planks"), ("copper", "core:copper"), ("iron", "core:iron")];
    let name = of.iter().find(|o| key.contains(o.0)).map_or("core:stone", |o| o.1);
    mat(t, name)
}

/// Something without a handle, held in front of the player.
fn small(grid: VoxelGrid, voxel_m: f32) -> Held {
    let (lo, hi) = grid.bounds().unwrap_or((IVec3::ZERO, IVec3::ONE));
    let size = (hi - lo).as_vec3();
    // Large things are drawn smaller, so that they never cover the picture.
    let voxel_m = voxel_m.min(0.26 / size.max_element().max(1.0));
    Held {
        voxel_m,
        grip: Vec3::new((lo.x + hi.x) as f32 * 0.5, lo.y as f32 + size.y * 0.35, (lo.z + hi.z) as f32 * 0.5),
        at: Vec3::new(0.34, -0.25, -0.64),
        turn: turned(24.0, 10.0, 0.0),
        grid,
    }
}

fn turned(yaw: f32, pitch: f32, roll: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), roll.to_radians())
}

fn tool(kind: ToolKind, head: Mat, t: &MatTable) -> Held {
    let m = |name: &str| mat(t, name);
    let (oak, cloth, hide) = (m("core:oak_log"), m("core:wool_blue"), m("core:hide"));
    let held = |grid, grip, yaw: f32, pitch: f32| Held {
        grid,
        voxel_m: 0.024,
        grip,
        at: Vec3::new(0.34, -0.34, -0.58),
        turn: turned(yaw, pitch, 4.0),
    };
    let handle = |high: i32| [([1, 0, 8], [2, high, 10], oak), ([0, 0, 7], [3, 3, 11], cloth)];
    match kind {
        ToolKind::Hand => Model::Hand.build(t),
        ToolKind::Pick => {
            let mut g = boxes([3, 22, 17], &handle(21));
            for z in 0..17i32 {
                let out = (z - 8).abs();
                let top = 21 - out * out / 16;
                let thick = if out < 2 { 4 } else { 3 - out / 4 };
                let wide = if out < 5 { (0, 3) } else { (1, 2) };
                g.fill_box(IVec3::new(wide.0, top - thick, z), IVec3::new(wide.1, top, z + 1), head);
            }
            held(g, Vec3::new(1.5, 4.0, 9.0), 14.0, -18.0)
        }
        ToolKind::Axe => {
            let mut g = boxes([3, 22, 17], &handle(21));
            // The blade grows wider toward its edge.
            g.fill_box(IVec3::new(0, 15, 6), IVec3::new(3, 20, 12), head);
            for (z, out) in [(5, 0), (4, 1), (3, 2), (2, 2), (1, 3)] {
                g.fill_box(IVec3::new(1, 15 - out, z), IVec3::new(2, 20 + out.min(2), z + 1), head);
            }
            held(g, Vec3::new(1.5, 4.0, 9.0), 14.0, -18.0)
        }
        ToolKind::Spade => {
            let mut g = boxes([7, 24, 3], &[([3, 6, 1], [4, 24, 2], oak), ([2, 21, 0], [5, 24, 3], cloth)]);
            g.fill_box(IVec3::new(1, 1, 1), IVec3::new(6, 8, 2), head);
            g.fill_box(IVec3::new(2, 0, 1), IVec3::new(5, 1, 2), head);
            Held { turn: turned(20.0, 118.0, 0.0), ..held(g, Vec3::new(3.5, 20.0, 1.5), 0.0, 0.0) }
        }
        ToolKind::Hammer => {
            let mut g = boxes([7, 22, 17], &[([3, 0, 8], [4, 21, 10], oak), ([2, 0, 7], [5, 3, 11], cloth)]);
            g.fill_box(IVec3::new(1, 14, 3), IVec3::new(6, 20, 15), head);
            g.fill_box(IVec3::new(0, 13, 4), IVec3::new(7, 21, 7), head);
            g.fill_box(IVec3::new(0, 13, 11), IVec3::new(7, 21, 14), head);
            held(g, Vec3::new(3.5, 4.0, 9.0), 14.0, -18.0)
        }
        ToolKind::Spear => {
            let mut g = boxes([3, 34, 3], &[([1, 0, 1], [2, 30, 2], oak), ([0, 26, 0], [3, 28, 3], hide)]);
            g.fill_box(IVec3::new(0, 28, 1), IVec3::new(3, 31, 2), head);
            g.fill_box(IVec3::new(1, 31, 1), IVec3::new(2, 34, 2), head);
            Held { turn: turned(6.0, -64.0, 0.0), ..held(g, Vec3::new(1.5, 14.0, 1.5), 0.0, 0.0) }
        }
        ToolKind::Sling => {
            let mut g = VoxelGrid::for_voxels(IVec3::new(9, 18, 3));
            for y in 0..14 {
                let out = 4 - y * 4 / 14;
                g.fill_box(IVec3::new(4 - out, 17 - y, 1), IVec3::new(5 - out, 18 - y, 2), hide);
                g.fill_box(IVec3::new(4 + out, 17 - y, 1), IVec3::new(5 + out, 18 - y, 2), hide);
            }
            g.fill_box(IVec3::new(2, 2, 0), IVec3::new(7, 4, 3), hide);
            g.fill_box(IVec3::new(3, 4, 0), IVec3::new(6, 6, 3), m("core:stone"));
            held(g, Vec3::new(4.5, 16.0, 1.5), 20.0, -6.0)
        }
    }
}

fn shield(face: Mat, t: &MatTable) -> Held {
    let rim = mat(t, "core:oak_log");
    let mut g = VoxelGrid::for_voxels(IVec3::new(15, 17, 4));
    for y in 0..17i32 {
        for x in 0..15i32 {
            // Round at the top, pointed at the bottom.
            let half = if y < 8 { 2 + y * 5 / 8 } else { 7 } - (y - 14).max(0);
            let out = (x - 7).abs();
            if out <= half {
                let edge = out == half || y == 16 || y == 0;
                g.fill_box(IVec3::new(x, y, 1), IVec3::new(x + 1, y + 1, 3), if edge { rim } else { face });
            }
        }
    }
    g.fill_box(IVec3::new(5, 8, 0), IVec3::new(10, 12, 1), mat(t, "core:copper"));
    Held { turn: turned(-28.0, 0.0, 6.0), ..small(g, 0.026) }
}

fn ball(g: &mut VoxelGrid, middle: Vec3, radius: Vec3, m: Mat) {
    let size = g.size_voxels();
    for y in 0..size.y {
        for z in 0..size.z {
            for x in 0..size.x {
                let v = IVec3::new(x, y, z);
                if ((v.as_vec3() + 0.5 - middle) / radius).length_squared() <= 1.0 {
                    g.set(v, m);
                }
            }
        }
    }
}

fn berries(red: Mat, leaf: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(9, 9, 8));
    for at in [Vec3::new(2.5, 3.5, 3.0), Vec3::new(6.5, 3.0, 3.5), Vec3::new(4.5, 2.5, 5.8)] {
        ball(&mut g, at, Vec3::splat(2.2), red);
    }
    g.fill_box(IVec3::new(4, 5, 3), IVec3::new(5, 8, 4), leaf);
    g.fill_box(IVec3::new(2, 7, 3), IVec3::new(8, 8, 5), leaf);
    g
}

fn root(body: Mat, leaf: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(7, 13, 7));
    for y in 0..9i32 {
        let r = 0.6 + y as f32 * 0.32;
        ball(&mut g, Vec3::new(3.5, y as f32 + 0.5, 3.5), Vec3::new(r, 0.6, r), body);
    }
    for (x, z) in [(2, 3), (4, 2), (3, 5)] {
        g.fill_box(IVec3::new(x, 9, z), IVec3::new(x + 1, 13, z + 1), leaf);
    }
    g
}

fn egg(shell: Mat, spots: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(8, 11, 8));
    ball(&mut g, Vec3::new(4.0, 5.0, 4.0), Vec3::new(3.8, 5.2, 3.8), shell);
    let all: Vec<IVec3> = g.filled().map(|v| v.0).filter(|v| (v.x * 7 + v.y * 5 + v.z * 3) % 11 == 0).collect();
    all.into_iter().for_each(|v| {
        g.set(v, spots);
    });
    g
}

fn bowl(wood: Mat, inside: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(12, 6, 12));
    for y in 0..5i32 {
        let r = 3.2 + y as f32 * 0.6;
        ball(&mut g, Vec3::new(6.0, y as f32 + 0.5, 6.0), Vec3::new(r, 0.6, r), wood);
    }
    ball(&mut g, Vec3::new(6.0, 4.5, 6.0), Vec3::new(4.6, 0.6, 4.6), inside);
    ball(&mut g, Vec3::new(5.5, 5.2, 6.5), Vec3::new(2.4, 0.9, 1.8), inside);
    g
}

fn seed(leaf: Mat, earth: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(8, 11, 8));
    ball(&mut g, Vec3::new(4.0, 2.0, 4.0), Vec3::new(3.6, 2.0, 3.6), earth);
    ball(&mut g, Vec3::new(4.0, 5.5, 4.0), Vec3::new(2.4, 2.8, 2.4), leaf);
    g.fill_box(IVec3::new(3, 8, 3), IVec3::new(5, 10, 5), earth);
    g
}

fn bundle(straw: Mat, band: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(9, 13, 6));
    for x in 0..9i32 {
        let (short, z) = ((x * 5 + 2) % 4, (x * 3) % 3 + 1);
        g.fill_box(IVec3::new(x, short / 2, z), IVec3::new(x + 1, 13 - short, z + 2), straw);
    }
    g.fill_box(IVec3::new(0, 5, 0), IVec3::new(9, 7, 6), band);
    g
}

fn splinter(dark: Mat, glow: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(7, 13, 6));
    for y in 0..13i32 {
        let r = 3.0 - (y - 5).abs() as f32 * 0.34;
        ball(&mut g, Vec3::new(3.5 + y as f32 * 0.08, y as f32 + 0.5, 3.0), Vec3::new(r, 0.6, r * 0.8), dark);
    }
    g.fill_box(IVec3::new(3, 3, 0), IVec3::new(5, 9, 2), glow);
    g
}

fn ring(hide: Mat, metal: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(13, 13, 3));
    ball(&mut g, Vec3::new(6.5, 6.5, 1.5), Vec3::new(6.4, 6.4, 3.0), hide);
    ball(&mut g, Vec3::new(6.5, 6.5, 1.5), Vec3::new(4.0, 4.0, 9.0), Mat::AIR);
    g.fill_box(IVec3::new(5, 0, 0), IVec3::new(8, 3, 3), metal);
    g
}

fn cart(t: &MatTable) -> VoxelGrid {
    let (planks, oak, iron) = (mat(t, "core:planks"), mat(t, "core:oak_log"), mat(t, "core:iron"));
    let mut g = VoxelGrid::for_voxels(IVec3::new(12, 10, 18));
    for x in [0, 10] {
        for z in [4.5, 13.5] {
            for y in 0..6 {
                for d in 0..9 {
                    let p = Vec3::new(0.0, y as f32 + 0.5 - 3.0, d as f32 + 0.5 - 4.5);
                    if p.length() < 3.1 {
                        let at = IVec3::new(x, y, (z + p.z) as i32);
                        g.fill_box(at, at + IVec3::new(2, 1, 1), if p.length() < 1.2 { iron } else { oak });
                    }
                }
            }
        }
    }
    g.fill_box(IVec3::new(2, 4, 1), IVec3::new(10, 9, 17), planks);
    g.fill_box(IVec3::new(3, 5, 2), IVec3::new(9, 9, 16), Mat::AIR);
    g
}

fn parcel(hide: Mat, string: Mat) -> VoxelGrid {
    let mut g = VoxelGrid::for_voxels(IVec3::new(9, 7, 8));
    ball(&mut g, Vec3::new(4.5, 3.5, 4.0), Vec3::new(5.2, 3.8, 4.6), hide);
    g.fill_box(IVec3::new(4, 0, 0), IVec3::new(5, 7, 8), string);
    g
}

/// A crafting table, bed or chest: its own boxes, from the pack.
pub fn station(d: &StationDef, t: &MatTable) -> VoxelGrid {
    let lo = d.boxes.iter().map(|b| IVec3::from_array(b.min)).fold(IVec3::splat(999), IVec3::min);
    let hi = d.boxes.iter().map(|b| IVec3::from_array(b.min) + IVec3::from_array(b.size)).fold(lo, IVec3::max);
    let mut g = VoxelGrid::for_voxels((hi - lo).max(IVec3::ONE));
    for b in &d.boxes {
        let at = IVec3::from_array(b.min) - lo;
        g.fill_box(at, at + IVec3::from_array(b.size), mat(t, &b.mat));
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_every_thing_has_a_model() {
        let packs = tp_sim::PackSet::builtin();
        let rules = Rules::builtin();
        let all = rules.tools.keys().chain(rules.items.keys()).chain(rules.stations.keys());
        let mut n = 0;
        for key in all {
            let h = model(key, &rules, &packs.mats);
            let voxels = h.grid.solid_count();
            assert!(voxels > 8, "{key}: {voxels} voxels");
            n += 1;
        }
        assert!(n > 30, "{n} things");
        assert!(model("nobody:knows", &rules, &packs.mats).grid.solid_count() > 0);
    }
}
