// The bindings of the hair material, and the coverage that every pass of it uses.
// The layout of `HairUniform` matches `render/material.rs`.
import bevy_pbr::render::mesh_view_bindings::view;

struct HairUniform {
    // The linear pigment of the mean fiber; w: the contrast between fibers.
    pigment: vec4<f32>,
    // The linear colour of a gray fiber; w: the share of gray fibers.
    gray: vec4<f32>,
    // Each tile in the texture coordinates of the strips: left, top, width, height.
    tiles: array<vec4<f32>, 8>,
    // Each tile in the coordinates of its layer: left, top, width, height.
    places: array<vec4<f32>, 8>,
    // The fineness of each tile, four to a vector.
    fine: array<vec4<f32>, 2>,
    tile_count: u32,
    view: u32,
    cutoff: f32,
    // The mean linear luminance of the covered fibers of the atlas.
    mean: f32,
    // The tile of the single strands. The color pass draws them; they are too thin for
    // the depth pass and for a shadow map.
    strand_tile: u32,
}

// Each map is an array with one layer for each tile of the atlas.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> hair: HairUniform;
// sRGB pigment, coverage in alpha.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var color_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var fiber_sampler: sampler;
// Linear: roughness, occlusion, gray rank r of the fiber, 4 r (1 - r).
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var surface_texture: texture_2d_array<f32>;
// Linear: fiber direction x and y down the tile, relief normal x and y.
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var flow_texture: texture_2d_array<f32>;

const VIEW_SHADED: u32 = 0u;
const VIEW_COLOR: u32 = 1u;
const VIEW_OPACITY: u32 = 2u;
const VIEW_TANGENT: u32 = 3u;
const VIEW_ROUGHNESS: u32 = 4u;
const VIEW_SHADOW: u32 = 5u;

// The width of a single strand in meters, and the least width of its strip in pixels.
const STRAND_WIDTH: f32 = 0.00025;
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
    return saturate(STRAND_WIDTH * pixels_per_meter(P) / STRAND_PIXELS);
}

// A point of a strip, and where the maps hold it.
struct Strand {
    // The position in the tile: x across it, y from the root to the tip.
    local: vec2<f32>,
    // The distance from the root of the strip in meters.
    arc: f32,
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

// The strand values of a mesh without them: the first tile, away from the root and from
// the edge of the hair.
const NO_STRAND: vec2<f32> = vec2(41.1, 0.0);

// `values` are the strand values of the mesh, packed as in `strips::Strand`.
fn strand_at(uv: vec2<f32>, values: vec2<f32>) -> Strand {
    var s: Strand;
    let group = floor(values.x / 1.25);
    s.arc = values.x - group * 1.25 - 0.1;
    s.group = (group + 0.5) / 64.0;
    s.edge = saturate((fract(values.y) - 0.02) / 0.96);
    s.layer = min(u32(max(values.y, 0.0)), max(hair.tile_count, 1u) - 1u);
    s.fine = hair.fine[s.layer / 4u][s.layer % 4u];
    let tile = hair.tiles[s.layer];
    let place = hair.places[s.layer];
    // The center of a pixel can lie outside a thin strip. Read the strip at its side then,
    // and take the level from the slope of the coordinates before this limit.
    s.local = saturate((uv - tile.xy) / tile.zw);
    s.uv = place.xy + s.local * place.zw;
    let scale = place.zw / tile.zw;
    s.dx = dpdx(uv) * scale;
    s.dy = dpdy(uv) * scale;
    return s;
}

fn sample_color(s: Strand) -> vec4<f32> {
    return textureSampleGrad(color_texture, fiber_sampler, s.uv, s.layer, s.dx, s.dy);
}

fn sample_surface(s: Strand) -> vec4<f32> {
    return textureSampleGrad(surface_texture, fiber_sampler, s.uv, s.layer, s.dx, s.dy);
}

fn sample_flow(s: Strand) -> vec4<f32> {
    return textureSampleGrad(flow_texture, fiber_sampler, s.uv, s.layer, s.dx, s.dy);
}

// The level of the maps whose texels are as large as a pixel.
fn pixel_level(s: Strand) -> f32 {
    let size = vec2<f32>(textureDimensions(surface_texture));
    return log2(max(max(length(s.dx * size), length(s.dy * size)), 1e-6));
}

// Two values from 0 to 1 that neighbouring fibers of a strip share, about 16 texels of
// the first level apart and at least two pixels: the fibers of a small lock lie and shine
// together. The average of the fibers changes slowly, so the values stay smooth at every
// level.
fn sample_lock(s: Strand) -> vec2<f32> {
    let level = max(pixel_level(s) + 1.0, 4.0);
    let mean = textureSampleLevel(surface_texture, fiber_sampler, s.uv, s.layer, level).ba;
    // Strips share the maps. The group value tells their locks apart.
    return abs(fract(mean * 3.0 + vec2(s.group, s.group * 1.7)) * 2.0 - 1.0);
}

// The variance of the gray ranks of the fibers in a sample: 0 for a single fiber, 1/12
// for many. `fiber` holds the last two values of the surface map. Both average well over
// many fibers; a function that turns them into other random values does not.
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
fn covered_samples(s: Strand, share: f32) -> f32 {
    let finer = share * (1.0 - 0.6 * s.edge * s.edge);
    if finer >= 1.0 {
        return 1.0;
    }
    let samples = f32(constants::HAIR_SAMPLES);
    let keep = select(sample_lock(s).x, fract(s.group * 61.7), s.layer == hair.strand_tile);
    let whole = floor(finer * samples + keep);
    // Stay just above the whole number, so that it never rounds down.
    return select(0.0, min((whole + 0.02) / samples, 1.0), whole > 0.0);
}

// The coverage of a strip: the coverage of the atlas, fibers that leave the scalp one by
// one, and fibers that thin out at the sides of the strip and toward the edge of the hair.
// Every pass of the material uses it, so the colour, the depth and the shadow keep one
// outline. `light` is the last value of the vertex colour: the share of light that reaches
// the strip through the hair above it.
fn strand_coverage(alpha: f32, s: Strand, fiber: vec2<f32>, light: f32) -> f32 {
    // Only the outer hair shows its roots and sides. The hair below it stays closed, so
    // that the scalp does not show through.
    let outer = smoothstep(0.7, 1.0, light);
    // The fibers leave the scalp some way from the root of their strip, each lock at its own
    // distance: up to 5 millimeters at the edge of the hair, which stays soft, and up to 2
    // inside, so that a part is an irregular line and not a band.
    var root = 1.0;
    if s.arc < 0.006 {
        let far = mix(0.35, 1.0, smoothstep(0.0, 0.3, s.edge));
        let start = 0.0003 + far * (0.001 * fiber.y + 0.003 * sample_lock(s).x);
        root = mix(1.0, smoothstep(start, start + 0.001 * far, s.arc), smoothstep(0.55, 0.85, light));
    }
    // The outer fibers of a dense strip end at different distances from its side.
    let side = min(s.local.x, 1.0 - s.local.x);
    let inset = 0.02 + 0.13 * fiber.x;
    let edge = smoothstep(inset, inset + 0.03, side);
    let dense = 1.0 - s.fine;
    let closed = alpha * (1.0 + 0.6 * dense * (1.0 - outer));
    // Deep in the hair a dense strip is whole up to its tip: many fibers lie there.
    let deep = dense * (1.0 - smoothstep(0.35, 0.65, light));
    let whole = deep * smoothstep(0.0, 0.03, side) * (1.0 - smoothstep(0.55, 0.8, s.local.y));
    // Toward its edge, on the forehead and along the face, the hair thins out: one small
    // lock after another ends, and some fibers of each lock go further. The strands run
    // along the edge, so each lock also tapers off and comes back along its length, as
    // short hairs do. Several strips overlap there and fill the gaps of each other, so
    // most locks end early.
    var covered = max(closed * mix(1.0, edge, dense * outer), whole);
    if s.edge > 0.0 {
        let lock = sample_lock(s);
        let turn = s.arc / 0.07 + s.group * 7.0 + lock.x * 1.5;
        // Where a pixel cannot show single fibers, each lock is one closed strand.
        let coarse = smoothstep(1.0, 2.5, pixel_level(s));
        let last = mix(lock.y, fiber.x, 0.3 * (1.0 - coarse)) + 0.25 * sin(6.2831853 * turn);
        // The last step leaves no lock alone on the skin.
        let border = 1.45 * pow(s.edge, 0.45) - 0.25 + 0.4 * smoothstep(0.5, 0.85, s.edge);
        covered = mix(covered, 1.0, coarse * dense * smoothstep(0.0, 0.3, s.edge))
            * smoothstep(border - 0.08, border, last);
    }
    return covered * root;
}

// Coverage sharpened around the cutoff to the width of one pixel: 0.5 at the cutoff.
// With several samples it gives soft edges one pixel wide.
fn sharpen(alpha: f32) -> f32 {
    return saturate((alpha - hair.cutoff) / max(fwidth(alpha), 1e-4) + 0.5);
}
