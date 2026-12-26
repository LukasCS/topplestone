// Colours: sky, water, glass and the light on a voxel.

import tp_render::gpu::data::{
    Space, Walk, data, f, v3, i3, has_sea, has_support, has_wave, up, sea_height, sun_dir, time,
    material, is_clear, is_liquid, world_space, grid_space, grid_point, grid_dir, mat_at, opaque_at,
    enter, walk, light_through, sky_light, hash3
};

const PI: f32 = 3.14159265;
const FAR: f32 = 1e9;

// ---- sky ----

fn noise2(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let q = fract(p);
    let u = q * q * (3.0 - 2.0 * q);
    let a = hash3(vec3(i, 7));
    let b = hash3(vec3(i + vec2(1, 0), 7));
    let c = hash3(vec3(i + vec2(0, 1), 7));
    let d = hash3(vec3(i + vec2(1, 1), 7));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// Two directions that span the ground.
fn side_a() -> vec3<f32> {
    let u = up();
    return normalize(select(vec3(1.0, 0.0, 0.0) - u * u.x, vec3(0.0, 0.0, 1.0) - u * u.z, abs(u.x) > 0.7));
}

/// The sky without sun disc and clouds. Haze takes this colour too.
fn sky_plain(d: vec3<f32>) -> vec3<f32> {
    let h = dot(d, up());
    let edge = v3(20u);
    let col = mix(edge, v3(16u), pow(clamp(h, 0.0, 1.0), 0.55));
    let warm = pow(max(dot(d, sun_dir()), 0.0), 6.0);
    return col + v3(12u) * warm * 0.12;
}

/// 0 = clear, 1 = thick cloud. `p` in metres on the cloud plane.
fn cloud(p: vec2<f32>) -> f32 {
    // Blocky clouds that fit the voxels: the noise is read once per 9 m cell.
    let q = (floor(p / 9.0) + 0.5) * 9.0;
    let n = noise2(q / 150.0) * 0.62 + noise2(q / 52.0 + 31.0) * 0.28 + noise2(q / 21.0 + 77.0) * 0.1;
    return smoothstep(0.55, 0.66, n);
}

fn sky(o: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    var col = sky_plain(d);
    let u = up();
    let h = dot(d, u);
    let s = dot(d, sun_dir());
    let sun = v3(12u);
    col += sun * (pow(max(s, 0.0), 180.0) * 0.35 + smoothstep(0.9990, 0.9994, s) * 9.0);
    if h > 0.015 {
        let a = side_a();
        let b = cross(u, a);
        let height = 190.0 - dot(o, u) * 0.25;
        if height > 0.0 {
            let p = o * 0.25 + d * (height / h);
            let q = vec2(dot(p, a), dot(p, b)) + vec2(time() * 1.6, time() * 0.5);
            let thick = cloud(q);
            if thick > 0.0 {
                // The side away from the sun is a little darker.
                let toward = vec2(dot(sun_dir(), a), dot(sun_dir(), b));
                let shade = cloud(q + toward * 16.0);
                let lit = mix(vec3(1.08, 1.06, 1.03), mix(v3(16u), vec3(0.86), 0.7), shade * 0.5);
                col = mix(col, lit, thick * 0.85 * smoothstep(0.015, 0.16, h));
            }
        }
    }
    return col;
}

/// Haze between the distances `from` and `t` along the ray.
fn haze(col: vec3<f32>, d: vec3<f32>, start: f32, t: f32) -> vec3<f32> {
    let k = 1.0 - exp(pow(start / f(15u), 1.6) - pow(max(t, start) / f(15u), 1.6));
    return mix(col, sky_plain(normalize(vec3(d) + up() * 0.02)), k);
}

// ---- light ----

/// Share of sun light that reaches a point of the world. `skip` = grid that is tested already.
fn sun_light(p: vec3<f32>) -> f32 {
    let d = sun_dir();
    var light = light_through(world_space(), p, d, FAR);
    if light <= 0.0 { return 0.0; }
    let count = data[23];
    if count == 0u { return light; }
    // One ball around all grids.
    let ball = v3(36u) - p;
    let along = max(dot(ball, d), 0.0);
    let miss = ball - d * along;
    if dot(miss, miss) > f(39u) * f(39u) { return light; }
    for (var i = 0u; i < count; i++) {
        let g = data[192u + i];
        light *= light_through(grid_space(g), grid_point(g, p), grid_dir(g, d), FAR);
        if light <= 0.0 { return 0.0; }
    }
    return light;
}

/// Corner darkening from the 8 voxels around the face, 0 to 1.
fn corners(s: Space, v: vec3<i32>, n: vec3<i32>, p: vec3<f32>) -> f32 {
    let front = v + n;
    var a = vec3(1, 0, 0);
    var b = vec3(0, 1, 0);
    if n.x != 0 { a = vec3(0, 0, 1); } else if n.y != 0 { b = vec3(0, 0, 1); }
    let q = p - vec3<f32>(v);
    let uv = clamp(vec2(dot(q, vec3<f32>(a)), dot(q, vec3<f32>(b))), vec2(0.0), vec2(1.0));
    let l = f32(opaque_at(s, front - a));
    let r = f32(opaque_at(s, front + a));
    let dn = f32(opaque_at(s, front - b));
    let u = f32(opaque_at(s, front + b));
    let ld = max(f32(opaque_at(s, front - a - b)), l * dn);
    let rd = max(f32(opaque_at(s, front + a - b)), r * dn);
    let lu = max(f32(opaque_at(s, front - a + b)), l * u);
    let ru = max(f32(opaque_at(s, front + a + b)), r * u);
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
    if uv.x < width && !opaque_at(s, v - a) { rim = 1.0; }
    if uv.x > 1.0 - width && !opaque_at(s, v + a) { rim = 1.0; }
    if uv.y < width && !opaque_at(s, v - b) { rim = 1.0; }
    if uv.y > 1.0 - width && !opaque_at(s, v + b) { rim = 1.0; }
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
    if uv.x < width && mat_at(s, v - a) != m { edge = 1.0; }
    if uv.x > 1.0 - width && mat_at(s, v + a) != m { edge = 1.0; }
    if uv.y < width && mat_at(s, v - b) != m { edge = 1.0; }
    if uv.y > 1.0 - width && mat_at(s, v + b) != m { edge = 1.0; }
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
}

fn ambient(n: vec3<f32>, light: f32) -> vec3<f32> {
    let h = dot(n, up()) * 0.5 + 0.5;
    let from_sky = mix(v3(20u), v3(16u), 0.35) * 0.80;
    let from_ground = v3(20u) * vec3(0.52, 0.42, 0.30);
    let l = light * light;
    return mix(from_ground, from_sky, h) * l + vec3(0.17, 0.175, 0.20);
}

fn glow_light(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3(0.0);
    let count = data[19];
    for (var i = 0u; i < count; i++) {
        let at = 64u + i * 8u;
        let to = v3(at) - p;
        let r = f(at + 3u);
        let d2 = dot(to, to);
        if d2 < r * r {
            let x = 1.0 - sqrt(d2) / r;
            let side = clamp(dot(n, to) / max(sqrt(d2), 0.01) * 0.6 + 0.4, 0.0, 1.0);
            sum += v3(at + 4u) * (x * x * side);
        }
    }
    // Many lights together get bright slowly, or a burning hut would be plain white.
    let all = sum * 2.2;
    return all / (1.0 + 0.55 * max(all.x, max(all.y, all.z)));
}

fn lit(s: Surface, d: vec3<f32>) -> vec3<f32> {
    let sun = sun_dir();
    let facing = dot(s.n, sun);
    var direct = 0.0;
    if facing > 0.0 { direct = facing * sun_light(s.p + s.n * 0.02); }
    let open = sky_light(s.p + s.n * 2.2);
    let sunlight = v3(12u) * 1.42;
    var col = s.albedo * (sunlight * direct + ambient(s.n, open) * s.corner + glow_light(s.p, s.n) * (0.5 + 0.5 * s.corner));
    if s.shine != 0u {
        let r = reflect(d, s.n);
        let fresnel = pow(1.0 - max(-dot(d, s.n), 0.0), 4.0);
        let strength = select(0.04 + 0.5 * fresnel, 0.22 + 0.5 * fresnel, s.shine == 2u);
        let tint = select(vec3(1.0), s.albedo * 1.6, s.shine == 2u);
        col += tint * strength * (sky_plain(r) * open * open + sunlight * direct * pow(max(dot(r, sun), 0.0), 40.0) * 3.0);
    }
    return col + s.albedo * s.glow * 3.4;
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
        let q = (v >> vec3(2u)) - i3(28u);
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

fn water_normal(p: vec3<f32>, t: f32) -> vec3<f32> {
    let a = side_a();
    let b = cross(up(), a);
    // Read once per voxel, so that the water is as blocky as the land.
    let q = (floor(vec2(dot(p, a), dot(p, b)) + 0.01) + 0.5) * 0.25;
    let s = time();
    // Four waves that run in different directions. Weaker far away, or the sea would flicker.
    var g = vec2(0.42, 0.18) * cos(dot(q, vec2(0.42, 0.18)) * 2.1 + s * 1.1) * 0.14;
    g += vec2(-0.21, 0.55) * cos(dot(q, vec2(-0.21, 0.55)) * 3.3 + s * 1.5) * 0.14;
    g += vec2(0.83, -0.41) * cos(dot(q, vec2(0.83, -0.41)) * 4.7 - s * 2.1) * 0.11;
    g += vec2(-0.71, -0.92) * cos(dot(q, vec2(-0.71, -0.92)) * 6.1 + s * 2.6) * 0.09;
    let k = 0.55 / (1.0 + t * 0.004) * smoothstep(900.0, 250.0, t);
    return normalize(up() - (a * g.x + b * g.y) * k);
}

/// Everything that is mirrored in water or glass: only the sky, which is cheap.
fn mirror(p: vec3<f32>, d: vec3<f32>, n: vec3<f32>, sun: f32, power: f32) -> vec3<f32> {
    var r = reflect(d, n);
    let h = dot(r, up());
    if h < 0.02 { r = normalize(r + up() * (0.02 - h)); }
    let glint = pow(max(dot(r, sun_dir()), 0.0), power) * 5.0 * sun;
    return sky_plain(r) + v3(12u) * glint;
}

fn liquid_depth(m: u32, metres: f32) -> vec3<f32> {
    let c = material(m).a;
    return exp(-((1.0 - c) * (1.0 - c) * 0.21 + 0.03) * metres);
}

/// 0 at the sides of the world, 1 from 30 m inside. The floor of the sea fades out toward
/// the sides, because the sea around the world has none.
fn away_from_side(p: vec3<f32>) -> f32 {
    let size = vec3<f32>(i3(0u));
    let gap = min(p, size - p) + abs(up()) * 1e6;
    return smoothstep(0.0, 120.0, min(gap.x, min(gap.y, gap.z)));
}

/// The open sea around the world: deep water without a floor.
fn deep_sea(p: vec3<f32>, d: vec3<f32>, t: f32) -> vec3<f32> {
    let n = water_normal(p, t);
    let sun = sun_light(p + up() * 0.02);
    let fresnel = 0.03 + 0.97 * pow(1.0 - max(-dot(d, n), 0.0), 5.0);
    let body = sea_colour(2u, sun, 1.0);
    return mix(body, mirror(p, d, n, sun, 160.0), min(fresnel, 0.9));
}

fn sea_colour(m: u32, sun: f32, open: f32) -> vec3<f32> {
    return material(m).a * (v3(12u) * sun * 0.75 + v3(16u) * 0.55 * open + 0.02);
}

/// Follows a ray of the eye through air, water and glass to the first opaque voxel.
fn march(o: vec3<f32>, d: vec3<f32>, t_max: f32) -> March {
    let s = world_space();
    let u = up();
    var m = March(FAR, vec3(0), vec3(0), 0u, false, vec3(1.0), vec3(0.0), 0.0);
    var w = enter(s, o, d);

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
            w = walk(s, o, d, w, medium, min(t_max, t_sea));
            let t = min(w.t, t_max);
            if is_liquid(medium) { m.hazed = t; }
            if medium != 0u {
                // Leaving a see-through material: it colours what lies behind.
                let metres = (t - since) * 0.25;
                if is_liquid(medium) {
                    let at_edge = !w.found && w.t < t_max;
                    var keep = select(liquid_depth(medium, metres), vec3(0.0), at_edge);
                    if medium == 2u && has_sea() { keep *= away_from_side(o + d * t); }
                    m.add += m.through * (1.0 - keep) * sea_colour(medium, sun, open);
                    m.through *= keep;
                    if w.found && w.mat != 0u && !is_clear(w.mat) && t < 900.0 {
                        // Foam where the water ends at the shore.
                        let deep = metres * abs(dot(d, u));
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
                m.hit = true;
                return m;
            }
            // A new surface: water, glass or, seen from inside, air.
            let both_liquid = is_liquid(medium) && is_liquid(w.mat);
            if !both_liquid && w.mat != 0u {
                let p = o + d * w.t;
                // The air in front of this surface.
                let clean = m.through;
                m.through *= exp(pow(m.hazed / f(15u), 1.6) - pow(max(w.t, m.hazed) / f(15u), 1.6));
                m.add += (clean - m.through) * sky_plain(normalize(d + u * 0.02));
                m.hazed = max(w.t, m.hazed);
                var n = vec3<f32>(w.n);
                open = sky_light(p + n * 1.5);
                sun = open * sun_light(p + n * 0.02);
                if is_liquid(w.mat) {
                    if dot(n, u) > 0.5 { n = water_normal(p, w.t); }
                    let fresnel = 0.03 + 0.97 * pow(1.0 - max(-dot(d, n), 0.0), 5.0);
                    let r = min(fresnel, 0.9);
                    m.add += m.through * r * mirror(p, d, n, sun, 160.0) * open;
                    m.through *= 1.0 - r;
                } else {
                    let fresnel = 0.05 + 0.6 * pow(1.0 - max(-dot(d, n), 0.0), 4.0);
                    let body = material(w.mat).a * (v3(12u) * sun * 0.7 + v3(16u) * open) * (0.10 + 0.45 * glass_edge(s, w.v, w.n, p, w.mat, w.t));
                    m.add += m.through * (fresnel * mirror(p, d, n, sun, 90.0) * open + body);
                    m.through *= 0.92 - fresnel;
                }
            }
            medium = w.mat;
            since = w.t;
        }
    }
    if t_sea < t_max && t_sea < FAR && max(max(m.through.x, m.through.y), m.through.z) > 0.004 {
        let p = o + d * t_sea;
        m.add += m.through * haze(deep_sea(p, d, t_sea), d, m.hazed, t_sea);
        m.through = vec3(0.0);
        m.t = t_sea;
        m.hit = false;
        m.mat = 2u;
    }
    return m;
}

/// Colour of the opaque world voxel that a march found.
fn shade_world(o: vec3<f32>, d: vec3<f32>, m: March) -> vec3<f32> {
    let s = world_space();
    let n = vec3<f32>(m.n);
    var p = o + d * m.t;
    // Exactly onto the face, or rays that start here could begin inside the voxel.
    let face = vec3<f32>(m.v + max(m.n, vec3(0)));
    p = select(p, face, m.n != vec3(0));
    let mat = material(m.mat);
    var albedo = voxel_colour(mat.a, mat.b, m.v, m.t);
    albedo = world_paint(albedo, p, m.v);
    var corner = 1.0;
    if any(m.n != vec3(0)) { corner = corners(s, m.v, m.n, p); }
    if m.t < 120.0 && any(m.n != vec3(0)) {
        albedo *= 1.0 + 0.16 * rims(s, m.v, m.n, p, 0.07) * smoothstep(120.0, 60.0, m.t);
    }
    let col = lit(Surface(p, n, albedo, mat.glow, shine_of(mat.flags), corner), d);
    return haze(col + wave_glow(p) * albedo, d, m.hazed, m.t);
}

/// Colour of the world for one ray, without moving grids.
fn world_colour(o: vec3<f32>, d: vec3<f32>, m: March) -> vec3<f32> {
    if m.hit { return m.add + m.through * shade_world(o, d, m); }
    if max(max(m.through.x, m.through.y), m.through.z) < 0.002 { return m.add; }
    return m.add + m.through * sky(o, d);
}
