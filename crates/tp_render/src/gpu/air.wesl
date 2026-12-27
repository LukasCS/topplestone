// What is around the ground: sky by day and night, sun, moon, stars, air and clouds.
//
// The colour of the light at a place depends on how high the sun stands over the ground there.
// On the island that is the same everywhere. On the planet the day ends at a line that runs
// around the world.
//
// Near the ground the sky is a painted one. High above, on the planet, it turns into a thin
// shell of air that can be seen from the side.

import tp_render::gpu::data::{data, f, v3, up_at, sun_dir, moon_dir, time, hash3, pixel};
import tp_render::gpu::bent::{axis_a, axis_n, face_of, angle, into, Frame};

const FAR: f32 = 1e9;

// ---- the light at a place ----

struct Air {
    up: vec3<f32>,
    /// 0 = night, 1 = day.
    day: f32,
    /// Strength of the red of morning and evening.
    dusk: f32,
    top: vec3<f32>,
    edge: vec3<f32>,
    /// The light that throws shadows: the sun, or at night the moon.
    toward: vec3<f32>,
    light: vec3<f32>,
    /// How far the horizon lies below the eye (sine of the angle). Only for the eye.
    dip: f32,
}

fn air_at(u: vec3<f32>) -> Air {
    let sun = sun_dir();
    let e = dot(u, sun);
    if e > 0.4 { return Air(u, 1.0, 0.0, v3(16u), v3(20u), sun, v3(12u), 0.0); }
    let day = smoothstep(-0.20, 0.26, e);
    let dusk = smoothstep(-0.26, 0.0, e) * smoothstep(0.4, 0.08, e);
    let top = mix(vec3(0.007, 0.013, 0.042), v3(16u), day * day);
    let edge = mix(vec3(0.022, 0.036, 0.085), v3(20u), day * day);
    var light = mix(vec3(1.0, 0.40, 0.14), v3(12u), smoothstep(-0.02, 0.4, e)) * smoothstep(-0.10, 0.06, e);
    var toward = sun;
    if e < -0.10 {
        toward = moon_dir();
        light = vec3(0.105, 0.145, 0.27) * smoothstep(-0.10, -0.24, e) * smoothstep(0.0, 0.2, dot(u, toward));
    }
    return Air(u, day, dusk, top, edge, toward, light, 0.0);
}

/// The air where the eye is.
@if(!TP_PLANET)
fn air_of_eye(o: vec3<f32>, d: vec3<f32>) -> Air { return air_at(up_at(o)); }

/// The planet is small: the horizon already has another hour than the ground under the eye. So
/// the sky takes the light from where the ray leaves the lower air.
@if(TP_PLANET)
fn air_of_eye(o: vec3<f32>, d: vec3<f32>) -> Air {
    let mid = sea_radius() + sky_height() * 0.45;
    let near = -dot(o, d);
    let h = length(o + d * near);
    var t = max(near, 0.0);
    if h < mid { t = max(near + sqrt((mid - h) * (mid + h)), 0.0); }
    // Only a part of the way, or a black night would stand beside a blue sky.
    var a = air_at(normalize(mix(up_at(o), up_at(o + d * t), 0.6)));
    a.up = up_at(o);
    let r = sea_radius() / max(length(o), 1.0);
    if r < 1.0 { a.dip = sqrt(1.0 - r * r); }
    return a;
}

/// The painted sky without discs, stars and clouds. Haze takes this colour too.
fn sky_plain(air: Air, d: vec3<f32>) -> vec3<f32> {
    let h = (dot(d, air.up) + air.dip) / (1.0 + air.dip);
    var col = mix(air.edge, air.top, pow(clamp(h, 0.0, 1.0), 0.55));
    let s = max(dot(d, sun_dir()), 0.0);
    if air.dusk > 0.0 {
        let low = 1.0 - clamp(h, 0.0, 1.0);
        let near = 0.5 + 0.5 * dot(d, sun_dir());
        col = mix(col, vec3(1.0, 0.36, 0.11), air.dusk * near * near * near * pow(low, 3.0) * 0.85);
        col += vec3(0.30, 0.09, 0.16) * (air.dusk * near * pow(low, 1.5) * 0.45);
    }
    let warm = pow(s, 6.0);
    return col + v3(12u) * warm * 0.12 * air.day;
}

/// Air in front of something: it takes a share of the light away and adds its own.
struct Veil { light: vec3<f32>, keep: f32 }

fn painted_veil(air: Air, d: vec3<f32>, start: f32, t: f32) -> Veil {
    let k = 1.0 - exp(pow(start / f(15u), 1.6) - pow(max(t, start) / f(15u), 1.6));
    return Veil(sky_plain(air, normalize(d + air.up * 0.02)) * k, 1.0 - k);
}

fn haze(air: Air, col: vec3<f32>, o: vec3<f32>, d: vec3<f32>, start: f32, t: f32) -> vec3<f32> {
    let v = veil(air, o, d, start, t);
    return col * v.keep + v.light;
}

// ---- stars and moon ----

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

fn noise3(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let q = fract(p);
    let u = q * q * (3.0 - 2.0 * q);
    var sum = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3(k & 1, (k >> 1u) & 1, k >> 2u);
        let w = mix(1.0 - u, u, vec3<f32>(o));
        sum += hash3(i + o) * w.x * w.y * w.z;
    }
    return sum;
}

/// Small square stars of different size. They turn with the sun.
fn star_layer(face: i32, uv: vec2<f32>, cells: f32, salt: i32, share: f32, size: f32) -> vec3<f32> {
    let q = (uv * 0.5 + 0.5) * cells;
    let i = vec2<i32>(floor(q));
    let key = vec3(i + face * 211, salt);
    let r = hash3(key);
    if r > share { return vec3(0.0); }
    let at = vec2(hash3(key + vec3(0, 0, 50)), hash3(key + vec3(0, 0, 90))) * 0.6 + 0.2;
    // A star is never smaller than a pixel. A smaller one would flicker when the eye turns.
    let one = pixel * cells * 0.6366;
    let big = max(size * (0.6 + 0.8 * hash3(key + vec3(0, 0, 20))), one * 0.75);
    let away = abs(fract(q) - at);
    let shape = clamp((big - max(away.x, away.y)) / one + 0.5, 0.0, 1.0);
    let tone = hash3(key + vec3(0, 0, 130));
    let col = mix(vec3(1.0, 0.80, 0.58), vec3(0.66, 0.80, 1.0), smoothstep(0.1, 0.55, tone));
    let blink = 0.82 + 0.18 * sin(time() * (1.2 + tone * 2.0) + r * 900.0);
    let bright = 0.18 + 1.5 * pow(r / share, 7.0);
    return col * (shape * blink * bright);
}

fn stars(d: vec3<f32>) -> vec3<f32> {
    let pole = normalize(vec3(0.22, 0.30, 0.93));
    let a = normalize(sun_dir() - pole * dot(sun_dir(), pole) + vec3(1e-4, 0.0, 0.0));
    let q = vec3(dot(d, a), dot(d, pole), dot(d, cross(a, pole)));
    let face = face_of(q);
    let ax = axis_a(face);
    let n = axis_n(face);
    let uv = angle(vec2(dot(q, ax), dot(q, cross(ax, n))) / dot(q, n));
    // A band with more small stars and faint light, like the milky way.
    let band = dot(q, normalize(vec3(0.55, 0.62, -0.56)));
    let milk = exp(-band * band * 22.0);
    var col = star_layer(face, uv, 46.0, 11, 0.30, 0.036);
    col += star_layer(face, uv, 110.0, 12, 0.20 + 0.45 * milk, 0.05) * 0.5;
    if milk > 0.02 {
        let cloudy = noise3(q * 6.0 + 40.0) * 0.6 + noise3(q * 17.0 + 80.0) * 0.4;
        col += vec3(0.050, 0.054, 0.095) * (milk * smoothstep(0.25, 0.80, cloudy));
    }
    return col;
}

/// A round moon of small squares with dark spots. The side toward the sun is bright.
fn moon(d: vec3<f32>) -> vec4<f32> {
    let m = moon_dir();
    let k = dot(d, m);
    if k < 0.99 { return vec4(0.0); }
    let a = normalize(cross(m, vec3(0.31, 0.12, 0.94)));
    let b = cross(m, a);
    let size = 0.052;
    let q = vec2(dot(d, a), dot(d, b)) / size;
    let cell = floor(q * 7.0);
    let c = (cell + 0.5) / 7.0;
    let r2 = dot(c, c);
    if r2 > 1.03 { return vec4(0.0); }
    let n = a * c.x + b * c.y - m * sqrt(max(1.0 - r2, 0.0));
    let lit = smoothstep(-0.12, 0.22, dot(n, sun_dir()));
    let i = vec2<i32>(cell);
    let spot = noise2(c * 2.1 + 40.0) * 0.6 + hash3(vec3(i, 5)) * 0.4;
    let tone = mix(vec3(0.95, 0.94, 0.88), vec3(0.50, 0.53, 0.62), smoothstep(0.42, 0.62, spot));
    return vec4(tone * (0.03 + 1.15 * lit), 1.0);
}

/// Stars, moon and sun behind the air. `shown` = share of the stars that the sky lets through.
fn behind_air(d: vec3<f32>, shown: f32, sun: f32) -> vec3<f32> {
    var col = vec3(0.0);
    if shown > 0.0 { col = stars(d) * shown; }
    let m = moon(d);
    if m.w > 0.0 { col = mix(col, m.rgb * (0.35 + 0.65 * shown), max(shown, 0.25)); }
    let s = dot(d, sun_dir());
    return col + v3(12u) * ((pow(max(s, 0.0), 180.0) * 0.35 + smoothstep(0.9990, 0.9994, s) * 9.0) * sun);
}

// ---- the island ----

/// Two directions that span the ground.
@if(!TP_PLANET)
fn side_a(u: vec3<f32>) -> vec3<f32> {
    return normalize(select(vec3(1.0, 0.0, 0.0) - u * u.x, vec3(0.0, 0.0, 1.0) - u * u.z, abs(u.x) > 0.7));
}

/// 0 = clear, 1 = thick cloud. `p` in metres on the cloud plane.
@if(!TP_PLANET)
fn cloud(p: vec2<f32>) -> f32 {
    // Blocky clouds that fit the voxels: the noise is read once per 9 m cell.
    let q = (floor(p / 9.0) + 0.5) * 9.0;
    let n = noise2(q / 150.0) * 0.62 + noise2(q / 52.0 + 31.0) * 0.28 + noise2(q / 21.0 + 77.0) * 0.1;
    return smoothstep(0.55, 0.66, n);
}

@if(!TP_PLANET)
fn sky(air: Air, o: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let u = air.up;
    let h = dot(d, u);
    var col = sky_plain(air, d) + behind_air(d, 1.0 - air.day, 1.0);
    if h > 0.015 {
        let a = side_a(u);
        let b = cross(u, a);
        let height = 190.0 - dot(o, u) * 0.25;
        if height > 0.0 {
            let p = o * 0.25 + d * (height / h);
            let q = vec2(dot(p, a), dot(p, b)) + vec2(time() * 1.6, time() * 0.5);
            let thick = cloud(q) * f(47u);
            if thick > 0.0 {
                // The side away from the sun is a little darker.
                let toward = vec2(dot(sun_dir(), a), dot(sun_dir(), b));
                let shade = cloud(q + toward * 16.0);
                var lit = mix(vec3(1.08, 1.06, 1.03), mix(v3(16u), vec3(0.86), 0.7), shade * 0.5);
                if air.day < 1.0 {
                    let low = air.edge * 1.3 + air.light * 0.6;
                    lit = mix(low, lit, air.day * air.day) + vec3(0.9, 0.30, 0.12) * (air.dusk * 0.35);
                }
                col = mix(col, lit, thick * 0.85 * smoothstep(0.015, 0.16, h));
            }
        }
    }
    return col;
}

/// The haze between the distances `start` and `t` along the ray.
@if(!TP_PLANET)
fn veil(air: Air, o: vec3<f32>, d: vec3<f32>, start: f32, t: f32) -> Veil {
    return painted_veil(air, d, start, t);
}

@if(!TP_PLANET)
fn clouds_over(air: Air, col: vec3<f32>, o: vec3<f32>, d: vec3<f32>, t: f32) -> vec3<f32> { return col; }

@if(!TP_PLANET)
fn cloud_shade(p: vec3<f32>, d: vec3<f32>) -> f32 { return 1.0; }

// ---- the planet ----

/// Radius of the sea, and height of the sky over it.
fn sea_radius() -> f32 { return f(60u); }
fn sky_height() -> f32 { return f(61u); }

/// 0 = near the ground, 1 = the eye is in space.
fn in_space(o: vec3<f32>) -> f32 {
    return smoothstep(0.75, 1.8, (length(o) - sea_radius()) / sky_height());
}

/// The thin shell of air: xyz = its light, w = what it lets through.
fn shell(o: vec3<f32>, d: vec3<f32>, start: f32, t: f32) -> vec4<f32> {
    let r = sea_radius();
    let thick = sky_height() * 0.27;
    let outer = r + sky_height() * 1.2;
    let near = -dot(o, d);
    let h = length(o + d * near);
    if h >= outer { return vec4(0.0, 0.0, 0.0, 1.0); }
    let half = sqrt((outer - h) * (outer + h));
    let a = max(start, near - half);
    let b = min(t, near + half);
    if a >= b { return vec4(0.0, 0.0, 0.0, 1.0); }
    let step_ = (b - a) / 10.0;
    // The usual haze of 380 m gives the usual air.
    let thickness = 0.42 * min(1520.0 / f(15u), 3.0) / thick;
    let ahead = max(dot(d, sun_dir()), 0.0);
    let glare = 1.0 + 1.3 * ahead * ahead * ahead * ahead;
    var light = vec3(0.0);
    var clear = 1.0;
    for (var i = 0; i < 10; i++) {
        let p = o + d * (a + (f32(i) + 0.5) * step_);
        let far = length(p);
        let dense = exp(-max(far - r, -20.0) / thick) * step_ * thickness;
        let e = dot(p, sun_dir()) / far;
        // A narrow band of red between day and night.
        var c = mix(vec3(0.95, 0.40, 0.20), vec3(0.31, 0.68, 1.32), smoothstep(-0.02, 0.22, e));
        c = c * (smoothstep(-0.16, 0.36, e) * glare) + vec3(0.005, 0.010, 0.028);
        let part = 1.0 - exp(-dense);
        light += c * (clear * part);
        clear *= 1.0 - part;
    }
    return vec4(light, clear);
}

@if(TP_PLANET)
fn sky(air: Air, o: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let high = in_space(o);
    var col = vec3(0.0);
    if high < 1.0 { col = sky_plain(air, d) + behind_air(d, (1.0 - air.day) * (1.0 - air.day), 1.0); }
    if high > 0.0 {
        let s = shell(o, d, 0.0, FAR);
        col = mix(col, behind_air(d, 1.0, 1.0) * s.w + s.xyz, high);
    }
    return col;
}

@if(TP_PLANET)
fn veil(air: Air, o: vec3<f32>, d: vec3<f32>, start: f32, t: f32) -> Veil {
    let high = in_space(o);
    var out = Veil(vec3(0.0), 1.0);
    if high < 1.0 { out = painted_veil(air, d, start, t); }
    if high > 0.0 {
        let s = shell(o, d, start, t);
        out = Veil(mix(out.light, s.xyz, high), mix(out.keep, s.w, high));
    }
    return out;
}

// ---- the clouds of the planet: columns on a shell that turns slowly ----

const CLOUD_LOW: f32 = 0.84;
const CLOUD_THICK: f32 = 0.115;

fn to_clouds(p: vec3<f32>) -> vec3<f32> { return v3(48u) * p.x + v3(51u) * p.y + v3(54u) * p.z; }
fn from_clouds(p: vec3<f32>) -> vec3<f32> { return vec3(dot(v3(48u), p), dot(v3(51u), p), dot(v3(54u), p)); }

struct Column { fr: Frame, cell: vec2<i32>, face: i32 }

/// The column over a point. `p` counts in the turning space of the clouds.
fn column(p: vec3<f32>) -> Column {
    let face = face_of(p);
    let a = axis_a(face);
    let n = axis_n(face);
    let fr = Frame(a, n, cross(a, n), vec3(0));
    let q = into(fr, p);
    let size = f32(constants::TP_CLOUD_CELLS);
    let cell = vec2<i32>(floor((angle(q.xz / q.y) * 0.5 + 0.5) * size));
    return Column(fr, clamp(cell, vec2(0), vec2(i32(constants::TP_CLOUD_CELLS) - 1)), face);
}

/// Height of a column, 0 to 1.
fn column_height(c: Column) -> f32 {
    if f(47u) <= 0.0 { return 0.0; }
    let n = u32(constants::TP_CLOUD_CELLS);
    let i = u32(c.cell.x) + n * u32(c.cell.y) + n * n * u32(c.face);
    return f32((data[constants::TP_CLOUDS + (i >> 2u)] >> ((i & 3u) * 8u)) & 255u) / 252.0 * f(47u);
}

@if(TP_PLANET)
fn cloud_shade(p: vec3<f32>, d: vec3<f32>) -> f32 {
    let r = sea_radius() + sky_height() * CLOUD_LOW;
    let near = -dot(p, d);
    let h = length(p + d * near);
    if h >= r || dot(p, p) >= r * r { return 1.0; }
    let q = p + d * (near + sqrt((r - h) * (r + h)));
    return 1.0 - 0.34 * min(column_height(column(to_clouds(q))) * 1.6, 1.0);
}

/// Lays the clouds up to the distance `t` over a colour.
@if(TP_PLANET)
fn clouds_over(air: Air, col: vec3<f32>, o: vec3<f32>, d: vec3<f32>, t_end: f32) -> vec3<f32> {
    let low = sea_radius() + sky_height() * CLOUD_LOW;
    let high = low + sky_height() * CLOUD_THICK;
    let near = -dot(o, d);
    let h = length(o + d * near);
    if h >= high { return col; }
    let outer = sqrt((high - h) * (high + h));
    let inner = sqrt(max((low - h) * (low + h), 0.0));
    let co = to_clouds(o);
    let cd = to_clouds(d);
    var first = -1.0;
    var side = vec3(0.0);
    var inside = 0.0;
    // The ray can cross the shell twice.
    for (var part = 0; part < 2 && inside < 60.0; part++) {
        var t = max(select(near + inner, near - outer, part == 0), 0.0);
        let stop = min(select(near + outer, near - inner, part == 0), t_end);
        var into_side = vec3(0.0);
        for (var i = 0; i < 48 && t < stop && inside < 60.0; i++) {
            let c = column(co + cd * (t + 0.02));
            let lo = into(c.fr, co);
            let ld = into(c.fr, cd);
            let size = f32(constants::TP_CLOUD_CELLS);
            // The four walls of the column.
            let k = tan((vec4(vec2<f32>(c.cell), vec2<f32>(c.cell + 1)) / size * 2.0 - 1.0) * 0.78539816);
            let w = (k * lo.y - lo.xzxz) / (ld.xzxz - k * ld.y);
            let ahead = select(vec4(FAR), w, w > vec4(t + 0.01));
            let next = min(min(ahead.x, ahead.y), min(ahead.z, ahead.w));
            let out = min(next, stop);
            let tall = column_height(c);
            if tall > 0.0 {
                let r = low + tall * (high - low);
                if r > h {
                    let half = sqrt((r - h) * (r + h));
                    let from_ = max(t, near - half);
                    let to = min(out, near + half);
                    if from_ < to {
                        if first < 0.0 {
                            first = from_;
                            side = into_side;
                            if from_ > t { side = vec3(0.0); }
                        }
                        inside += to - from_;
                    }
                }
            }
            into_side = vec3(0.0);
            if next == ahead.x || next == ahead.z { into_side = -c.fr.a * sign(dot(cd, c.fr.a)); }
            else { into_side = -c.fr.b * sign(dot(cd, c.fr.b)); }
            t = max(out, t + 0.02);
        }
    }
    if first < 0.0 { return col; }
    let p = o + d * first;
    let u = up_at(p);
    let here = air_at(u);
    var n = from_clouds(side);
    var bottom = 0.0;
    if dot(side, side) == 0.0 {
        n = u;
        if dot(d, u) > 0.0 { n = -u; bottom = 1.0; }
    }
    // Seen from below thick clouds are darker.
    let thickness = column_height(column(to_clouds(p + d * 0.05)));
    let facing = max(dot(n, here.toward), 0.0);
    var white = mix(here.edge, here.top, 0.25) * (0.66 + 0.20 * dot(n, u));
    white += here.light * (0.16 + 0.50 * facing) * mix(1.0, 2.5 - 0.9 * thickness, bottom);
    if bottom == 0.0 {
        // Low parts are darker, and so is what stands behind a higher part as seen from the sun.
        // Without this a cloud from above is one white area.
        let beside = column_height(column(to_clouds(p + here.toward * 12.0)));
        white *= mix(0.72, 0.97, thickness) * (1.0 - 0.22 * clamp((beside - thickness) * 3.0, 0.0, 1.0));
    }
    white += vec3(0.9, 0.30, 0.16) * (here.dusk * 0.12);
    white = haze(air, white, o, d, 0.0, first);
    let cover = (1.0 - exp(-inside * 0.13)) * 0.95;
    return mix(col, white, cover);
}
