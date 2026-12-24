// The bindings of the hair material, and the coverage that every pass of it uses.
// The layout of `HairUniform` matches `render/material.rs`.
import bevy_pbr::render::mesh_view_bindings::view;

struct HairUniform {
    // The linear pigment of the mean fiber; w: the contrast between fibers.
    pigment: vec4<f32>,
    // The linear colour of a gray fiber; w: the share of gray fibers.
    gray: vec4<f32>,
    // Each tile in the coordinates of its layer: left, top, width, height.
    places: array<vec4<f32>, 16>,
    // The fineness of each tile, four to a vector.
    fine: array<vec4<f32>, 4>,
    tile_count: u32,
    view: u32,
    cutoff: f32,
    // The mean linear luminance of the covered fibers of the atlas.
    mean: f32,
    // The tile of the single strands. The color pass draws them; they are too thin for
    // the depth pass and for a shadow map.
    strand_tile: u32,
    // The width of a single strand in meters.
    strand_width: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> hair: HairUniform;
// Each map is an array with one layer for each tile of the atlas, with linear data.
// The square root of the brightness, the depth in the lock, the gray rank, the coverage.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var fiber_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var fiber_sampler: sampler;
// The direction across the tile, the grain of the fiber, 4 r (1 - r) of the rank, the lock.
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var flow_texture: texture_2d_array<f32>;

const VIEW_SHADED: u32 = 0u;
const VIEW_COLOR: u32 = 1u;
const VIEW_OPACITY: u32 = 2u;
const VIEW_TANGENT: u32 = 3u;
const VIEW_ROUGHNESS: u32 = 4u;
const VIEW_SHADOW: u32 = 5u;

// The least width of the strip of a single strand in pixels.
const STRAND_PIXELS: f32 = 1.1;

// The number of pixels that one meter covers at a point.
fn pixels_per_meter(P: vec3<f32>) -> f32 {
    let z = dot(
        vec4(view.view_from_world[0].z, view.view_from_world[1].z, view.view_from_world[2].z, view.view_from_world[3].z),
        vec4(P, 1.0),
    );
    let w = select(max(-z, 1e-4), 1.0, view.clip_from_view[3].w == 1.0);
    return 0.5 * view.viewport.w * abs(view.clip_from_view[1][1]) / w;
}

// The share of its strip that a single strand covers: less than 1 where the strip is as
// wide as a pixel and the strand is not. Every other strip has 1.
fn strand_share(s: Strand, P: vec3<f32>) -> f32 {
    if s.layer != hair.strand_tile {
        return 1.0;
    }
    return saturate(hair.strand_width * pixels_per_meter(P) / STRAND_PIXELS);
}

// A point of a strip, and where the maps hold it.
struct Strand {
    // The position in the tile: x across it, y from the root to the tip.
    local: vec2<f32>,
    // The distance from the root of the strip and the length of the strip, in meters.
    arc: f32,
    length: f32,
    // The group value of the strip.
    group: f32,
    // How close the point lies to the edge of the hair: 1 on the edge, 0 from
    // `EDGE_BAND` of the strips inside.
    edge: f32,
    // 0 for a dense lock, 1 for a single strand.
    fine: f32,
    // The layer of the maps, the coordinates in it and their change over a pixel.
    layer: u32,
    uv: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
}

// The values of a mesh without them: the middle of the first tile, away from the root and
// from the edge of the hair.
const NO_PLACE: vec2<f32> = vec2(140.5, 1.0);
const NO_STRAND: vec2<f32> = vec2(40.6, 0.0);
// The place in its tile at which a strip begins, as in `strips::START`.
const START: f32 = 0.012;

// `place` and `values` are the two texture coordinates of the mesh, packed as in
// `strips::Strand`. The quotient of two values that are even over a piece of the strip gives
// the place across it: the fibers then run straight through a piece that gets narrower.
fn strand_at(place: vec2<f32>, values: vec2<f32>) -> Strand {
    var s: Strand;
    let across = (fract(place.x) - 0.05) / 0.9 / max(place.y, 1e-4);
    let code = floor(place.x) / 255.0;
    let group = floor(values.x / 1.25);
    let down = values.x - group * 1.25 - 0.1;
    s.length = code * code;
    s.arc = max(down - START, 0.0) * s.length;
    s.group = (group + 0.5) / 64.0;
    s.edge = saturate((fract(values.y) - 0.02) / 0.96);
    s.layer = min(u32(max(values.y, 0.0)), max(hair.tile_count, 1u) - 1u);
    s.fine = hair.fine[s.layer / 4u][s.layer % 4u];
    // The center of a pixel can lie outside a thin strip. Read the strip at its side then,
    // and take the level from the slope of the coordinates before this limit.
    s.local = saturate(vec2(across, down));
    let rect = hair.places[s.layer];
    s.uv = rect.xy + s.local * rect.zw;
    // Past a side of the strip the quotient grows without a limit.
    s.dx = clamp(dpdx(vec2(across, down)), vec2(-0.5), vec2(0.5)) * rect.zw;
    s.dy = clamp(dpdy(vec2(across, down)), vec2(-0.5), vec2(0.5)) * rect.zw;
    return s;
}

fn sample_fiber(s: Strand) -> vec4<f32> {
    return textureSampleGrad(fiber_texture, fiber_sampler, s.uv, s.layer, s.dx, s.dy);
}

fn sample_flow(s: Strand) -> vec4<f32> {
    return textureSampleGrad(flow_texture, fiber_sampler, s.uv, s.layer, s.dx, s.dy);
}

// The level of the maps whose texels are as large as a pixel.
fn pixel_level(s: Strand) -> f32 {
    let size = vec2<f32>(textureDimensions(fiber_texture));
    return log2(max(max(length(s.dx * size), length(s.dy * size)), 1e-6));
}

// Two values from 0 to 1 that the fibers of a small lock share. Strips show the same tiles, so
// the group value tells their locks apart.
fn lock_values(s: Strand, lock: f32) -> vec2<f32> {
    return fract(vec2(lock + s.group * 7.0, lock * 3.0 + s.group * 11.0));
}

// The variance of the gray ranks of the fibers in a sample: 0 for a single fiber, 1/12
// for many. `fiber` holds the rank and `4 r (1 - r)`. Both average well over many fibers; a
// function that turns them into other random values does not.
fn rank_variance(fiber: vec2<f32>) -> f32 {
    return max(fiber.x * (1.0 - fiber.x) - 0.25 * fiber.y - 0.0006, 0.0);
}

// The share of gray fibers in a sample, for the share `gray` of the whole hair. The same
// function as `maps::gray_share`.
fn gray_share(fiber: vec2<f32>, gray: f32) -> f32 {
    if gray <= 0.0 || gray >= 1.0 {
        return saturate(gray);
    }
    let range = max(sqrt(12.0 * rank_variance(fiber)), 1.0 / 256.0);
    let middle = (fiber.x * 255.0 + 0.5) / 256.0;
    return saturate((gray - middle) / range + 0.5);
}

// The share of the samples that a strip covers where it is whole, for the `share` of a
// single strand: less than 1 near the edge of the hair, where the strands are finer.
// Alpha to coverage draws a share between two whole samples as a pattern of dots. Round
// it to whole samples: a value that each strand keeps decides which strands round up, so
// that together they cover the share. It is not the value that ends the locks at the edge.
@if(HAIR_MULTISAMPLED)
fn covered_samples(s: Strand, share: f32, lock: f32) -> f32 {
    let finer = share * (1.0 - 0.6 * s.edge * s.edge);
    if finer >= 1.0 {
        return 1.0;
    }
    let samples = f32(constants::HAIR_SAMPLES);
    let keep = select(lock_values(s, lock).x, fract(s.group * 61.7), s.layer == hair.strand_tile);
    let whole = floor(finer * samples + keep);
    // Stay just above the whole number, so that it never rounds down.
    return select(0.0, min((whole + 0.02) / samples, 1.0), whole > 0.0);
}

// The coverage of a strip: the coverage of the atlas, fibers that leave the scalp one by
// one, and fibers that thin out at the sides of the strip and toward the edge of the hair.
// Every pass of the material uses it, so the colour, the depth and the shadow keep one
// outline. `fiber` and `flow` are the samples of the two maps. `light` is the last value of the
// vertex colour: the share of light that reaches the strip through the hair above it.
fn strand_coverage(s: Strand, fiber: vec4<f32>, flow: vec4<f32>, light: f32) -> f32 {
    let alpha = fiber.a;
    let grain = flow.y;
    // Only the outer hair shows its roots and sides. The hair below it stays closed, so
    // that the scalp does not show through.
    let outer = smoothstep(0.59, 1.0, light);
    let dense = 1.0 - s.fine;
    // The fibers leave the scalp some way from the root of their strip, each bunch at its own
    // distance: up to 9 millimeters at the edge of the hair and up to 5 inside, so that no strip
    // begins on a line and a part is irregular.
    var root = 1.0;
    if s.arc < 0.012 {
        let far = mix(0.55, 1.0, smoothstep(0.0, 0.3, s.edge));
        let start = 0.0002 + far * (0.0065 * grain * grain + 0.0025 * flow.w);
        root = mix(1.0, smoothstep(start, start + 0.0012, s.arc), smoothstep(0.41, 0.78, light) * dense);
    }
    // The outer fibers of a dense strip end at different distances from its side.
    let side = min(s.local.x, 1.0 - s.local.x);
    let inset = 0.01 + 0.10 * grain;
    let border = smoothstep(inset, inset + 0.03, side);
    let closed = alpha * (1.0 + 0.6 * dense * (1.0 - outer));
    // Deep in the hair a dense strip is whole up to its tip: many fibers lie there. At the edge of
    // the hair the skin lies beside them, also below a lock that stands up.
    let deep = dense * (1.0 - smoothstep(0.21, 0.52, light)) * (1.0 - smoothstep(0.0, 0.3, s.edge));
    let whole = deep * smoothstep(0.0, 0.03, side) * (1.0 - smoothstep(0.55, 0.8, s.local.y));
    var covered = max(closed * mix(1.0, border, dense * outer), whole);
    // Toward its edge, on the forehead and along the face, the hair thins out: one fiber after
    // the other ends, and small locks end together. Several strips overlap there, so most of
    // the fibers of each one go.
    if s.edge > 0.0 {
        // Where a pixel holds many fibers, the lock decides.
        let single = 1.0 - smoothstep(0.5, 2.5, pixel_level(s));
        let wave = 0.10 * sin(6.2831853 * (s.arc / 0.07 + s.group * 7.0));
        let last = mix(flow.w, grain, 0.35 + 0.35 * single) + wave;
        let limit = 1.25 * pow(s.edge, 0.55) - 0.12;
        covered *= smoothstep(limit - 0.06, limit + 0.02, last);
    }
    return covered * root;
}

// Coverage sharpened around the cutoff to the width of one pixel: 0.5 at the cutoff.
// With several samples it gives soft edges one pixel wide.
fn sharpen(alpha: f32) -> f32 {
    return saturate((alpha - hair.cutoff) / max(fwidth(alpha), 1e-4) + 0.5);
}
