// The two kinds of worlds behind the same names: `world_...` for the ground, `grid_...` for
// moving grids. The island is a straight box. The planet is bent (docs/PLANET.md): borders of
// voxels are planes through its middle, or spheres, and the ray stays straight. Every border is
// cut exactly.
//
// The planet has six faces. A piece that was cut out of it keeps the bent shape of its
// birthplace; the ray is moved there. It lies on one face and can reach over its four borders,
// so it has five parts.

import tp_render::gpu::data::{
    Space, Walk, OPAQUE, data, f, v3, i3, world_space, grid_space, grid_at, grid_turn, mat_at, opaque_at, cell,
    enter, walk, leaf_light, is_clear, material, pixel
};

const NEVER: f32 = 1e9;

@if(!TP_PLANET)
fn world_enter(o: vec3<f32>, d: vec3<f32>) -> Walk { return enter(world_space(), o, d); }

@if(!TP_PLANET)
fn world_walk(o: vec3<f32>, d: vec3<f32>, start: Walk, medium: u32, t_max: f32, eye: bool) -> Walk {
    return walk(world_space(), o, d, start, medium, t_max);
}

/// True address of a voxel of the world. The planet has other names for voxels beside a face.
@if(!TP_PLANET)
fn canon(v: vec3<i32>) -> vec3<i32> { return v; }

/// Address with fractions of a point, counted on from the face of voxel `v`.
@if(!TP_PLANET)
fn world_local(p: vec3<f32>, v: vec3<i32>) -> vec3<f32> { return p; }

/// Direction out of a side of a voxel.
@if(!TP_PLANET)
fn world_normal(v: vec3<i32>, n: vec3<i32>, p: vec3<f32>) -> vec3<f32> { return vec3<f32>(n); }

@if(!TP_PLANET)
fn grid_enter(g: u32, o: vec3<f32>, d: vec3<f32>) -> Walk { return enter(grid_space(g), o, d); }

@if(!TP_PLANET)
fn grid_walk(g: u32, o: vec3<f32>, d: vec3<f32>, start: Walk, medium: u32, t_max: f32) -> Walk {
    return walk(grid_space(g), o, d, start, medium, t_max);
}

@if(!TP_PLANET)
fn grid_local(g: u32, p: vec3<f32>, w: Walk) -> vec3<f32> { return p; }

/// Direction in the world out of the side of a voxel of a moving grid.
@if(!TP_PLANET)
fn grid_normal(g: u32, w: Walk, p: vec3<f32>) -> vec3<f32> { return grid_turn(g, vec3<f32>(w.n)); }

// ---- the planet ----

@if(TP_PLANET)
fn face_edge() -> i32 { return i32(data[44]); }
@if(TP_PLANET)
fn layer_count() -> i32 { return i32(data[45]); }
@if(TP_PLANET)
fn core_radius() -> f32 { return f32(data[46]); }
@if(TP_PLANET)
fn tan_at(i: i32) -> f32 { return f(constants::TP_TANS + u32(i)); }

fn axis_n(face: i32) -> vec3<f32> {
    let s = select(1.0, -1.0, (face & 1) == 1);
    return vec3(select(0.0, s, face < 2), select(0.0, s, face == 2 || face == 3), select(0.0, s, face > 3));
}

fn axis_a(face: i32) -> vec3<f32> {
    if face == 0 || face == 5 { return vec3(0.0, 1.0, 0.0); }
    if face == 1 || face == 3 { return vec3(0.0, 0.0, 1.0); }
    return vec3(1.0, 0.0, 0.0);
}

fn face_of(p: vec3<f32>) -> i32 {
    let q = abs(p);
    if q.x >= q.y && q.x >= q.z { return select(0, 1, p.x < 0.0); }
    if q.y >= q.z { return select(2, 3, p.y < 0.0); }
    return select(4, 5, p.z < 0.0);
}

/// Angle of a tangent from -1 to 1, in units of 45 degrees. Our own, because the one of the
/// graphics card may be wrong by a fifth of a voxel.
fn angle(t: vec2<f32>) -> vec2<f32> {
    let q = t * t;
    var r = q * -0.00516242394 + 0.02783674;
    r = r * q - 0.0711897239;
    r = r * q + 0.122768223;
    r = r * q - 0.177090153;
    r = r * q + 0.253967553;
    r = r * q - 0.424368978;
    r = r * q + 1.27323866;
    return r * t;
}

/// One face, or a part of a piece: directions of x, up and z in its middle, and the address of
/// its voxel (0, 0, 0).
struct Frame { a: vec3<f32>, n: vec3<f32>, b: vec3<f32>, base: vec3<i32> }

@if(TP_PLANET)
fn world_frame(face: i32) -> Frame {
    let a = axis_a(face);
    let n = axis_n(face);
    let pitch = face_edge() + 64;
    return Frame(a, n, cross(a, n), vec3(face % 3 * pitch + 32, 0, face / 3 * pitch + 32));
}

/// Parts of a piece: 0 = the face from which it counts, then beyond -x, +x, -z, +z.
@if(TP_PLANET)
fn piece_frame(g: u32, part: i32) -> Frame {
    let at = grid_at(g) + 32u;
    let corner = i3(at + 1u);
    let edge = face_edge();
    let face = i32(data[at]) - 1;
    let a = axis_a(face);
    let n = axis_n(face);
    let b = cross(a, n);
    switch part {
        case 1: { return Frame(n, -a, b, vec3(-edge, 0, 0) - corner); }
        case 2: { return Frame(-n, a, b, vec3(edge, 0, 0) - corner); }
        case 3: { return Frame(a, -b, n, vec3(0, 0, -edge) - corner); }
        case 4: { return Frame(a, b, -n, vec3(0, 0, edge) - corner); }
        default: { return Frame(a, n, b, -corner); }
    }
}

/// The part of a piece whose middle lies in a direction. -1 = the other side of the planet.
@if(TP_PLANET)
fn part_toward(g: u32, d: vec3<f32>) -> i32 {
    let f0 = piece_frame(g, 0);
    let q = vec3(dot(d, f0.a), dot(d, f0.n), dot(d, f0.b));
    if q.y > 0.5 { return 0; }
    if q.x < -0.5 { return 1; }
    if q.x > 0.5 { return 2; }
    if q.z < -0.5 { return 3; }
    if q.z > 0.5 { return 4; }
    return -1;
}

fn into(fr: Frame, p: vec3<f32>) -> vec3<f32> { return vec3(dot(p, fr.a), dot(p, fr.n), dot(p, fr.b)); }

/// Place in voxels with fractions, from a point in the directions of a frame.
@if(TP_PLANET)
fn bent(q: vec3<f32>) -> vec3<f32> {
    let xz = (angle(q.xz / q.y) * 0.5 + 0.5) * f32(face_edge());
    return vec3(xz.x, length(q) - core_radius(), xz.y);
}

@if(TP_PLANET)
fn face_at(v: vec3<i32>) -> i32 {
    let pitch = face_edge() + 64;
    return v.x / pitch + 3 * (v.z / pitch);
}

/// Carries a cell that lies beside a face to the next face. The folding is done on a cube with
/// whole numbers. xyz = address, w = face.
@if(TP_PLANET)
fn carry(face: i32, q: vec3<i32>) -> vec4<i32> {
    let edge = face_edge();
    let fr = world_frame(face);
    var a = 2 * q.x + 1 - edge;
    var b = 2 * q.z + 1 - edge;
    var c = 0;
    var toward = vec3(0.0);
    if abs(a) > edge {
        c = 2 * edge - abs(a);
        toward = fr.a * f32(sign(a));
        a = sign(a) * edge;
    } else {
        c = 2 * edge - abs(b);
        toward = fr.b * f32(sign(b));
        b = sign(b) * edge;
    }
    let p = fr.a * f32(a) + fr.n * f32(c) + fr.b * f32(b);
    let to = face_of(toward);
    let next = world_frame(to);
    let r = vec3<i32>(round(into(next, p)));
    return vec4(next.base + vec3((r.x + edge - 1) / 2, q.y, (r.z + edge - 1) / 2), to);
}

@if(TP_PLANET)
fn canon(v: vec3<i32>) -> vec3<i32> {
    let edge = face_edge();
    let face = face_at(v);
    let q = v - world_frame(face).base;
    if q.y < 0 || q.y >= layer_count() { return vec3(-1); }
    let x = q.x < 0 || q.x >= edge;
    let z = q.z < 0 || q.z >= edge;
    if !x && !z { return v; }
    // Beyond a corner of a face nothing exists.
    if x && z { return vec3(-1); }
    return carry(face, q).xyz;
}

@if(TP_PLANET)
fn world_local(p: vec3<f32>, v: vec3<i32>) -> vec3<f32> {
    let fr = world_frame(face_at(v));
    return bent(into(fr, p)) + vec3<f32>(fr.base);
}

@if(TP_PLANET)
fn side_normal(fr: Frame, v: vec3<i32>, n: vec3<i32>, p: vec3<f32>) -> vec3<f32> {
    if n.y != 0 { return p / length(p) * f32(n.y); }
    let q = v - fr.base + max(n, vec3(0));
    if n.x != 0 { return normalize(fr.a - fr.n * tan_at(q.x)) * f32(n.x); }
    if n.z != 0 { return normalize(fr.b - fr.n * tan_at(q.z)) * f32(n.z); }
    return vec3(0.0);
}

@if(TP_PLANET)
fn world_normal(v: vec3<i32>, n: vec3<i32>, p: vec3<f32>) -> vec3<f32> {
    return side_normal(world_frame(face_at(v)), v, n, p);
}

/// First voxel of a ray on the planet.
@if(TP_PLANET)
fn world_enter(o: vec3<f32>, d: vec3<f32>) -> Walk {
    let sky = core_radius() + f32(layer_count());
    let near = -dot(o, d);
    let h = length(o + d * near);
    var w = Walk(0.0, vec3(0), vec3(0), 0u, false, 0);
    if h >= sky { return w; }
    let half = sqrt((sky - h) * (sky + h));
    if near + half <= 0.0 { return w; }
    w.t = max(near - half, 0.0);
    var layer = -1;
    if near - half > 0.0 {
        w.n = vec3(0, 1, 0);
        layer = layer_count() - 1;
    } else if length(o) < core_radius() {
        w.t = near + sqrt(max((core_radius() - h) * (core_radius() + h), 0.0));
        w.n = vec3(0, -1, 0);
        layer = 0;
    }
    let p = o + d * w.t;
    w.face = face_of(p);
    let fr = world_frame(w.face);
    var q = clamp(vec3<i32>(floor(bent(into(fr, p)))), vec3(0), vec3(face_edge(), layer_count(), face_edge()) - 1);
    if layer >= 0 { q.y = layer; }
    w.v = q + fr.base;
    w.found = true;
    return w;
}

/// Follows a straight ray through bent voxels until the material is no longer `medium`.
/// `g` = number of a piece, or -1 for the world.
@if(TP_PLANET)
fn bent_walk(s: Space, g: i32, o: vec3<f32>, d: vec3<f32>, start: Walk, medium: u32, t_max: f32, eye: bool) -> Walk {
    var w = start;
    let edge = face_edge();
    let core = core_radius();
    let near = -dot(o, d);
    let h = length(o + d * near);
    var fr: Frame;
    if g < 0 { fr = world_frame(w.face); } else { fr = piece_frame(u32(g), w.face); }
    var lo = into(fr, o);
    var ld = into(fr, d);
    // Along a straight line x and z only ever grow or only ever shrink: these signs stay.
    var ti = ld.x * lo.y - lo.x * ld.y;
    var tj = ld.z * lo.y - lo.z * ld.y;
    // Lowest and highest layer, the same in all frames.
    let floor_y = s.lo.y - fr.base.y;
    let top_y = s.hi.y - fr.base.y;
    for (var i = 0; i < 700; i++) {
        let c = cell(s, w.v, eye && w.t * pixel > 2.5);
        if c.x != medium {
            w.mat = c.x;
            w.found = true;
            return w;
        }
        let size = i32(c.y);
        let at = (w.v & vec3(-size)) - fr.base;
        let hi = at + size;
        var next = vec3(NEVER);
        if ti != 0.0 {
            let k = tan_at(clamp(select(at.x, hi.x, ti > 0.0), 0, edge));
            let q = ld.x - k * ld.y;
            if q * ti > 0.0 { next.x = (k * lo.y - lo.x) / q; }
        }
        if tj != 0.0 {
            let k = tan_at(clamp(select(at.z, hi.z, tj > 0.0), 0, edge));
            let q = ld.z - k * ld.y;
            if q * tj > 0.0 { next.z = (k * lo.y - lo.z) / q; }
        }
        let below = core + f32(at.y);
        let above = core + f32(hi.y);
        var way = 1;
        if w.t < near && below > h {
            next.y = near - sqrt((below - h) * (below + h));
            way = -1;
        } else {
            next.y = near + sqrt(max((above - h) * (above + h), 0.0));
        }
        let go = max(min(next.x, min(next.y, next.z)), w.t);
        var move_ = vec3(0);
        if next.y <= next.x && next.y <= next.z { move_.y = way; }
        else if next.x <= next.z { move_.x = select(-1, 1, ti > 0.0); }
        else { move_.z = select(-1, 1, tj > 0.0); }
        w.t = go;
        var q: vec3<i32>;
        if size == 1 {
            q = at + move_;
        } else {
            let a = max(at, vec3(0, -100000, 0));
            let b = min(hi, vec3(edge, 100000, edge));
            q = clamp(vec3<i32>(floor(bent(lo + ld * go))), a, b - 1);
            q = select(q, select(a - 1, b, move_ > vec3(0)), move_ != vec3(0));
        }
        w.n = -move_;
        w.v = q + fr.base;
        if go >= t_max || q.y >= top_y { break; }

        if q.y < floor_y {
            // Through the hollow middle to the other side. The floor of a piece is round too.
            let r = core + f32(floor_y);
            w.t = max(near + sqrt(max((r - h) * (r + h), 0.0)), go);
            if w.t >= t_max || h >= r { break; }
            let p = o + d * w.t;
            if g < 0 {
                w.face = face_of(p);
                fr = world_frame(w.face);
            } else {
                w.face = part_toward(u32(g), axis_n(face_of(p)));
                if w.face < 0 { break; }
                fr = piece_frame(u32(g), w.face);
            }
            q = clamp(vec3<i32>(floor(bent(into(fr, p)))), vec3(0), vec3(edge - 1));
            q.y = floor_y;
            w.n = vec3(0, -1, 0);
            w.v = q + fr.base;
        } else if q.x < 0 || q.x >= edge || q.z < 0 || q.z >= edge {
            // Over the border of a face. The side behind is the one we came from.
            let back = fr.n;
            if g < 0 {
                let to = carry(w.face, q);
                w.face = to.w;
                w.v = to.xyz;
                fr = world_frame(w.face);
            } else {
                w.face = part_toward(u32(g), fr.a * f32(move_.x) + fr.b * f32(move_.z));
                if w.face < 0 { break; }
                fr = piece_frame(u32(g), w.face);
                var r = clamp(vec3<i32>(floor(bent(into(fr, o + d * go)))), vec3(0), vec3(edge - 1));
                r.y = q.y;
                w.v = r + fr.base;
            }
            w.n = vec3<i32>(round(into(fr, back)));
        } else {
            if g >= 0 && (any(w.v.xz < s.lo.xz) || any(w.v.xz >= s.hi.xz)) { break; }
            continue;
        }
        if g >= 0 && (any(w.v < s.lo) || any(w.v >= s.hi)) { break; }
        lo = into(fr, o);
        ld = into(fr, d);
        ti = ld.x * lo.y - lo.x * ld.y;
        tj = ld.z * lo.y - lo.z * ld.y;
    }
    w.mat = 0u;
    w.found = false;
    return w;
}

/// `eye` = a ray of the eye: far away it takes whole leaves, so that thin things stay visible.
@if(TP_PLANET)
fn world_walk(o: vec3<f32>, d: vec3<f32>, start: Walk, medium: u32, t_max: f32, eye: bool) -> Walk {
    return bent_walk(world_space(), -1, o, d, start, medium, t_max, eye);
}

// ---- pieces of the planet ----

@if(TP_PLANET)
fn is_piece(g: u32) -> bool { return data[grid_at(g) + 32u] != 0u; }

/// The ray comes in through one of the four walls of the box, its roof or its round floor.
@if(TP_PLANET)
fn piece_enter(g: u32, o: vec3<f32>, d: vec3<f32>) -> Walk {
    let s = grid_space(g);
    let edge = face_edge();
    let near = -dot(o, d);
    let h = length(o + d * near);
    var best = Walk(NEVER, vec3(0), vec3(0), 0u, false, 0);
    for (var part = 0; part < 5; part++) {
        let fr = piece_frame(g, part);
        let a = max(s.lo - fr.base, vec3(0, -100000, 0));
        let b = min(s.hi - fr.base, vec3(edge, 100000, edge));
        if any(a >= b) { continue; }
        let lo = into(fr, o);
        let ld = into(fr, d);
        // Inside where dot(plane, point) > 0.
        var planes = array<vec3<f32>, 5>(
            vec3(1.0, -tan_at(a.x), 0.0), vec3(-1.0, tan_at(b.x), 0.0),
            vec3(0.0, -tan_at(a.z), 1.0), vec3(0.0, tan_at(b.z), -1.0), vec3(0.0, 1.0, 0.0));
        var t0 = 0.0;
        var t1 = NEVER;
        var n = vec3(0);
        for (var i = 0; i < 5; i++) {
            let p = dot(planes[i], lo);
            let q = dot(planes[i], ld);
            if q > 0.0 {
                if -p / q > t0 {
                    t0 = -p / q;
                    n = vec3(select(0, select(1, -1, i == 0), i < 2), 0, select(0, select(1, -1, i == 2), i == 2 || i == 3));
                }
            } else if q < 0.0 {
                t1 = min(t1, -p / q);
            } else if p < 0.0 {
                t1 = -1.0;
            }
        }
        let top = core_radius() + f32(b.y);
        if h >= top { continue; }
        let half = sqrt((top - h) * (top + h));
        if near - half > t0 {
            t0 = near - half;
            n = vec3(0, 1, 0);
        }
        t1 = min(t1, near + half);
        let low = core_radius() + f32(a.y);
        let p0 = o + d * t0;
        if dot(p0, p0) < low * low * 0.9999999 {
            t0 = near + sqrt(max((low - h) * (low + h), 0.0));
            n = vec3(0, -1, 0);
        }
        if t0 >= t1 || t0 >= best.t { continue; }
        var q = clamp(vec3<i32>(floor(bent(into(fr, o + d * t0)))), a, b - 1);
        if n.y > 0 { q.y = b.y - 1; }
        if n.y < 0 { q.y = a.y; }
        if n.x != 0 { q.x = select(a.x, b.x - 1, n.x > 0); }
        if n.z != 0 { q.z = select(a.z, b.z - 1, n.z > 0); }
        best = Walk(t0, q + fr.base, n, 0u, true, part);
    }
    return best;
}

@if(TP_PLANET)
fn grid_enter(g: u32, o: vec3<f32>, d: vec3<f32>) -> Walk {
    if is_piece(g) { return piece_enter(g, o, d); }
    return enter(grid_space(g), o, d);
}

@if(TP_PLANET)
fn grid_walk(g: u32, o: vec3<f32>, d: vec3<f32>, start: Walk, medium: u32, t_max: f32) -> Walk {
    if is_piece(g) { return bent_walk(grid_space(g), i32(g), o, d, start, medium, t_max, false); }
    return walk(grid_space(g), o, d, start, medium, t_max);
}

@if(TP_PLANET)
fn grid_local(g: u32, p: vec3<f32>, w: Walk) -> vec3<f32> {
    if !is_piece(g) { return p; }
    let fr = piece_frame(g, w.face);
    return bent(into(fr, p)) + vec3<f32>(fr.base);
}

/// `p` = the point in the space of the grid.
@if(TP_PLANET)
fn grid_normal(g: u32, w: Walk, p: vec3<f32>) -> vec3<f32> {
    if !is_piece(g) { return grid_turn(g, vec3<f32>(w.n)); }
    return grid_turn(g, side_normal(piece_frame(g, w.face), w.v, w.n, p));
}

/// Middle of a voxel of the planet, on its lower side.
@if(TP_PLANET)
fn world_point(v: vec3<i32>) -> vec3<f32> {
    let fr = world_frame(face_at(v));
    let q = v - fr.base;
    let x = (tan_at(q.x) + tan_at(q.x + 1)) * 0.5;
    let z = (tan_at(q.z) + tan_at(q.z + 1)) * 0.5;
    return normalize(fr.a * x + fr.n + fr.b * z) * (core_radius() + f32(q.y));
}

@if(!TP_PLANET)
fn world_point(v: vec3<i32>) -> vec3<f32> { return vec3<f32>(v) + 0.5; }

/// Address of a true voxel counted on from the face of `near`, over its border if needed.
@if(TP_PLANET)
fn beside(near: vec3<i32>, v: vec3<i32>) -> vec3<i32> {
    let f0 = face_at(near);
    let f1 = face_at(v);
    if f0 == f1 { return v; }
    let edge = face_edge();
    let a = world_frame(f0);
    let b = world_frame(f1);
    let q = v - b.base;
    let c = vec3<i32>(round(into(a, b.a * f32(2 * q.x + 1 - edge) + b.n * f32(edge) + b.b * f32(2 * q.z + 1 - edge))));
    if c.y == -edge { return vec3(-10000); }
    let deep = (edge - 1 - c.y) / 2;
    var x = (c.x + edge - 1) / 2;
    var z = (c.z + edge - 1) / 2;
    if abs(c.x) == edge { x = select(-1 - deep, edge + deep, c.x > 0); }
    else { z = select(-1 - deep, edge + deep, c.z > 0); }
    return a.base + vec3(x, q.y, z);
}

@if(!TP_PLANET)
fn beside(near: vec3<i32>, v: vec3<i32>) -> vec3<i32> { return v; }

// ---- the same for both worlds ----

/// Is this voxel filled with something light cannot pass? `v` may lie beside a face.
fn solid_at(s: Space, v: vec3<i32>) -> bool {
    if s.world { return opaque_at(s, canon(v)); }
    return opaque_at(s, v);
}

fn material_at(s: Space, v: vec3<i32>) -> u32 {
    if s.world { return mat_at(s, canon(v)); }
    return mat_at(s, v);
}

/// Share of light that gets through the world, 0 to 1. Water and glass let most of it pass.
/// `lamp`: the ray goes to the middle of a lamp. What shines itself throws no shadow then.
///
/// Every place in the shader that calls this makes the shader longer, and the graphics driver
/// needs seconds more to translate it. So there are few of them.
fn world_light(o: vec3<f32>, d: vec3<f32>, t_max: f32, lamp: bool) -> f32 {
    var w = world_enter(o, d);
    if !w.found { return 1.0; }
    var light = 1.0;
    var medium = 0u;
    for (var i = 0; i < 6; i++) {
        w = world_walk(o, d, w, medium, t_max, false);
        if !w.found { return light; }
        if w.mat != 0u {
            if !is_clear(w.mat) {
                if lamp && material(mat_at(world_space(), w.v)).glow > 0.0 { return light; }
                return 0.0;
            }
            light *= 0.85;
        }
        medium = w.mat;
    }
    return light;
}

/// The same as `world_light` for a moving grid. The ray is given in its own space.
fn grid_light(g: u32, o: vec3<f32>, d: vec3<f32>, t_max: f32) -> f32 {
    var w = grid_enter(g, o, d);
    if !w.found { return 1.0; }
    var light = 1.0;
    var medium = 0u;
    for (var i = 0; i < 6; i++) {
        w = grid_walk(g, o, d, w, medium, t_max);
        if !w.found { return light; }
        if w.mat != 0u {
            if !is_clear(w.mat) { return 0.0; }
            light *= 0.85;
        }
        medium = w.mat;
    }
    return light;
}

/// Sky light at a point, 0 = dark cave, 1 = open sky.
fn sky_light(p: vec3<f32>) -> f32 {
    let size = i3(0u) >> vec3(2u);
    var q = p * 0.25 - 0.5;
    @if(TP_PLANET) {
        let fr = world_frame(face_of(p));
        q = (bent(into(fr, p)) + vec3<f32>(fr.base)) * 0.25 - 0.5;
    }
    let base = floor(q);
    let part = q - base;
    var sum = 0.0;
    var weight = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3(k & 1, k >> 2u, (k >> 1u) & 1);
        var l = vec3<i32>(base) + o;
        let w3 = mix(1.0 - part, part, vec3<f32>(o));
        let w = w3.x * w3.y * w3.z;
        @if(TP_PLANET) {
            // Above is open sky, the hollow middle is dark.
            if l.y >= size.y || l.y < 0 {
                weight += w;
                sum += select(0.0, w, l.y > 0);
                continue;
            }
            let v = canon(l * 4);
            if v.x < 0 { continue; }
            l = v >> vec3(2u);
        }
        @if(!TP_PLANET) {
            if any(l < vec3(0)) || any(l >= size) {
                sum += w;
                weight += w;
                continue;
            }
        }
        let n = leaf_light(l);
        if n != 0u {
            sum += w * f32(n - 1u) / 14.0;
            weight += w;
        }
    }
    return select(0.0, sum / weight, weight > 1e-4);
}
