// Reading voxels from the storage buffer and walking rays through them.
//
// Units: one world voxel (25 cm) is 1. Moving grids are walked in their own voxels.
// The planet and its pieces are walked by `bent.wesl`; what bricks look like is the same there.
// A ray direction is never normalised again when it changes space, so a distance `t`
// means the same in the world and in every grid.

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<storage, read> data: array<u32>;

const MAX_STEPS: i32 = 700;
/// Stands for "opaque, look up which material later".
const OPAQUE: u32 = 256u;
/// Angle of one pixel, set at the start of every fragment.
var<private> pixel: f32;

fn f(i: u32) -> f32 { return bitcast<f32>(data[i]); }
fn v3(i: u32) -> vec3<f32> { return vec3(f(i), f(i + 1u), f(i + 2u)); }
fn i3(i: u32) -> vec3<i32> { return vec3(i32(data[i]), i32(data[i + 1u]), i32(data[i + 2u])); }

// ---- header ----

fn has_sea() -> bool { return (data[3] & 1u) != 0u; }
fn has_support() -> bool { return (data[3] & 2u) != 0u; }
fn has_wave() -> bool { return (data[3] & 4u) != 0u; }
fn lamp_shadows() -> bool { return (data[3] & 8u) != 0u; }
/// Away from the ground, where the eye is.
fn up() -> vec3<f32> { return v3(4u); }
/// Away from the ground at a point of the world.
@if(TP_PLANET)
fn up_at(p: vec3<f32>) -> vec3<f32> { return p / max(length(p), 0.01); }
@if(!TP_PLANET)
fn up_at(p: vec3<f32>) -> vec3<f32> { return v3(4u); }
fn sea_height() -> f32 { return f(7u); }
fn sun_dir() -> vec3<f32> { return v3(8u); }
fn moon_dir() -> vec3<f32> { return v3(40u); }
fn time() -> f32 { return f(11u); }

// ---- materials ----

struct Material { a: vec3<f32>, b: vec3<f32>, glow: f32, flags: u32 }

fn material(m: u32) -> Material {
    let i = constants::TP_MATERIALS + m * 8u;
    return Material(v3(i), v3(i + 3u), f(i + 6u), data[i + 7u]);
}

fn is_clear(m: u32) -> bool {
    return m < 256u && (data[constants::TP_MATERIALS + m * 8u + 7u] & 1u) != 0u;
}

fn is_liquid(m: u32) -> bool {
    return m < 256u && (data[constants::TP_MATERIALS + m * 8u + 7u] & 2u) != 0u;
}

// ---- one box of bricks: the world or a moving grid ----

struct Space {
    /// First brick pointer of a moving grid. The world has a list of chunks instead.
    bricks: u32,
    world: bool,
    /// In bricks.
    size: vec3<i32>,
    /// The walk stays inside lo <= voxel < hi.
    lo: vec3<i32>,
    hi: vec3<i32>,
}

fn world_space() -> Space {
    let s = i3(0u);
    return Space(0u, true, s >> vec3(3u), vec3(0), s);
}

fn unpack(w: u32) -> vec3<i32> {
    return vec3(i32(w & 1023u), i32((w >> 10u) & 1023u), i32(w >> 20u));
}

fn grid_at(g: u32) -> u32 { return constants::TP_GRIDS + g * constants::TP_GRID_WORDS; }

fn grid_space(g: u32) -> Space {
    let i = grid_at(g);
    return Space(data[i + 21u], false, unpack(data[i + 22u]), unpack(data[i + 23u]), unpack(data[i + 24u]));
}

fn grid_point(g: u32, p: vec3<f32>) -> vec3<f32> {
    let i = grid_at(g);
    return vec3(dot(v3(i), p) + f(i + 3u), dot(v3(i + 4u), p) + f(i + 7u), dot(v3(i + 8u), p) + f(i + 11u));
}

fn grid_dir(g: u32, d: vec3<f32>) -> vec3<f32> {
    let i = grid_at(g);
    return vec3(dot(v3(i), d), dot(v3(i + 4u), d), dot(v3(i + 8u), d));
}

/// Turns a direction of the grid into a direction of the world.
fn grid_turn(g: u32, n: vec3<f32>) -> vec3<f32> {
    let i = grid_at(g) + 12u;
    return v3(i) * n.x + v3(i + 3u) * n.y + v3(i + 6u) * n.z;
}

/// First word of the 512 fill bits of a brick, and of its leaf.
fn leaf_bits(p: u32, v: vec3<i32>) -> u32 {
    let l = (v >> vec3(2u)) & vec3(1);
    return (p & constants::TP_PLACE_MASK) + 2u * u32(l.x + 2 * l.z + 4 * l.y);
}

fn bit_in_leaf(v: vec3<i32>) -> u32 {
    let q = v & vec3(3);
    return u32(q.x + 4 * q.z + 16 * q.y);
}

/// Material of a leaf of a brick in low detail.
fn mat_of_leaf(p: u32, v: vec3<i32>) -> u32 {
    let l = (v >> vec3(2u)) & vec3(1);
    let w = data[(p & constants::TP_PLACE_MASK) + u32(l.y)];
    return (w >> u32(8 * l.x + 16 * l.z)) & 255u;
}

/// Material of a voxel that is filled, in a brick with mixed contents (`pool.rs`).
fn mat_of_filled(p: u32, v: vec3<i32>) -> u32 {
    let at = (p & constants::TP_PLACE_MASK) + 16u;
    let way = (p >> 28u) & 3u;
    if way == 2u { return data[at]; }
    let q = v & vec3(7);
    let n = u32(q.x + 8 * q.z + 64 * q.y);
    if way == 1u {
        let i = (data[at + 1u + (n >> 4u)] >> ((n & 15u) * 2u)) & 3u;
        return (data[at] >> (i * 8u)) & 255u;
    }
    return (data[at + (n >> 2u)] >> ((n & 3u) * 8u)) & 255u;
}

fn mat_in_brick(p: u32, v: vec3<i32>) -> u32 {
    if (p & constants::TP_ONE_MATERIAL) != 0u { return p & 255u; }
    if p == 0u { return 0u; }
    if ((p >> 28u) & 3u) == 3u { return mat_of_leaf(p, v); }
    let bit = bit_in_leaf(v);
    if ((data[leaf_bits(p, v) + (bit >> 5u)] >> (bit & 31u)) & 1u) == 0u { return 0u; }
    return mat_of_filled(p, v);
}

/// Material of the highest filled voxel of a leaf, for leaves that are drawn as one block.
fn leaf_top(s: Space, v: vec3<i32>) -> u32 {
    let p = brick_pointer(s, v);
    let at = leaf_bits(p, v);
    for (var y = 3; y >= 0; y--) {
        let row = (data[at + u32(y >> 1u)] >> (u32(y & 1) * 16u)) & 0xffffu;
        if row != 0u {
            let i = i32(firstTrailingBit(row));
            return mat_of_filled(p, (v & vec3(-4)) + vec3(i & 3, y, i >> 2u));
        }
    }
    return 0u;
}

/// The word of a chunk of the world: one material, or the place of its table.
fn chunk_head(v: vec3<i32>) -> u32 {
    let c = v >> vec3(5u);
    let size = (i3(0u) + 31) >> vec3(5u);
    return data[constants::TP_CHUNKS + u32(c.x + size.x * (c.z + size.z * c.y))];
}

fn brick_in_chunk(v: vec3<i32>) -> u32 {
    let b = (v >> vec3(3u)) & vec3(3);
    return u32(b.x + 4 * b.z + 16 * b.y);
}

fn brick_pointer(s: Space, v: vec3<i32>) -> u32 {
    if s.world {
        let head = chunk_head(v);
        if (head & constants::TP_ONE_MATERIAL) != 0u {
            return select(0u, constants::TP_ONE_MATERIAL | (head & 255u), (head & 255u) != 0u);
        }
        return data[head + 2u + brick_in_chunk(v)];
    }
    let b = v >> vec3(3u);
    return data[s.bricks + u32(b.x + s.size.x * (b.z + s.size.z * b.y))];
}

/// Material of a voxel. Outside = air. On the planet the address must be a true one.
fn mat_at(s: Space, v: vec3<i32>) -> u32 {
    if any(v < s.lo) || any(v >= s.hi) { return 0u; }
    return mat_in_brick(brick_pointer(s, v), v);
}

/// x: 0 = nothing here, OPAQUE = filled, else a material number.
/// y: edge of the empty or even cell around the voxel, which can be crossed in one step.
/// `far`: voxels are smaller than a pixel here. A leaf with anything in it counts as full.
fn cell(s: Space, v: vec3<i32>, far: bool) -> vec2<u32> {
    var p = 0u;
    if s.world {
        let head = chunk_head(v);
        if (head & constants::TP_ONE_MATERIAL) != 0u { return vec2(head & 255u, 32u); }
        p = data[head + 2u + brick_in_chunk(v)];
    } else {
        p = brick_pointer(s, v);
    }
    if p == 0u { return vec2(0u, 8u); }
    if (p & constants::TP_ONE_MATERIAL) != 0u { return vec2(p & 255u, 8u); }
    if ((p >> 28u) & 3u) == 3u { return vec2(mat_of_leaf(p, v), 4u); }
    let at = leaf_bits(p, v);
    let bit = bit_in_leaf(v);
    let w = data[at + (bit >> 5u)];
    if ((w >> (bit & 31u)) & 1u) == 0u {
        let empty = (w | data[at + 1u - (bit >> 5u)]) == 0u;
        if far && !empty && (p & constants::TP_HAS_CLEAR) == 0u { return vec2(OPAQUE, 4u); }
        return vec2(0u, select(1u, 4u, empty));
    }
    if (p & constants::TP_HAS_CLEAR) != 0u { return vec2(mat_of_filled(p, v), 1u); }
    return vec2(OPAQUE, 1u);
}

/// Is this voxel filled with something light cannot pass?
fn opaque_at(s: Space, v: vec3<i32>) -> bool {
    if any(v < s.lo) || any(v >= s.hi) { return false; }
    let m = cell(s, v, false).x;
    return m != 0u && !is_clear(m);
}

// ---- walking ----

struct Walk {
    /// Distance along the ray.
    t: f32,
    /// The voxel at `t`.
    v: vec3<i32>,
    /// Outward normal of the face that the ray crossed to get into `v`.
    n: vec3<i32>,
    /// Material that differs from the one before, or 0.
    mat: u32,
    /// False: the ray left the box or passed `t_max`.
    found: bool,
    /// Only for bent grids: the face of the planet, or the part of a piece.
    face: i32,
}

/// First voxel of the ray inside the box.
fn enter(s: Space, o: vec3<f32>, d_in: vec3<f32>) -> Walk {
    let d = select(d_in, vec3(1e-7), abs(d_in) < vec3(1e-7));
    let a = (vec3<f32>(s.lo) - o) / d;
    let b = (vec3<f32>(s.hi) - o) / d;
    let near = min(a, b);
    let far = max(a, b);
    let t0 = max(max(near.x, near.y), near.z);
    let t1 = min(min(far.x, far.y), far.z);
    let t = max(t0, 0.0);
    var n = vec3(0);
    if t0 > 0.0 {
        if near.x == t0 { n.x = -i32(sign(d.x)); } else if near.y == t0 { n.y = -i32(sign(d.y)); } else { n.z = -i32(sign(d.z)); }
    }
    let v = clamp(vec3<i32>(floor(o + d * t)), s.lo, s.hi - 1);
    return Walk(t, v, n, 0u, t1 > t, 0);
}

/// Walks until the material is no longer `medium` (0 = air). `w` comes from `enter` or from
/// an earlier call.
fn walk(s: Space, o: vec3<f32>, d_in: vec3<f32>, start: Walk, medium: u32, t_max: f32) -> Walk {
    let d = select(d_in, vec3(1e-7), abs(d_in) < vec3(1e-7));
    let inv = 1.0 / d;
    let plus = d > vec3(0.0);
    let forward = select(vec3(-1), vec3(1), plus);
    var w = start;
    for (var i = 0; i < MAX_STEPS; i++) {
        let c = cell(s, w.v, false);
        if c.x != medium {
            w.mat = c.x;
            w.found = true;
            return w;
        }
        let edge = i32(c.y);
        let lo = w.v & vec3(-edge);
        let far = lo + select(vec3(0), vec3(edge), plus);
        let tv = (vec3<f32>(far) - o) * inv;
        let near = min(min(tv.x, tv.y), tv.z);
        var axis = vec3(false, false, true);
        if tv.x == near { axis = vec3(true, false, false); } else if tv.y == near { axis = vec3(false, true, false); }
        w.t = max(near, w.t);
        let inside = clamp(vec3<i32>(floor(o + d * w.t)), lo, lo + edge - 1);
        w.v = select(inside, select(lo - 1, lo + edge, plus), axis);
        w.n = select(vec3(0), -forward, axis);
        if w.t >= t_max || any(w.v < s.lo) || any(w.v >= s.hi) { break; }
    }
    w.mat = 0u;
    w.found = false;
    return w;
}

/// Sky light of a leaf of the world: 0 = a full block, 1 = dark, 15 = open sky.
fn leaf_light(l: vec3<i32>) -> u32 {
    let v = l * 4;
    let head = chunk_head(v);
    if (head & constants::TP_ONE_MATERIAL) != 0u { return (head >> 8u) & 15u; }
    let word = data[head + constants::TP_TABLE_LIGHT + brick_in_chunk(v)];
    let r = l & vec3(1);
    return (word >> u32(4 * (r.x + 2 * r.z + 4 * r.y))) & 15u;
}

/// The same random number for the same voxel in every picture, 0 to 1.
fn hash3(v: vec3<i32>) -> f32 {
    var h = (u32(v.x) * 0x9e3779b1u) ^ (u32(v.y) * 0x85ebca77u) ^ (u32(v.z) * 0xc2b2ae3du);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return f32((h ^ (h >> 15u)) >> 8u) / 16777216.0;
}
