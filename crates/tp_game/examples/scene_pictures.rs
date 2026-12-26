//! Draws the scenes of `tp_sim::scenes` into PNG files, without a window.
//! `cargo run --locked -p tp_game --example scene_pictures -- <folder> [seed] [scene ...]`

use bevy::math::Vec3;
use std::path::PathBuf;
use tp_core::testkit::block;
use tp_core::{Mat, VOXEL_M, glam::IVec3, voxel_center};
use tp_render::shot::{Shot, Studio};
use tp_render::{Burst, CrumbKind, Crumbs, Glow, Look, Wave};
use tp_sim::scenes::{Robot, Scene};
use tp_sim::{PackSet, SimConfig, WorldSize};

fn look(r: &Robot) -> Look {
    let sim = &r.sim;
    let mut look = Look {
        sea_height: Some(sim.world().info().sea_level as f32 * VOXEL_M).filter(|y| *y > 0.0),
        time: sim.steps() as f32 / 60.0,
        wave: sim.wave().map(|(center, radius)| Wave { center, radius }),
        ..Look::default()
    };
    if let Some(at) = sim.heart_place() {
        look.glows.push(Glow { at, color: [1.0, 0.5, 0.25], radius: 10.0 });
    }
    // One light for every 2 m of fire.
    let mut fires: Vec<IVec3> = sim.burning().iter().map(|v| *v >> 3).collect();
    fires.sort_by_key(|v| v.to_array());
    fires.dedup();
    for f in fires.iter().take(12) {
        look.glows.push(Glow { at: voxel_center(*f * 8 + 4), color: [1.0, 0.45, 0.12], radius: 7.0 });
    }
    look
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = PathBuf::from(args.first().cloned().unwrap_or_else(|| "target/pictures".into()));
    let seed = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1);
    let mut studio = Studio::new(|_| {});
    for scene in Scene::ALL {
        if args.len() > 2 && !args[2..].iter().any(|a| a == scene.name()) {
            continue;
        }
        let cfg = SimConfig { seed, size: WorldSize::Small, ..SimConfig::default() };
        let (r, mut eye, look_at) = scene.prepare(cfg, PackSet::builtin());
        let sim = &r.sim;
        while !sim.world().get(tp_core::voxel_at(eye)).is_air() {
            eye.y += 0.5;
        }
        studio.scene().set_materials(sim.mats());
        studio.scene().upload_world(sim.world());
        studio.scene().set_look(look(&r));
        let mut handles = Vec::new();
        for id in sim.bodies().ids() {
            let Some(piece) = sim.bodies().piece(id) else { continue };
            let h = studio.scene().add_grid(&piece.grid, VOXEL_M);
            let (pos, rot) = sim.bodies().pose(id);
            studio.scene().set_pose(h, pos, rot);
            handles.push(h);
        }
        for b in sim.beasts() {
            let Some(def) = sim.packs().creature(&b.key) else { continue };
            for (part, (pos, rot)) in def.parts.iter().zip(b.poses(def)) {
                let h = studio.scene().add_grid(&part.grid, def.voxel_m);
                studio.scene().set_pose(h, pos, rot);
                handles.push(h);
            }
        }
        for item in sim.items() {
            let h = studio.scene().add_grid(&block(IVec3::splat(4), Mat::HEART), 0.08);
            studio.scene().set_pose(h, item.pos - Vec3::splat(0.16), Default::default());
            handles.push(h);
        }
        let flames: Vec<Vec3> = sim.burning().iter().step_by(12).map(|v| voxel_center(*v)).collect();
        let shot = Shot { eye, look_at, warm_up: 50, ..Shot::default() };
        let picture = studio.draw(&shot, |w| {
            let mut c = w.resource_mut::<Crumbs>();
            for &at in &flames {
                c.burst(Burst { kind: CrumbKind::Flame, at, radius: 0.3, color: [255, 160, 60], count: 1, speed: 1.5 });
            }
        });
        let file = folder.join(format!("{}.png", scene.name()));
        match picture.and_then(|p| p.save(&file)) {
            Ok(()) => println!("{}: {:?}, {} burning", file.display(), sim.goal(), sim.burning().len()),
            Err(e) => eprintln!("{}: {e}", scene.name()),
        }
        for h in handles {
            studio.scene().remove_grid(h);
        }
    }
}
