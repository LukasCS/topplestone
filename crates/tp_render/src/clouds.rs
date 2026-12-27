//! Tables that a planet needs on the graphics card: tangents and the map of its clouds.

use crate::layout::{CLOUD_CELLS, CLOUDS_LEN, TANS_LEN};
use bevy::math::{DVec3, IVec3};
use tp_core::{PlanetShape, hash01};

/// For each border between two voxels along a face the tangent of its angle, as `f32` bits.
pub fn tangents(p: &PlanetShape) -> Vec<u32> {
    let y = (p.layers / 2) as f64;
    let middle = p.face as f64 * 0.5;
    let [a, n, _] = PlanetShape::axes(0);
    (0..TANS_LEN.min(p.face as u32 + 1))
        .map(|i| {
            // The border on the face itself, seen from the middle of the planet.
            let cell = p.atlas(0, IVec3::new((i as i32).min(p.face - 1), 0, p.face / 2));
            let corner = p.atlas(0, IVec3::ZERO).as_dvec3();
            let at = p.point_of(cell, corner + DVec3::new(i as f64, y, middle));
            ((at.dot(a) / at.dot(n)) as f32).to_bits()
        })
        .collect()
}

fn noise(p: DVec3, salt: u32) -> f64 {
    let i = p.floor();
    let q = p - i;
    let u = q * q * (3.0 - 2.0 * q);
    let mut sum = 0.0;
    for k in 0..8 {
        let o = IVec3::new(k & 1, k >> 1 & 1, k >> 2);
        let w = |axis: usize| if o[axis] == 1 { u[axis] } else { 1.0 - u[axis] };
        sum += hash01(17, 0, i.as_ivec3() + o, salt) as f64 * w(0) * w(1) * w(2);
    }
    sum
}

/// Thickness of the clouds, 0 to 255, for 96 x 96 cells on each of the six faces. Four bytes in
/// a word. Order: x + 96 z + 96 * 96 * face.
pub fn map() -> Vec<u32> {
    let n = CLOUD_CELLS as i32;
    let mut out = vec![0u32; CLOUDS_LEN as usize];
    for i in 0..(6 * n * n) as usize {
        let (face, z, x) = (i / (n * n) as usize, i as i32 / n % n, i as i32 % n);
        let [a, up, b] = PlanetShape::axes(face);
        let tan = |v: i32| (((v as f64 + 0.5) / n as f64 * 2.0 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
        let p = (a * tan(x) + up + b * tan(z)).normalize();
        // Large fields of clouds and large clear parts, with ragged edges.
        let field = noise(p * 2.3 + 5.0, 1);
        let heap = noise(p * 6.5 + 9.0, 2) * 0.62 + noise(p * 15.0, 3) * 0.38;
        let thick = heap + (field - 0.5) * 0.80 - 0.70;
        let steps = (thick * 22.0).ceil().clamp(0.0, 4.0) as u32;
        out[i / 4] |= (steps * 63) << (i % 4 * 8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_planet_tables() {
        for p in [PlanetShape::BIG, PlanetShape::SMALL, PlanetShape::TEST] {
            let t: Vec<f32> = tangents(&p).into_iter().map(f32::from_bits).collect();
            assert_eq!(t.len() as i32, p.face + 1);
            for (i, t) in t.iter().enumerate() {
                let want = ((2.0 * i as f64 / p.face as f64 - 1.0) * std::f64::consts::FRAC_PI_4).tan();
                assert!((*t as f64 - want).abs() < 1e-7, "{i}: {t} {want}");
            }
        }
        let cells = map();
        let covered = cells.iter().flat_map(|w| w.to_le_bytes()).filter(|b| *b > 0).count();
        let share = covered as f32 / (cells.len() * 4) as f32;
        println!("clouds cover {share}");
        assert!((0.12..0.4).contains(&share), "{share}");
    }
}
