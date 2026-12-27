//! Draws a small round planet on the real graphics card, without a window, and compares the
//! pictures with the rays of `tp_core`. One test, because every `Studio` needs its own device.

use bevy::math::{IVec3, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use tp_core::testkit::{ground_at, mat, materials, planet};
use tp_core::{Mat, MatTable, PlanetShape, VoxelGrid, WorldShape, hash_u64};
use tp_render::shot::{Picture, Shot, Studio};
use tp_render::{Glow, Look};

const W: u32 = 320;
const H: u32 = 180;

fn draw(s: &mut Studio, eye: Vec3, at: Vec3) -> Picture {
    let shot = Shot { width: W, height: H, eye, look_at: at, view_degrees: 60.0, warm_up: 6, ..Shot::default() };
    s.draw(&shot, |_| {}).expect("a picture")
}

#[derive(Copy, Clone, PartialEq, Debug)]
enum Kind {
    Red,
    Green,
    Other,
    /// Its colour comes partly from its floor, so it is not compared.
    Water,
}

fn seen(p: &Picture, x: u32, y: u32) -> Kind {
    let [r, g, b] = p.pixel(x, y).map(i32::from);
    if r > g * 2 && r > b * 2 {
        Kind::Red
    } else if g * 10 > r * 12 && g * 10 > b * 12 {
        Kind::Green
    } else {
        Kind::Other
    }
}

/// What the rays of the core meet, for every pixel.
fn cast(g: &VoxelGrid, t: &MatTable, eye: Vec3, at: Vec3) -> Vec<Kind> {
    let (red, green) = (mat(t, "wool_red"), mat(t, "grass"));
    let ahead = (at - eye).normalize();
    let right = ahead.cross(eye.normalize());
    assert!(right.length() > 0.05, "straight down there is no upward direction");
    let right = right.normalize();
    let up = right.cross(ahead);
    let k = 30f32.to_radians().tan();
    let ray = |i: u32| {
        let x = ((i % W) as f32 + 0.5) / W as f32 * 2.0 - 1.0;
        let y = 1.0 - ((i / W) as f32 + 0.5) / H as f32 * 2.0;
        let d = ahead + right * (x * k * W as f32 / H as f32) + up * (y * k);
        // It stops at water too: what lies in the sea has the colour of the sea.
        match g.raycast_where(eye, d.normalize(), 500.0, |m| !m.is_air()).map(|h| h.mat) {
            Some(m) if m == red => Kind::Red,
            Some(m) if m == green => Kind::Green,
            Some(Mat::SEA) => Kind::Water,
            _ => Kind::Other,
        }
    };
    (0..W * H).map(ray).collect()
}

/// Compares all pixels whose neighbours show the same. Returns how many were compared, and how
/// many of them were red and wrong.
fn compare(p: &Picture, want: &[Kind]) -> (usize, usize, usize) {
    let at = |x: u32, y: u32| want[(x + y * W) as usize];
    let (mut all, mut red, mut wrong) = (0, 0, 0);
    for y in 2..H - 2 {
        for x in 2..W - 2 {
            let k = at(x, y);
            // Edges are smoothed, and what is nearly black has no colour.
            let black = p.pixel(x, y).iter().all(|c| *c < 24);
            if k == Kind::Water || black || (0..25).any(|i| at(x + i % 5 - 2, y + i / 5 - 2) != k) {
                continue;
            }
            all += 1;
            red += (k == Kind::Red) as usize;
            let got = seen(p, x, y);
            // Sea, sand and sky have many colours. They must only not be red.
            let bad = if k == Kind::Other { got == Kind::Red } else { got != k };
            wrong += bad as usize;
            if bad && wrong % 40 == 1 {
                println!("  at {x} {y}: {:?} instead of {k:?}", p.pixel(x, y));
            }
        }
    }
    (all, red, wrong)
}

fn apart(a: &Picture, b: &Picture) -> f32 {
    let sum: u64 = a.pixels.iter().zip(&b.pixels).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    sum as f32 / a.pixels.len() as f32
}

fn bright(p: &Picture) -> f32 {
    p.pixels.as_chunks::<4>().0.iter().map(|p| p[0] as f32 + p[1] as f32 + p[2] as f32).sum::<f32>()
        / (3 * p.width * p.height) as f32
}

fn fill(g: &mut VoxelGrid, lo: IVec3, size: IVec3, m: Mat) -> Vec<u32> {
    let mut bricks = BTreeSet::new();
    for i in 0..size.element_product() {
        let v = lo + IVec3::new(i % size.x, i / (size.x * size.z), i / size.x % size.z);
        g.set(v, m);
        bricks.extend(g.brick_index_of_voxel(v));
    }
    bricks.into_iter().collect()
}

#[test]
fn render_planet_pictures() {
    let t = materials();
    let red = mat(&t, "wool_red");
    let shape = PlanetShape::TEST;
    let mut g = planet(&t, shape, 5);
    // Red blocks everywhere, many of them on the borders of the faces.
    for k in 0..160u64 {
        let r = |s, n: u64| (hash_u64(9, k, IVec3::ZERO, s) % n) as i32;
        let along = if k % 2 == 0 { r(1, 256) } else { 250 };
        let v = shape.atlas(r(0, 6) as usize, IVec3::new(along, 100, r(2, 256)));
        let foot = ground_at(&g, &t, g.info().center(v));
        let size = IVec3::new(3, 4, 3) + IVec3::new(r(3, 12), r(4, 12), r(5, 12));
        fill(&mut g, v.with_y(foot.y - 2), size, red);
    }
    let r = shape.radius(shape.natural_sea()) as f32;
    let mut s = Studio::new(|_| {});
    s.scene().set_materials(&t);
    s.scene().upload_world(&g);
    let clear = |eye: Vec3| Look { sun_dir: eye.normalize(), haze: 1e5, clouds: 0.0, ..Look::default() };

    // The middle of a face, a border, a point where three faces meet, near and from far away.
    let toward = |x: f32, y: f32, z: f32| Vec3::new(x, y, z).normalize();
    let views = [
        (toward(0.1, 1.0, 0.0), 16.0, toward(0.4, 1.0, 0.2)),
        (toward(1.0, 1.0, 0.1), 14.0, toward(1.0, 0.7, 0.3)),
        (toward(-1.0, 0.9, -0.9), 18.0, toward(-1.0, 1.0, -1.0)),
        (toward(1.0, -1.0, 1.0), 20.0, toward(1.0, -0.8, 0.6)),
        (toward(0.3, -0.5, -1.0), 90.0, toward(0.7, -0.2, -0.6)),
        (toward(-1.0, -1.0, 1.0), 60.0, toward(-0.5, -1.0, 1.0)),
    ];
    let mut red_in_all = 0;
    for (up, height, at) in views {
        let (eye, at) = (up * (r + height), at * r);
        s.scene().set_look(clear(eye));
        let p = draw(&mut s, eye, at);
        let (all, red, wrong) = compare(&p, &cast(&g, &t, eye, at));
        println!("eye {eye:.0}: {all} pixels compared, {red} red, {wrong} wrong");
        assert!(all > 8_000, "a poor view: {all} pixels");
        red_in_all += red;
        assert!(wrong * 2_000 < all, "{wrong} of {all} pixels show something else than the ray meets");
    }

    assert!(red_in_all > 5_000, "{red_in_all} red pixels");

    // What is built and broken is seen from space, also when far areas are drawn in low detail.
    let eye = toward(1.0, 1.0, 1.0) * (r + 70.0);
    s.scene().set_look(clear(eye));
    for detail in [1.0, 0.02] {
        s.scene().set_detail(detail);
        let before = draw(&mut s, eye, Vec3::ZERO);
        let v = g.info().voxel_at(toward(1.0, 1.0, 1.0) * r);
        let foot = ground_at(&g, &t, g.info().center(v));
        let block = v.with_y(foot.y) - IVec3::new(12, 4, 12);
        let old: Vec<Mat> = (0..24 * 24 * 16)
            .map(|i| g.get(block + IVec3::new(i % 24, i / 576, i / 24 % 24)))
            .collect();
        let bricks = fill(&mut g, block, IVec3::new(24, 16, 24), red);
        s.scene().update_bricks(&g, &bricks);
        let built = draw(&mut s, eye, Vec3::ZERO);
        assert_eq!(seen(&built, W / 2, H / 2), Kind::Red, "detail {detail}");
        for (i, m) in old.into_iter().enumerate() {
            let i = i as i32;
            g.set(block + IVec3::new(i % 24, i / 576, i / 24 % 24), m);
        }
        s.scene().update_bricks(&g, &bricks);
        let after = draw(&mut s, eye, Vec3::ZERO);
        assert_ne!(seen(&after, W / 2, H / 2), Kind::Red, "detail {detail}");
        assert!(apart(&before, &after) < 0.01, "detail {detail}: {}", apart(&before, &after));
    }
    s.scene().set_detail(1.0);

    // A tower on the border of two faces becomes a piece. Before it moves the picture is the same.
    let v = shape.atlas(2, IVec3::new(252, 0, 100));
    let foot = ground_at(&g, &t, g.info().center(v));
    let base = v.with_y(foot.y);
    let mut bricks = fill(&mut g, base, IVec3::new(10, 30, 8), red);
    bricks.extend(fill(&mut g, base + IVec3::new(3, 8, 0), IVec3::new(4, 9, 8), Mat::AIR));
    s.scene().update_bricks(&g, &bricks);
    let spot = g.info().center(base + IVec3::new(4, 14, 4));
    let eye = spot + spot.normalize() * 5.0 + spot.normalize().any_orthonormal_vector() * 13.0;
    s.scene().set_look(clear(eye));
    let world = draw(&mut s, eye, spot);
    assert_eq!(seen(&world, W / 2, H / 2 - 20), Kind::Red);
    let mut leaves: BTreeMap<[i32; 3], u64> = BTreeMap::new();
    for i in 0..10 * 30 * 8 {
        let at = base + IVec3::new(i % 10, i / 80, i / 10 % 8);
        let Some(at) = g.info().canon(at) else { continue };
        if g.get(at) == red {
            let q: IVec3 = at & 3;
            *leaves.entry((at >> 2i32).to_array()).or_default() |= 1 << (q.x + 4 * q.z + 16 * q.y);
        }
    }
    let leaves: Vec<_> = leaves.into_iter().map(|(l, m)| (IVec3::from_array(l), m)).collect();
    let (piece, _) = g.copy_out(&leaves);
    let WorldShape::Patch(home) = piece.info().shape else { panic!("not bent") };
    let home = home.home_point().as_vec3();
    let bricks = fill(&mut g, base, IVec3::new(10, 30, 8), Mat::AIR);
    s.scene().update_bricks(&g, &bricks);
    let gone = draw(&mut s, eye, spot);
    let h = s.scene().add_grid(&piece, 0.25);
    s.scene().set_pose(h, home, Quat::IDENTITY);
    let loose = draw(&mut s, eye, spot);
    let (same, other) = (apart(&world, &loose), apart(&world, &gone));
    println!("tower as world and as piece: {same} apart, without it {other}");
    assert!(same < 0.6 && other > same * 8.0, "{same} {other}");
    // Turned to the side it is somewhere else, and still red.
    let turn = Quat::from_axis_angle(eye.normalize(), 1.2);
    s.scene().set_pose(h, spot + turn * (home - spot), turn);
    let turned = draw(&mut s, eye, spot);
    assert!(apart(&world, &turned) > same * 4.0);
    s.scene().remove_grid(h);

    // Day, night, moon and a lamp.
    let look = |sun: Vec3, moon: Vec3| Look { sun_dir: sun, moon_dir: moon, clouds: 0.0, ..Look::default() };
    let up = eye.normalize();
    s.scene().set_look(look(up, -up));
    let day = bright(&draw(&mut s, eye, spot));
    s.scene().set_look(look(-up, up));
    let moon = bright(&draw(&mut s, eye, spot));
    s.scene().set_look(look(-up, -up));
    let night = draw(&mut s, eye, spot);
    let dark = bright(&night);
    println!("day {day}, moon {moon}, dark {dark}");
    assert!(day > moon * 2.0 && moon > dark * 1.1 && dark > 4.0);

    // A lamp behind a wall lights the ground, and the wall throws a shadow if that is wanted.
    let wall = base + IVec3::new(12, -2, -8);
    let bricks = fill(&mut g, wall, IVec3::new(2, 14, 24), red);
    s.scene().update_bricks(&g, &bricks);
    let lamp = Glow { at: g.info().center(base + IVec3::new(4, 6, 4)), color: [1.0, 0.7, 0.4], radius: 14.0 };
    let with = |lamp_shadows| Look { glows: vec![lamp], lamp_shadows, ..look(-up, -up) };
    s.scene().set_look(look(-up, -up));
    let off = draw(&mut s, eye, spot);
    s.scene().set_look(with(false));
    let on = draw(&mut s, eye, spot);
    s.scene().set_look(with(true));
    let shadow = draw(&mut s, eye, spot);
    let brighter = |a: &Picture, b: &Picture| {
        let sum = |p: &[u8; 4]| p[..3].iter().map(|c| *c as i32).sum::<i32>();
        a.pixels.as_chunks::<4>().0.iter().zip(b.pixels.as_chunks::<4>().0).filter(|(a, b)| sum(a) > sum(b) + 24).count()
    };
    let (lit, shaded, wrong) = (brighter(&on, &off), brighter(&on, &shadow), brighter(&shadow, &on));
    println!("the lamp lights {lit} pixels, {shaded} of them lie in a shadow");
    // A few pixels on edges are smoothed in another way.
    assert!(lit > 3_000 && shaded > 150 && shaded < lit && wrong < 20, "{lit} {shaded} {wrong}");
    let bricks = fill(&mut g, wall, IVec3::new(2, 14, 24), Mat::AIR);
    s.scene().update_bricks(&g, &bricks);
    s.scene().set_look(clear(eye));
    let gone = draw(&mut s, eye, spot);

    // From the island to the planet and back: other buffer, other shaders.
    let mut flat = tp_core::testkit::flat_64(&t);
    fill(&mut flat, IVec3::new(120, 32, 120), IVec3::splat(16), red);
    s.scene().set_look(Look::default());
    s.scene().upload_world(&flat);
    let island = draw(&mut s, Vec3::new(32.0, 12.0, 20.0), Vec3::new(32.0, 10.0, 32.0));
    assert_eq!(seen(&island, W / 2, H / 2), Kind::Red);
    s.scene().set_look(clear(eye));
    s.scene().upload_world(&g);
    let back = draw(&mut s, eye, spot);
    assert!(apart(&back, &gone) < 0.01, "{}", apart(&back, &gone));
}
