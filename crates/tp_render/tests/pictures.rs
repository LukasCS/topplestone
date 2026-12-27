//! Draws small scenes on the real graphics card, without a window, and looks at single pixels.
//! One test, because every `Studio` needs its own graphics device.

use bevy::math::{IVec3, Quat, UVec3, Vec3};
use tp_core::testkit::{block, flat, mat, materials};
use tp_core::{Mat, VoxelGrid};
use tp_render::shot::{Picture, Shot, Studio};
use tp_render::{Burst, CrumbKind, Crumbs, GridStyle, Look};

const W: u32 = 320;
const H: u32 = 180;

fn draw(s: &mut Studio, eye: Vec3, at: Vec3) -> Picture {
    let shot = Shot { width: W, height: H, eye, look_at: at, view_degrees: 60.0, warm_up: 6, ..Shot::default() };
    s.draw(&shot, |_| {}).expect("a picture")
}

fn middle(p: &Picture) -> [i32; 3] {
    p.pixel(W / 2, H / 2).map(i32::from)
}

fn red(c: [i32; 3]) -> bool {
    c[0] > 90 && c[0] > c[1] * 2 && c[0] > c[2] * 2
}

fn blue(c: [i32; 3]) -> bool {
    c[2] > 70 && c[2] > c[0] * 3 / 2
}

fn sum(c: [i32; 3]) -> i32 {
    c.iter().sum()
}

/// Changes one box and tells the scene which bricks changed.
fn edit(s: &mut Studio, g: &mut VoxelGrid, lo: IVec3, hi: IVec3, m: Mat) {
    g.fill_box(lo, hi, m);
    let (a, b): (IVec3, IVec3) = (lo >> 3, (hi - IVec3::ONE) >> 3);
    let mut bricks = Vec::new();
    for y in a.y..=b.y {
        for z in a.z..=b.z {
            bricks.extend((a.x..=b.x).filter_map(|x| g.brick_index(IVec3::new(x, y, z))));
        }
    }
    s.scene().update_bricks(g, &bricks);
}

#[test]
fn render_pictures() {
    let t = materials();
    let (stone, red_wool, blue_wool) = (mat(&t, "stone"), mat(&t, "wool_red"), mat(&t, "wool_blue"));
    // 32 x 16 x 32 m, the ground is 4 m high.
    let mut g = flat(&t, UVec3::new(16, 8, 16), 16);
    let mut s = Studio::new(|_| {});
    s.scene().set_materials(&t);
    s.scene().upload_world(&g);
    let noon = Look { sun_dir: Vec3::new(0.1, 1.0, 0.05).normalize(), ..Look::default() };
    s.scene().set_look(noon.clone());
    let (eye, spot) = (Vec3::new(16.0, 6.0, 6.0), Vec3::new(16.0, 6.0, 16.0));

    // Sky at the horizon and ground below it.
    let empty = draw(&mut s, eye, spot);
    assert!(!empty.report.flat);
    let sky = empty.pixel(W / 2, 4).map(i32::from);
    assert!(sky[2] > sky[0], "sky {sky:?}");

    // An edit of the world is seen, and so is taking it away.
    edit(&mut s, &mut g, IVec3::new(56, 16, 62), IVec3::new(72, 32, 66), red_wool);
    let wall = draw(&mut s, eye, spot);
    assert!(red(middle(&wall)), "wall {:?}", middle(&wall));
    edit(&mut s, &mut g, IVec3::new(56, 16, 62), IVec3::new(72, 32, 66), Mat::AIR);
    let gone = draw(&mut s, eye, spot);
    assert!(!red(middle(&gone)), "hole {:?}", middle(&gone));

    // A moving grid hides the world behind it and is hidden by the world in front of it.
    edit(&mut s, &mut g, IVec3::new(56, 16, 62), IVec3::new(72, 32, 66), red_wool);
    let cube = s.scene().add_grid(&block(IVec3::splat(8), blue_wool), 0.25);
    s.scene().set_pose(cube, Vec3::new(15.0, 5.0, 11.0), Quat::IDENTITY);
    let front = draw(&mut s, eye, spot);
    assert!(blue(middle(&front)), "in front {:?}", middle(&front));
    s.scene().set_pose(cube, Vec3::new(15.0, 5.0, 20.0), Quat::IDENTITY);
    let behind = draw(&mut s, eye, spot);
    assert!(red(middle(&behind)), "behind {:?}", middle(&behind));
    // It cuts through the wall: its front face stands out, the wall is seen beside it.
    s.scene().set_pose(cube, Vec3::new(15.0, 5.0, 15.0), Quat::IDENTITY);
    let through = draw(&mut s, eye, spot);
    assert!(blue(middle(&through)), "through {:?}", middle(&through));
    assert!(red(through.pixel(W / 2 + 28, H / 2).map(i32::from)), "wall beside it");
    // Half in the ground: the lower half is not seen.
    edit(&mut s, &mut g, IVec3::new(56, 16, 62), IVec3::new(72, 32, 66), Mat::AIR);
    s.scene().set_pose(cube, Vec3::new(15.0, 3.0, 11.0), Quat::IDENTITY);
    let high = draw(&mut s, Vec3::new(16.0, 6.0, 6.0), Vec3::new(16.0, 4.5, 11.0));
    let low = draw(&mut s, Vec3::new(16.0, 6.0, 6.0), Vec3::new(16.0, 3.6, 11.0));
    assert!(blue(middle(&high)), "above ground {:?}", middle(&high));
    assert!(!blue(middle(&low)), "below ground {:?}", middle(&low));

    // The eye inside the box of a hollow grid sees its walls.
    let mut room = VoxelGrid::new(UVec3::splat(4));
    room.fill_box(IVec3::ZERO, IVec3::splat(32), blue_wool);
    room.fill_box(IVec3::splat(2), IVec3::splat(30), Mat::AIR);
    let room = s.scene().add_grid(&room, 0.25);
    s.scene().set_pose(room, Vec3::new(12.0, 4.5, 2.0), Quat::from_rotation_y(0.2));
    let lamp = tp_render::Glow { at: eye, color: [1.0; 3], radius: 9.0 };
    s.scene().set_look(Look { glows: vec![lamp], ..noon.clone() });
    let inside = draw(&mut s, eye, spot);
    assert!(blue(middle(&inside)), "inside a grid {:?}", middle(&inside));
    s.scene().remove_grid(room);
    s.scene().set_look(noon.clone());

    // Its shadow: the ground below a floating cube is darker than without it. The preview has none.
    s.scene().set_pose(cube, Vec3::new(15.0, 9.0, 11.0), Quat::IDENTITY);
    let down = Vec3::new(15.6, 4.0, 11.6);
    let dark = draw(&mut s, Vec3::new(16.0, 6.0, 6.0), down);
    s.scene().set_style(cube, GridStyle::Ghost { color: [0.2, 1.0, 0.3], alpha: 0.4 });
    let bright = draw(&mut s, Vec3::new(16.0, 6.0, 6.0), down);
    let (a, b) = (sum(middle(&dark)), sum(middle(&bright)));
    assert!(a * 5 < b * 4, "shadow {a}, sun {b}");

    // The preview tints what lies behind it.
    s.scene().set_pose(cube, Vec3::new(15.0, 5.0, 11.0), Quat::IDENTITY);
    let ghost = draw(&mut s, eye, spot);
    s.scene().remove_grid(cube);
    let clean = draw(&mut s, eye, spot);
    assert_ne!(middle(&ghost), middle(&clean));

    // A room without openings is dark, but not black.
    edit(&mut s, &mut g, IVec3::new(40, 16, 40), IVec3::new(80, 48, 80), stone);
    edit(&mut s, &mut g, IVec3::new(44, 16, 44), IVec3::new(76, 44, 76), Mat::AIR);
    let cellar = draw(&mut s, Vec3::new(15.0, 6.0, 13.0), Vec3::new(16.0, 4.0, 17.0));
    let c = sum(middle(&cellar));
    assert!((12..200).contains(&c), "cellar {c}");
    edit(&mut s, &mut g, IVec3::new(40, 16, 40), IVec3::new(80, 48, 80), Mat::AIR);

    // Crumbs are seen and vanish.
    s.world().resource_mut::<Crumbs>().burst(Burst {
        kind: CrumbKind::Dust,
        at: Vec3::new(16.0, 6.0, 9.0),
        radius: 0.4,
        color: [230, 20, 20],
        count: 200,
        speed: 0.2,
    });
    let dust = draw(&mut s, eye, spot);
    assert!(red(middle(&dust)), "dust {:?}", middle(&dust));
    for _ in 0..200 {
        s.draw(&Shot { width: 32, height: 32, warm_up: 2, ..Shot::default() }, |_| {}).expect("a picture");
        if s.world().resource::<Crumbs>().count() == 0 {
            break;
        }
    }
    assert_eq!(s.world().resource::<Crumbs>().count(), 0);

    // Fewer pixels for the drawing, the same picture size and nearly the same picture.
    let full = draw(&mut s, eye, spot);
    s.scene().set_look(Look { resolution: 0.75, ..noon.clone() });
    let small = draw(&mut s, eye, spot);
    assert_eq!(small.pixels.len(), full.pixels.len());
    let apart: u64 = full.pixels.iter().zip(&small.pixels).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    let mean = apart as f32 / full.pixels.len() as f32;
    assert!((0.001..6.0).contains(&mean), "mean difference {mean}");

    // Shaking moves the picture; without it two pictures are the same.
    s.scene().set_look(Look { shake: 1.0, time: 3.3, ..noon.clone() });
    let shaken = draw(&mut s, eye, spot);
    s.scene().set_look(noon);
    let again = draw(&mut s, eye, spot);
    assert_ne!(shaken.pixels, full.pixels);
    assert_eq!(again.pixels, full.pixels, "the same scene gives the same picture");
}
