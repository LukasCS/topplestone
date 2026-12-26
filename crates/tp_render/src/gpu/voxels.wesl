// The parts that Bevy calls: world, moving grids, builder preview and crumbs.

import bevy_pbr::render::{mesh_view_bindings::view, mesh_functions::{get_tag, get_world_from_local}};
import tp_render::gpu::data::{
    data, f, v3, up, material, is_clear, grid_at, grid_space, grid_point, grid_dir, grid_turn, mat_at, enter, walk
};
import tp_render::gpu::shade::{
    March, Surface, FAR, march, world_colour, shade_world, haze, lit, corners, rims, voxel_colour, shine_of, wave_glow,
    sun_light, sky_light, mirror, glass_edge
};

struct Out {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

struct Ray { o: vec3<f32>, d: vec3<f32> }

fn eye_ray(pixel: vec2<f32>) -> Ray {
    let vp = view.main_pass_viewport;
    let ndc = (pixel - vp.xy) / vp.zw * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    let far = view.view_from_clip * vec4(ndc, 0.5, 1.0);
    let d = normalize((view.world_from_view * vec4(far.xyz / far.w, 0.0)).xyz);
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
fn world_fragment(@builtin(position) pixel: vec4<f32>) -> Out {
    let ray = eye_ray(pixel.xy);
    let m = march(ray.o, ray.d, FAR);
    var depth = 0.0;
    if m.t < FAR { depth = depth_of(ray.o + ray.d * m.t); }
    return Out(vec4(world_colour(ray.o, ray.d, m), 1.0), depth);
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
    var w = enter(s, o, d);
    if !w.found { discard; }
    // Through glass and ice inside the grid to the first opaque voxel.
    var medium = 0u;
    var since = 0.0;
    var first = FAR;
    var through = vec3(1.0);
    var add = vec3(0.0);
    var solid = false;
    for (var i = 0; i < 8; i++) {
        w = walk(s, o, d, w, medium, FAR);
        if medium != 0u {
            through *= exp(-(1.0 - material(medium).b) * (0.35 + (w.t - since) * 0.22));
        }
        if !w.found { break; }
        if w.mat != 0u && !is_clear(w.mat) { solid = true; break; }
        if w.mat != 0u {
            first = min(first, w.t);
            let n = grid_turn(in.grid, vec3<f32>(w.n));
            let p = ray.o + ray.d * w.t;
            let open = sky_light(p + n * 1.5);
            let sun = open * sun_light(p + n * 0.02);
            let fresnel = 0.05 + 0.6 * pow(1.0 - max(-dot(ray.d, n), 0.0), 4.0);
            let body = material(w.mat).a * (v3(12u) * sun * 0.7 + v3(16u) * open) * (0.10 + 0.45 * glass_edge(s, w.v, w.n, o + d * w.t, w.mat, w.t));
            add += through * (fresnel * mirror(p, ray.d, n, sun, 90.0) * open + body);
            through *= 0.92 - fresnel;
        }
        medium = w.mat;
        since = w.t;
    }
    if !solid && first >= FAR { discard; }
    let t = min(first, select(FAR, w.t, solid));

    // Water and glass of the world between the eye and the grid.
    let m = march(ray.o, ray.d, t);
    if m.hit || m.t < t { discard; }

    var behind: vec3<f32>;
    if solid {
        let n = grid_turn(in.grid, vec3<f32>(w.n));
        var local = o + d * w.t;
        local = select(local, vec3<f32>(w.v + max(w.n, vec3(0))), w.n != vec3(0));
        let p = ray.o + ray.d * w.t;
        let mat = material(mat_at(s, w.v));
        var albedo = voxel_colour(mat.a, mat.b, w.v + i32(data[at + 31u]) * 17, w.t);
        var corner = 1.0;
        if any(w.n != vec3(0)) {
            corner = corners(s, w.v, w.n, local);
            let scale = f(at + 30u);
            let edge = 120.0 * scale;
            if w.t < edge { albedo *= 1.0 + 0.16 * rims(s, w.v, w.n, local, 0.07) * smoothstep(edge, edge * 0.5, w.t); }
        }
        let col = lit(Surface(p, n, albedo, mat.glow, shine_of(mat.flags), corner), ray.d);
        behind = haze(col + wave_glow(p) * albedo, ray.d, m.hazed, w.t);
    } else {
        let rest = march(ray.o, ray.d, FAR);
        behind = world_colour(ray.o, ray.d, rest);
    }
    let col = m.add + m.through * (add + through * behind);
    return Out(vec4(col, 1.0), depth_of(ray.o + ray.d * t));
}

// ---- builder preview ----

@fragment
fn ghost_fragment(in: BoxOut) -> Out {
    let ray = eye_ray(in.position.xy);
    let s = grid_space(in.grid);
    let at = grid_at(in.grid);
    let o = grid_point(in.grid, ray.o);
    let d = grid_dir(in.grid, ray.d);
    let start = enter(s, o, d);
    if !start.found { discard; }
    let w = walk(s, o, d, start, 0u, FAR);
    if !w.found { discard; }
    var local = o + d * w.t;
    let n = grid_turn(in.grid, vec3<f32>(w.n));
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
    let size = f(at + 3u);
    let angle = f(at + 5u);
    let axis = normalize(vec3(sin(place.x * 1.7), 0.6, cos(place.x * 2.9)));
    let c = cos(angle);
    let s = sin(angle);
    let p = position * size;
    let turned = p * c + cross(axis, p) * s + axis * dot(axis, p) * (1.0 - c);
    let n = normal * c + cross(axis, normal) * s + axis * dot(axis, normal) * (1.0 - c);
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
        col = lit(Surface(in.world, normalize(in.normal), col, 0.0, 0u, 1.0), ray.d);
    }
    col = haze(col, ray.d, m.hazed, t);
    return Out(vec4(m.add + m.through * col, 1.0), in.position.z);
}
