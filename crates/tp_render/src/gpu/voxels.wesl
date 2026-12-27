// The parts that Bevy calls: world, moving grids, builder preview and crumbs.

import bevy_pbr::render::{mesh_view_bindings::view, mesh_functions::{get_tag, get_world_from_local}};
import tp_render::gpu::data::{
    data, f, v3, up, up_at, material, is_clear, pixel, grid_at, grid_space, grid_point, grid_dir, mat_at
};
import tp_render::gpu::bent::{grid_enter, grid_walk, grid_local, grid_normal, sky_light};
import tp_render::gpu::air::{FAR, air_at, air_of_eye, haze, clouds_over};
import tp_render::gpu::shade::{
    March, Surface, march, world_surface, behind, lit, corners, rims, voxel_colour, shine_of, surface_light, mirror,
    glass_edge
};

struct Out {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

const NOTHING = Surface(vec3(0.0), vec3(0.0), vec3(0.0), 0.0, 0u, 1.0, vec3(0.0));

struct Ray { o: vec3<f32>, d: vec3<f32> }

fn eye_ray(spot: vec2<f32>) -> Ray {
    let vp = view.main_pass_viewport;
    let ndc = (spot - vp.xy) / vp.zw * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    let far = view.view_from_clip * vec4(ndc, 0.5, 1.0);
    let d = normalize((view.world_from_view * vec4(far.xyz / far.w, 0.0)).xyz);
    pixel = 2.0 / (view.clip_from_view[1][1] * vp.w);
    return Ray(view.world_position * 4.0, d);
}

/// Depth of a point (in world voxels) the way Bevy stores it: 1 is near, 0 is far.
fn depth_of(p: vec3<f32>) -> f32 {
    let clip = view.clip_from_world * vec4(p * 0.25, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}

// ---- world: one triangle over the whole picture ----

@vertex
fn world_vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return vec4(position.xy, 0.0, 1.0);
}

@fragment
fn world_fragment(@builtin(position) spot: vec4<f32>) -> Out {
    let ray = eye_ray(spot.xy);
    let m = march(ray.o, ray.d, FAR);
    var depth = 0.0;
    if m.t < FAR { depth = depth_of(ray.o + ray.d * m.t); }
    let air = air_of_eye(ray.o, ray.d);
    var s = NOTHING;
    if m.hit { s = world_surface(ray.o, ray.d, m); }
    let col = m.add + m.through * behind(air, m, ray.o, ray.d, m.hit, s, m.t);
    return Out(vec4(clouds_over(air, col, ray.o, ray.d, m.t), 1.0), depth);
}

// ---- moving grids: the back faces of a box ----

struct BoxOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) grid: u32,
}

@vertex
fn grid_vertex(@builtin(instance_index) i: u32, @location(0) position: vec3<f32>) -> BoxOut {
    let world = get_world_from_local(i) * vec4(position, 1.0);
    return BoxOut(view.clip_from_world * world, get_tag(i));
}

@fragment
fn grid_fragment(in: BoxOut) -> Out {
    let ray = eye_ray(in.position.xy);
    let s = grid_space(in.grid);
    let at = grid_at(in.grid);
    let o = grid_point(in.grid, ray.o);
    let d = grid_dir(in.grid, ray.d);
    var w = grid_enter(in.grid, o, d);
    if !w.found { discard; }
    // Through glass and ice inside the grid to the first opaque voxel.
    var medium = 0u;
    var since = 0.0;
    var first = FAR;
    var through = vec3(1.0);
    var add = vec3(0.0);
    var solid = false;
    for (var i = 0; i < 8; i++) {
        w = grid_walk(in.grid, o, d, w, medium, FAR);
        if medium != 0u {
            through *= exp(-(1.0 - material(medium).b) * (0.35 + (w.t - since) * 0.22));
        }
        if !w.found { break; }
        if w.mat != 0u && !is_clear(w.mat) { solid = true; break; }
        if w.mat != 0u {
            first = min(first, w.t);
            let local = o + d * w.t;
            let n = grid_normal(in.grid, w, local);
            let p = ray.o + ray.d * w.t;
            let air = air_at(up_at(p));
            let open = sky_light(p + n * 1.5);
            let sun = open * glass_light(p + n * 0.02, air.toward);
            let fresnel = 0.05 + 0.6 * pow(1.0 - max(-dot(ray.d, n), 0.0), 4.0);
            let edge = glass_edge(s, w.v, w.n, grid_local(in.grid, local, w), w.mat, w.t);
            let body = material(w.mat).a * (air.light * sun * 0.7 + air.top * open) * (0.10 + 0.45 * edge);
            add += through * (fresnel * mirror(air, p, ray.d, n, sun, 90.0) * open + body);
            through *= 0.92 - fresnel;
        }
        medium = w.mat;
        since = w.t;
    }
    if !solid && first >= FAR { discard; }
    let t = min(first, select(FAR, w.t, solid));

    // Water and glass of the world between the eye and the grid. If the grid has only glass,
    // a second time without an end: the world behind it.
    var m: March;
    var rest: March;
    for (var i = 0; i < 2; i++) {
        rest = march(ray.o, ray.d, select(FAR, t, i == 0));
        if i == 0 {
            m = rest;
            if m.hit || m.t < t { discard; }
            if solid { break; }
        }
    }

    var surface = NOTHING;
    var far = w.t;
    if solid {
        let n = grid_normal(in.grid, w, o + d * w.t);
        var local = grid_local(in.grid, o + d * w.t, w);
        local = select(local, vec3<f32>(w.v + max(w.n, vec3(0))), w.n != vec3(0));
        let mat = material(mat_at(s, w.v));
        var albedo = voxel_colour(mat.a, mat.b, w.v + i32(data[at + 31u]) * 17, w.t);
        var corner = 1.0;
        if any(w.n != vec3(0)) {
            corner = corners(s, w.v, w.n, local);
            let scale = f(at + 30u);
            let edge = 120.0 * scale;
            if w.t < edge { albedo *= 1.0 + 0.16 * rims(s, w.v, w.n, local, 0.07) * smoothstep(edge, edge * 0.5, w.t); }
        }
        surface = Surface(ray.o + ray.d * w.t, n, albedo, mat.glow, shine_of(mat.flags), corner, vec3(0.0));
    } else if rest.hit {
        surface = world_surface(ray.o, ray.d, rest);
        far = rest.t;
    }
    let air = air_of_eye(ray.o, ray.d);
    var back = behind(air, rest, ray.o, ray.d, solid || rest.hit, surface, far);
    if !solid { back = rest.add + rest.through * back; }
    let col = m.add + m.through * (add + through * back);
    return Out(vec4(clouds_over(air, col, ray.o, ray.d, t), 1.0), depth_of(ray.o + ray.d * t));
}

@if(!TP_PLANET)
fn glass_light(p: vec3<f32>, d: vec3<f32>) -> f32 { return surface_light(p, d); }
/// On the planet glass that moves is always in the sun. A ray for it would make the shader long.
@if(TP_PLANET)
fn glass_light(p: vec3<f32>, d: vec3<f32>) -> f32 { return 1.0; }

// ---- builder preview ----

@fragment
fn ghost_fragment(in: BoxOut) -> Out {
    let ray = eye_ray(in.position.xy);
    let s = grid_space(in.grid);
    let at = grid_at(in.grid);
    let o = grid_point(in.grid, ray.o);
    let d = grid_dir(in.grid, ray.d);
    let start = grid_enter(in.grid, o, d);
    if !start.found { discard; }
    let w = grid_walk(in.grid, o, d, start, 0u, FAR);
    if !w.found { discard; }
    let local = grid_local(in.grid, o + d * w.t, w);
    let n = grid_normal(in.grid, w, o + d * w.t);
    var rim = 0.0;
    if any(w.n != vec3(0)) {
        rim = rims(s, w.v, w.n, local, clamp(0.05 + w.t * 0.0015, 0.05, 0.3));
    }
    let shade = 0.75 + 0.25 * dot(n, normalize(up() + vec3(0.3, 0.0, 0.2)));
    let color = v3(at + 26u);
    let alpha = f(at + 29u);
    // A little nearer, so that a preview on a wall does not flicker.
    let p = ray.o + ray.d * max(w.t - 0.04 - w.t * 0.0005, 0.0);
    return Out(vec4(color * shade * (1.0 + rim * 0.6), clamp(alpha + rim * 0.45, 0.0, 1.0)), depth_of(p));
}

// ---- crumbs: many small cubes in one mesh ----

struct CrumbOut {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
}

/// `place.x` = number of the crumb.
@vertex
fn crumb_vertex(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) place: vec2<f32>) -> CrumbOut {
    let at = constants::TP_CRUMBS + u32(place.x + 0.5) * 8u;
    var turned = vec3(0.0);
    var n = normal;
    if data[at + 7u] == 0u {
        let size = f(at + 3u);
        let angle = f(at + 5u);
        let axis = normalize(vec3(sin(place.x * 1.7), 0.6, cos(place.x * 2.9)));
        let c = cos(angle);
        let s = sin(angle);
        let p = position * size;
        turned = p * c + cross(axis, p) * s + axis * dot(axis, p) * (1.0 - c);
        n = normal * c + cross(axis, normal) * s + axis * dot(axis, normal) * (1.0 - c);
    } else {
        // A box with three edges and a turn of its own: 1/1023 of 4 m, in voxels.
        let e = data[at + 3u];
        let edges = vec3(f32(e & 1023u), f32((e >> 10u) & 1023u), f32((e >> 20u) & 1023u)) * (16.0 / 1023.0);
        let q = normalize(unpack4x8snorm(data[at + 5u]));
        let p = position * edges;
        turned = p + 2.0 * cross(q.xyz, cross(q.xyz, p) + q.w * p);
        n = normal + 2.0 * cross(q.xyz, cross(q.xyz, normal) + q.w * normal);
    }
    let world = v3(at) + turned;
    let col = unpack4x8unorm(data[at + 4u]);
    let linear = pow(col.rgb, vec3(2.2));
    return CrumbOut(view.clip_from_world * vec4(world * 0.25, 1.0), world, n, vec4(linear, f(at + 6u)));
}

@fragment
fn crumb_fragment(in: CrumbOut) -> Out {
    let ray = eye_ray(in.position.xy);
    let t = length(in.world - ray.o);
    let m = march(ray.o, ray.d, t);
    if m.hit { discard; }
    var col = in.color.rgb;
    if in.color.a > 0.0 {
        // Fire shines by itself. Sun light on top would turn it pink.
        col *= 0.55 + in.color.a;
    } else {
        col = lit(Surface(in.world, normalize(in.normal), col, 0.0, 0u, 1.0, vec3(0.0)), ray.d);
    }
    let air = air_of_eye(ray.o, ray.d);
    col = m.add + m.through * haze(air, col, ray.o, ray.d, m.hazed, t);
    return Out(vec4(clouds_over(air, col, ray.o, ray.d, t), 1.0), in.position.z);
}
