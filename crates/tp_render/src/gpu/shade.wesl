// Colours: sky, water, glass and the light on a voxel.

import tp_render::gpu::data::{
    Space, Walk, data, f, v3, i3, has_sea, has_support, has_wave, lamp_shadows, up_at, sea_height, sun_dir, time, pixel,
    material, is_clear, is_liquid, world_space, grid_space, grid_point, grid_dir, mat_at, leaf_top, hash3
};
import tp_render::gpu::bent::{
    world_enter, world_walk, world_local, world_normal, world_point, world_light, grid_light, sky_light, solid_at,
    material_at, beside
};
import tp_render::gpu::air::{Air, FAR, air_at, air_of_eye, sky_plain, sky, veil, haze, cloud_shade, side_a};

const PI: f32 = 3.14159265;

// ---- light ----

/// Share of the light from far away (sun or moon) that the moving grids and the clouds let
/// through.
fn grids_light(p: vec3<f32>, d: vec3<f32>) -> f32 {
    var light = cloud_shade(p, d);
    let count = data[23];
    if count == 0u { return light; }
    // One ball around all grids.
    let ball = v3(36u) - p;
    let along = max(dot(ball, d), 0.0);
    let miss = ball - d * along;
    if dot(miss, miss) > f(39u) * f(39u) { return light; }
    for (var i = 0u; i < count; i++) {
        let g = data[192u + i];
        light *= grid_light(g, grid_point(g, p), grid_dir(g, d), FAR);
        if light <= 0.0 { return 0.0; }
    }
    return light;
}

/// Share of the light from far away that reaches the surface of water or glass.
@if(!TP_PLANET)
fn surface_light(p: vec3<f32>, d: vec3<f32>) -> f32 {
    let light = world_light(p, d, FAR, false);
    if light <= 0.0 { return 0.0; }
    return light * grids_light(p, d);
}
/// On the planet moving grids throw no shadow on water, only on its floor.
@if(TP_PLANET)
fn surface_light(p: vec3<f32>, d: vec3<f32>) -> f32 {
    return world_light(p, d, FAR, false) * cloud_shade(p, d);
}

/// Corner darkening from the 8 voxels around the face, 0 to 1.
fn corners(s: Space, v: vec3<i32>, n: vec3<i32>, p: vec3<f32>) -> f32 {
    let front = v + n;
    var a = vec3(1, 0, 0);
    var b = vec3(0, 1, 0);
    if n.x != 0 { a = vec3(0, 0, 1); } else if n.y != 0 { b = vec3(0, 0, 1); }
    let q = p - vec3<f32>(v);
    let uv = clamp(vec2(dot(q, vec3<f32>(a)), dot(q, vec3<f32>(b))), vec2(0.0), vec2(1.0));
    let l = f32(solid_at(s, front - a));
    let r = f32(solid_at(s, front + a));
    let dn = f32(solid_at(s, front - b));
    let u = f32(solid_at(s, front + b));
    let ld = max(f32(solid_at(s, front - a - b)), l * dn);
    let rd = max(f32(solid_at(s, front + a - b)), r * dn);
    let lu = max(f32(solid_at(s, front - a + b)), l * u);
    let ru = max(f32(solid_at(s, front + a + b)), r * u);
    let c = vec4(l + dn + ld, r + dn + rd, l + u + lu, r + u + ru);
    let k = mix(mix(c.x, c.y, uv.x), mix(c.z, c.w, uv.x), uv.y);
    return 1.0 - 0.21 * k;
}

/// Lighter rims where a face ends in the open. Only close to the eye.
fn rims(s: Space, v: vec3<i32>, n: vec3<i32>, p: vec3<f32>, width: f32) -> f32 {
    var a = vec3(1, 0, 0);
    var b = vec3(0, 1, 0);
    if n.x != 0 { a = vec3(0, 0, 1); } else if n.y != 0 { b = vec3(0, 0, 1); }
    let q = p - vec3<f32>(v);
    let uv = vec2(dot(q, vec3<f32>(a)), dot(q, vec3<f32>(b)));
    var rim = 0.0;
    if uv.x < width && !solid_at(s, v - a) { rim = 1.0; }
    if uv.x > 1.0 - width && !solid_at(s, v + a) { rim = 1.0; }
    if uv.y < width && !solid_at(s, v - b) { rim = 1.0; }
    if uv.y > 1.0 - width && !solid_at(s, v + b) { rim = 1.0; }
    return rim;
}

/// 1 along the outer edges of a body of glass or ice, so that its shape can be read.
fn glass_edge(s: Space, v: vec3<i32>, n: vec3<i32>, p: vec3<f32>, m: u32, t: f32) -> f32 {
    if t > 200.0 || all(n == vec3(0)) { return 0.0; }
    var a = vec3(1, 0, 0);
    var b = vec3(0, 1, 0);
    if n.x != 0 { a = vec3(0, 0, 1); } else if n.y != 0 { b = vec3(0, 0, 1); }
    let q = p - vec3<f32>(v);
    let uv = vec2(dot(q, vec3<f32>(a)), dot(q, vec3<f32>(b)));
    let width = 0.14;
    var edge = 0.0;
    if uv.x < width && material_at(s, v - a) != m { edge = 1.0; }
    if uv.x > 1.0 - width && material_at(s, v + a) != m { edge = 1.0; }
    if uv.y < width && material_at(s, v - b) != m { edge = 1.0; }
    if uv.y > 1.0 - width && material_at(s, v + b) != m { edge = 1.0; }
    return edge * smoothstep(200.0, 100.0, t);
}

struct Surface {
    /// Point and normal in the world.
    p: vec3<f32>,
    n: vec3<f32>,
    albedo: vec3<f32>,
    glow: f32,
    /// 0 = dull, 1 = glass, 2 = metal.
    shine: u32,
    corner: f32,
    /// Rays toward the light start this much higher.
    lift: vec3<f32>,
}

fn ambient(air: Air, n: vec3<f32>, light: f32) -> vec3<f32> {
    let h = dot(n, air.up) * 0.5 + 0.5;
    let from_sky = mix(air.edge, air.top, 0.35) * 0.80;
    let from_ground = air.edge * vec3(0.52, 0.42, 0.30);
    let l = light * light;
    var always = vec3(0.17, 0.175, 0.20);
    if air.day < 1.0 {
        // At night the ground is dark blue, but never black. A cave is the same day and night.
        always = mix(always, mix(vec3(0.040, 0.050, 0.086), always, air.day), l);
        always += vec3(0.16, 0.055, 0.05) * (air.dusk * l * 0.55);
    }
    return mix(from_ground, from_sky, h) * l + always;
}

struct Lamps {
    sum: vec3<f32>,
    /// The strongest one: its light, and the place of its words.
    best: vec3<f32>,
    at: u32,
}

fn glow_light(p: vec3<f32>, n: vec3<f32>) -> Lamps {
    var l = Lamps(vec3(0.0), vec3(0.0), 0u);
    let count = data[19];
    for (var i = 0u; i < count; i++) {
        let at = constants::TP_GLOWS + i * 8u;
        let to = v3(at) - p;
        let r = f(at + 3u);
        let d2 = dot(to, to);
        if d2 < r * r {
            let x = 1.0 - sqrt(d2) / r;
            let side = clamp(dot(n, to) / max(sqrt(d2), 0.01) * 0.6 + 0.4, 0.0, 1.0);
            let one = v3(at + 4u) * (x * x * side);
            l.sum += one;
            if one.x + one.y + one.z > l.best.x + l.best.y + l.best.z {
                l.best = one;
                l.at = at;
            }
        }
    }
    return l;
}

fn lit(s: Surface, d: vec3<f32>) -> vec3<f32> {
    let air = air_at(up_at(s.p));
    let sun = air.toward;
    let facing = dot(s.n, sun);
    let o = s.p + s.n * 0.02 + s.lift;
    var direct = 0.0;
    var lamps = glow_light(s.p, s.n);
    // One ray to the sun or the moon, and one to the strongest lamp.
    for (var i = 0; i < 2; i++) {
        if i == 0 {
            if facing <= 0.0 || air.light.x <= 0.0 { continue; }
        } else if !lamp_shadows() || lamps.best.x + lamps.best.y + lamps.best.z <= 0.004 {
            break;
        }
        let to = v3(lamps.at) - s.p;
        let away = length(to);
        let light = world_light(o, select(sun, to / away, i == 1), select(FAR, away - 0.7, i == 1), i == 1);
        if i == 0 { direct = light; } else if away > 0.8 { lamps.sum -= lamps.best * (1.0 - light); }
    }
    if direct > 0.0 { direct *= facing * grids_light(o, sun); }
    // Many lights together get bright slowly, or a burning hut would be plain white.
    let all = max(lamps.sum, vec3(0.0)) * 2.2;
    let glow = all / (1.0 + 0.55 * max(all.x, max(all.y, all.z)));

    let open = sky_light(s.p + s.n * 2.2);
    let sunlight = air.light * 1.42;
    var from_far = sunlight * direct + ambient(air, s.n, open) * s.corner;
    if air.day < 1.0 {
        // Eyes see less colour at night, and more blue.
        let grey = dot(s.albedo, vec3(0.3, 0.6, 0.1)) * vec3(0.78, 0.98, 1.30);
        from_far *= mix(vec3(1.0), grey / max(s.albedo, vec3(0.02)), (1.0 - air.day) * 0.45 * open);
    }
    var col = s.albedo * (from_far + glow * (0.5 + 0.5 * s.corner));
    if s.shine != 0u {
        let r = reflect(d, s.n);
        let fresnel = pow(1.0 - max(-dot(d, s.n), 0.0), 4.0);
        let strength = select(0.04 + 0.5 * fresnel, 0.22 + 0.5 * fresnel, s.shine == 2u);
        let tint = select(vec3(1.0), s.albedo * 1.6, s.shine == 2u);
        col += tint * strength * (sky_plain(air, r) * open * open + sunlight * direct * pow(max(dot(r, sun), 0.0), 40.0) * 3.0);
    }
    return col + s.albedo * s.glow * 3.4 + wave_glow(s.p) * s.albedo;
}

/// Colour of one voxel: between the two colours of its material, the same in every picture.
/// Far away, where a voxel is smaller than a pixel, all get the middle colour.
fn voxel_colour(a: vec3<f32>, b: vec3<f32>, v: vec3<i32>, t: f32) -> vec3<f32> {
    let k = mix(hash3(v), 0.5, smoothstep(250.0, 900.0, t));
    return mix(a, b, k);
}

fn shine_of(flags: u32) -> u32 {
    if (flags & 4u) != 0u { return 2u; }
    return select(0u, 1u, (flags & 8u) != 0u);
}

/// Colours for the raised Heart and for the support view. Only for the world.
fn world_paint(albedo: vec3<f32>, p: vec3<f32>, v: vec3<i32>) -> vec3<f32> {
    var col = albedo;
    if has_wave() {
        let away = length(p - v3(24u)) - f(27u);
        let grey = dot(col, vec3(0.3, 0.6, 0.1));
        let awake = max(mix(vec3(grey), col, 1.1), vec3(0.0)) * 1.05;
        col = mix(col, awake, smoothstep(2.0, -14.0, away));
    }
    if has_support() {
        let from_ = i3(28u);
        let q = (beside(from_ * 4, v) >> vec3(2u)) - from_;
        let size = i3(32u);
        if all(q >= vec3(0)) && all(q < size) {
            let i = u32(q.x + size.x * (q.z + size.z * q.y));
            let level = (data[constants::TP_SUPPORT + (i >> 2u)] >> ((i & 3u) * 8u)) & 255u;
            if level != 255u {
                let x = f32(level) / 254.0;
                let safe = vec3(0.08, 0.62, 0.16);
                let half = vec3(0.95, 0.66, 0.05);
                let limit = vec3(0.9, 0.05, 0.03);
                let c = select(mix(half, limit, x * 2.0 - 1.0), mix(safe, half, x * 2.0), x < 0.5);
                let light = dot(col, vec3(0.3, 0.6, 0.1));
                col = mix(col, c * (0.55 + light), 0.82);
            }
        }
    }
    return col;
}

fn wave_glow(p: vec3<f32>) -> vec3<f32> {
    if !has_wave() { return vec3(0.0); }
    let away = length(p - v3(24u)) - f(27u);
    let band = exp(-away * away / 40.0);
    return vec3(1.0, 0.62, 0.28) * band * 1.1;
}

// ---- the world along one ray ----

struct March {
    t: f32,
    v: vec3<i32>,
    n: vec3<i32>,
    mat: u32,
    hit: bool,
    /// Light from behind is multiplied by this ...
    through: vec3<f32>,
    /// ... and this is added: reflections and the colour of water.
    add: vec3<f32>,
    /// Haze up to this distance is in `through` and `add` already.
    hazed: f32,
}

@if(!TP_PLANET)
fn water_normal(p: vec3<f32>, v: vec3<i32>, t: f32) -> vec3<f32> {
    let u = up_at(p);
    let a = side_a(u);
    let b = cross(u, a);
    // Read once per voxel, so that the water is as blocky as the land.
    let q = (floor(vec2(dot(p, a), dot(p, b)) + 0.01) + 0.5) * 0.25;
    let s = time();
    // Four waves that run in different directions. Weaker far away, or the sea would flicker.
    var g = vec2(0.42, 0.18) * cos(dot(q, vec2(0.42, 0.18)) * 2.1 + s * 1.1) * 0.14;
    g += vec2(-0.21, 0.55) * cos(dot(q, vec2(-0.21, 0.55)) * 3.3 + s * 1.5) * 0.14;
    g += vec2(0.83, -0.41) * cos(dot(q, vec2(0.83, -0.41)) * 4.7 - s * 2.1) * 0.11;
    g += vec2(-0.71, -0.92) * cos(dot(q, vec2(-0.71, -0.92)) * 6.1 + s * 2.6) * 0.09;
    let k = 0.55 / (1.0 + t * 0.004) * smoothstep(900.0, 250.0, t);
    return normalize(u - (a * g.x + b * g.y) * k);
}

/// The waves run through space, so they have no seams on a round sea.
@if(TP_PLANET)
fn water_normal(p: vec3<f32>, v: vec3<i32>, t: f32) -> vec3<f32> {
    let u = up_at(p);
    let k = 0.62 / (1.0 + t * 0.004) * smoothstep(900.0, 250.0, t);
    if k <= 0.0 { return u; }
    let q = world_point(v) * 0.25;
    let s = time();
    var g = vec3(0.42, 0.18, 0.31) * (cos(dot(q, vec3(0.42, 0.18, 0.31)) * 2.1 + s * 1.1) * 0.14);
    g += vec3(-0.21, 0.35, 0.45) * (cos(dot(q, vec3(-0.21, 0.35, 0.45)) * 3.3 + s * 1.5) * 0.14);
    g += vec3(0.63, -0.41, 0.52) * (cos(dot(q, vec3(0.63, -0.41, 0.52)) * 4.7 - s * 2.1) * 0.11);
    g += vec3(-0.71, -0.62, 0.66) * (cos(dot(q, vec3(-0.71, -0.62, 0.66)) * 6.1 + s * 2.6) * 0.09);
    g += vec3(0.95, 0.55, -0.62) * (cos(dot(q, vec3(0.95, 0.55, -0.62)) * 5.3 + s * 2.3) * 0.08);
    return normalize(u - (g - u * dot(g, u)) * k);
}

/// Everything that is mirrored in water or glass: only the sky, which is cheap.
fn mirror(air: Air, p: vec3<f32>, d: vec3<f32>, n: vec3<f32>, sun: f32, power: f32) -> vec3<f32> {
    var r = reflect(d, n);
    let h = dot(r, air.up);
    if h < 0.02 { r = normalize(r + air.up * (0.02 - h)); }
    let glint = pow(max(dot(r, air.toward), 0.0), power) * 5.0 * sun;
    return sky_plain(air, r) + air.light * glint;
}

/// Seen from far away the small waves spread the picture of the sun over the sea.
@if(TP_PLANET)
fn water_power(t: f32) -> f32 { return mix(160.0, 26.0, smoothstep(150.0, 1200.0, t)); }
@if(!TP_PLANET)
fn water_power(t: f32) -> f32 { return 160.0; }

fn liquid_depth(m: u32, metres: f32) -> vec3<f32> {
    let c = material(m).a;
    return exp(-((1.0 - c) * (1.0 - c) * 0.21 + 0.03) * metres);
}

/// 0 at the sides of the world, 1 from 30 m inside. The floor of the sea fades out toward
/// the sides, because the sea around the world has none.
fn away_from_side(p: vec3<f32>) -> f32 {
    let size = vec3<f32>(i3(0u));
    let gap = min(p, size - p) + abs(up_at(p)) * 1e6;
    return smoothstep(0.0, 120.0, min(gap.x, min(gap.y, gap.z)));
}

/// The open sea around the world: deep water without a floor.
@if(!TP_PLANET)
fn deep_sea(p: vec3<f32>, d: vec3<f32>, t: f32) -> vec3<f32> {
    let air = air_at(up_at(p));
    let n = water_normal(p, vec3(0), t);
    let sun = surface_light(p + air.up * 0.02, air.toward);
    let fresnel = 0.03 + 0.97 * pow(1.0 - max(-dot(d, n), 0.0), 5.0);
    let body = sea_colour(air, 2u, sun, 1.0);
    return mix(body, mirror(air, p, d, n, sun, 160.0), min(fresnel, 0.9));
}

fn sea_colour(air: Air, m: u32, sun: f32, open: f32) -> vec3<f32> {
    return material(m).a * (air.light * sun * 0.75 + air.top * 0.55 * open + 0.02 * (0.3 + 0.7 * air.day));
}

/// Follows a ray of the eye through air, water and glass to the first opaque voxel.
fn march(o: vec3<f32>, d: vec3<f32>, t_max: f32) -> March {
    let s = world_space();
    let eye_air = air_of_eye(o, d);
    // The air where the ray last met water.
    var air = eye_air;
    let u = air.up;
    var m = March(FAR, vec3(0), vec3(0), 0u, false, vec3(1.0), vec3(0.0), 0.0);
    var w = world_enter(o, d);

    // Where the ray meets the sea outside the world box.
    var t_sea = FAR;
    if has_sea() {
        let h = sea_height() - dot(o, u);
        let k = dot(d, u);
        if h < 0.0 && k < -1e-6 { t_sea = h / k; }
        if t_sea < FAR {
            let p = o + d * t_sea;
            let flat_lo = vec3<f32>(s.lo) - 1e6 * abs(u);
            let flat_hi = vec3<f32>(s.hi) + 1e6 * abs(u);
            if all(p > flat_lo) && all(p < flat_hi) { t_sea = FAR; }
        }
    }

    var medium = 0u;
    var since = 0.0;
    var sun = 0.0;
    var open = 1.0;
    if w.found && w.t < t_sea {
        if w.t == 0.0 {
            // The eye can be inside water or glass.
            let first = mat_at(s, w.v);
            if is_clear(first) {
                medium = first;
                open = sky_light(o);
                sun = 0.6 * open;
            }
        }
        for (var i = 0; i < 10; i++) {
            w = world_walk(o, d, w, medium, min(t_max, t_sea), true);
            let t = min(w.t, t_max);
            if is_liquid(medium) { m.hazed = t; }
            if medium != 0u {
                // Leaving a see-through material: it colours what lies behind.
                let metres = (t - since) * 0.25;
                if is_liquid(medium) {
                    let at_edge = has_sea() && !w.found && w.t < t_max;
                    var keep = select(liquid_depth(medium, metres), vec3(0.0), at_edge);
                    if medium == 2u && has_sea() { keep *= away_from_side(o + d * t); }
                    m.add += m.through * (1.0 - keep) * sea_colour(air, medium, sun, open);
                    m.through *= keep;
                    if w.found && w.mat != 0u && !is_clear(w.mat) && t < 900.0 {
                        // Foam where the water ends at the shore.
                        let deep = metres * abs(dot(d, up_at(o + d * t)));
                        let wob = 0.10 + 0.07 * sin(time() * 1.3 + f32(w.v.x) * 0.35 + f32(w.v.z) * 0.27);
                        let foam = smoothstep(wob + 0.16, wob, deep) * 0.55 * open;
                        m.add += m.through * foam * (0.35 + 0.65 * sun);
                        m.through *= 1.0 - foam;
                    }
                } else {
                    m.through *= exp(-(1.0 - material(medium).b) * (0.35 + metres * 0.9));
                }
            }
            if !w.found { break; }
            if w.mat != 0u && !is_clear(w.mat) {
                m.t = w.t;
                m.v = w.v;
                m.n = w.n;
                m.mat = mat_at(s, w.v);
                if m.mat == 0u { m.mat = leaf_top(s, w.v); }
                m.hit = true;
                return m;
            }
            // A new surface: water, glass or, seen from inside, air.
            let both_liquid = is_liquid(medium) && is_liquid(w.mat);
            if !both_liquid && w.mat != 0u {
                let p = o + d * w.t;
                // The air in front of this surface.
                let v = veil(eye_air, o, d, m.hazed, w.t);
                m.add += m.through * v.light;
                m.through *= v.keep;
                m.hazed = max(w.t, m.hazed);
                air = air_at(up_at(p));
                var n = world_normal(w.v, w.n, p);
                open = sky_light(p + n * 1.5);
                sun = 0.0;
                if air.light.x > 0.0 { sun = open * surface_light(p + n * 0.02, air.toward); }
                if is_liquid(w.mat) {
                    if dot(n, air.up) > 0.5 { n = water_normal(p, w.v, w.t); }
                    let fresnel = 0.03 + 0.97 * pow(1.0 - max(-dot(d, n), 0.0), 5.0);
                    let r = min(fresnel, 0.9);
                    m.add += m.through * r * mirror(air, p, d, n, sun, water_power(w.t)) * open;
                    m.through *= 1.0 - r;
                } else {
                    let fresnel = 0.05 + 0.6 * pow(1.0 - max(-dot(d, n), 0.0), 4.0);
                    let edge = glass_edge(s, w.v, w.n, world_local(p, w.v), w.mat, w.t);
                    let body = material(w.mat).a * (air.light * sun * 0.7 + air.top * open) * (0.10 + 0.45 * edge);
                    m.add += m.through * (fresnel * mirror(air, p, d, n, sun, 90.0) * open + body);
                    m.through *= 0.92 - fresnel;
                }
            }
            medium = w.mat;
            since = w.t;
        }
    }
    @if(!TP_PLANET)
    if t_sea < t_max && t_sea < FAR && max(max(m.through.x, m.through.y), m.through.z) > 0.004 {
        let p = o + d * t_sea;
        m.add += m.through * haze(eye_air, deep_sea(p, d, t_sea), o, d, m.hazed, t_sea);
        m.through = vec3(0.0);
        m.t = t_sea;
        m.hit = false;
        m.mat = 2u;
    }
    return m;
}

/// Where a ray met a voxel of the world, without rounding errors on the island.
@if(!TP_PLANET)
fn hit_point(o: vec3<f32>, d: vec3<f32>, m: March) -> vec3<f32> {
    // Exactly onto the face, or rays that start here could begin inside the voxel.
    return select(o + d * m.t, vec3<f32>(m.v + max(m.n, vec3(0))), m.n != vec3(0));
}
@if(TP_PLANET)
fn hit_point(o: vec3<f32>, d: vec3<f32>, m: March) -> vec3<f32> { return o + d * m.t; }

/// Where steps of the ground are smaller than a pixel, they would shimmer as lines around every
/// hill. From there on the ground takes the light like a smooth one.
@if(!TP_PLANET)
fn far_normal(n: vec3<f32>, p: vec3<f32>, t: f32) -> vec3<f32> { return n; }
@if(TP_PLANET)
fn far_normal(n: vec3<f32>, p: vec3<f32>, t: f32) -> vec3<f32> {
    let k = smoothstep(0.35, 1.3, t * pixel) * 0.94;
    if k <= 0.0 { return n; }
    return normalize(mix(n, up_at(p), k));
}

/// The opaque world voxel that a march found, ready to be lit.
fn world_surface(o: vec3<f32>, d: vec3<f32>, m: March) -> Surface {
    let s = world_space();
    let p = hit_point(o, d, m);
    let local = world_local(p, m.v);
    let n = world_normal(m.v, m.n, p);
    let mat = material(m.mat);
    var albedo = voxel_colour(mat.a, mat.b, m.v, m.t);
    albedo = world_paint(albedo, p, m.v);
    var corner = 1.0;
    if any(m.n != vec3(0)) { corner = corners(s, m.v, m.n, local); }
    if m.t < 120.0 && any(m.n != vec3(0)) {
        albedo *= 1.0 + 0.16 * rims(s, m.v, m.n, local, 0.07) * smoothstep(120.0, 60.0, m.t);
    }
    // The same for the small shadows of single steps.
    var lift = vec3(0.0);
    @if(TP_PLANET) {
        let far = smoothstep(0.35, 1.3, m.t * pixel);
        corner = mix(corner, 1.0, far * 0.8);
        lift = up_at(p) * (far * 2.5);
    }
    return Surface(p, far_normal(n, p, m.t), albedo, mat.glow, shine_of(mat.flags), corner, lift);
}

/// What the ray sees behind water and glass: something lit at the distance `t`, or the sky.
fn behind(air: Air, m: March, o: vec3<f32>, d: vec3<f32>, solid: bool, s: Surface, t: f32) -> vec3<f32> {
    if solid { return haze(air, lit(s, d), o, d, m.hazed, t); }
    if max(max(m.through.x, m.through.y), m.through.z) < 0.002 { return vec3(0.0); }
    return sky(air, o, d);
}
