// The color pass of the skin, the teeth and the tongue.
//
// Light that enters the skin travels through it before it comes out: red light about a
// millimeter, green and blue light much less. So red light turns around a curved surface, into
// the edge of a shadow and through an ear. The oil on the skin reflects twice: a tight
// highlight over a wide soft one. The lights, their shadows, the ambient light, exposure, fog
// and tone mapping are those of the Bevy view.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_bindings::mesh,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    clustered_forward as clustering,
    pbr_ambient,
    pbr_bindings,
    pbr_fragment::pbr_input_from_vertex_output,
    pbr_functions,
    pbr_lighting as lighting,
    pbr_types,
    shadows,
    utils,
    view_transformations as transforms,
};
import bevy_human::shading::normal::direction_of;
import bevy_human::shading::skin_shadow::{
    spot_place, directional_place, visible, way_through, point_visible,
};

@if(BINDLESS)
import bevy_pbr::render::pbr_bindings::material_indices;
@if(BINDLESS)
import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_2d};
@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;
@if(ENVIRONMENT_MAP)
import bevy_pbr::light_probe::environment_map;
@if(IRRADIANCE_VOLUME)
import bevy_pbr::light_probe::irradiance_volume;

const PI: f32 = 3.14159265359;

// The part of an island of the skin image that shows the image of the folds: the box of the
// island, and how a texture coordinate on it gives a place on that image.
struct FaceWindow {
    low: vec2<f32>,
    high: vec2<f32>,
    scale: vec2<f32>,
    offset: vec2<f32>,
}

// The layout matches `SkinUniform` in `skin.rs`.
struct SkinValues {
    // The way of red, green and blue light in the tissue, in meters. w: the least curvature
    // that the light turns around, in 1/m.
    scatter: vec4<f32>,
    // The roughness of the tight and of the wide highlight as factors of the map, the share of
    // the wide one, and the strength of the light that comes through.
    gloss: vec4<f32>,
    // The mean free path of red, green and blue light on its way through a thin part, in
    // meters. w: the depth of the pores.
    through: vec4<f32>,
    // The depth of the fine lines, how dark the bottom of a pore is, 1 with a tissue image, and
    // the depth of the folds of an expression.
    fine: vec4<f32>,
    // How strongly the mouth shades the teeth and the tongue. 0 for skin.
    shelter: vec4<f32>,
    // The head, which lies on its side, and the lids of the right and of the left eye.
    face: array<FaceWindow, 3>,
    // The left top and the right bottom corner of the lips on the skin image.
    lips: vec4<f32>,
}

// With bindless materials, the slot of the instance selects a row of the index table, and
// the row gives the place of each resource in its array.
@if(BINDLESS) {
struct SkinIndices {
    values: u32,         // 50
    pores: u32,          // 51
    relief_sampler: u32, // 52
    furrows: u32,        // 53
    tissue: u32,         // 54
    tissue_sampler: u32, // 55
    folds: u32,          // 56
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> skin_indices: array<SkinIndices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> skin_values: array<SkinValues>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> skin_values: SkinValues;
@group(constants::MATERIAL_BIND_GROUP) @binding(51) var pores_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(52) var relief_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(53) var furrows_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(54) var tissue_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(55) var tissue_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(56) var folds_texture: texture_2d<f32>;
}

fn values_of(in: VertexOutput) -> SkinValues {
@if(BINDLESS) {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    return skin_values[skin_indices[slot].values];
}
@else {
    return skin_values;
}
}

// The maps of the skin at one point.
struct Maps {
    flags: u32,
    alpha_cutoff: f32,
    color: vec4<f32>,
    emissive: vec4<f32>,
    // Occlusion, roughness, the depth of the pores and of the fine lines, from 0 to 1.
    surface: vec4<f32>,
    // The wet film, its roughness, the thickness and the share of light that comes through.
    tissue: vec4<f32>,
    roughness: f32,
    reflectance: f32,
}

fn maps_at(in: VertexOutput, values: SkinValues) -> Maps {
    var maps: Maps;
    let bias = view_bindings::view.mip_bias;
@if(BINDLESS) {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    let own = material_indices[slot];
    let material = pbr_bindings::material_array[own.material];
    maps.color = textureSampleBias(bindless_textures_2d[own.base_color_texture],
        bindless_samplers_filtering[own.base_color_sampler], in.uv, bias);
    maps.surface = textureSampleBias(bindless_textures_2d[own.occlusion_texture],
        bindless_samplers_filtering[own.occlusion_sampler], in.uv, bias);
    let skin = skin_indices[slot];
    maps.tissue = textureSampleBias(bindless_textures_2d[skin.tissue],
        bindless_samplers_filtering[skin.tissue_sampler], in.uv, bias);
}
@else {
    let material = pbr_bindings::material;
    maps.color = textureSampleBias(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, in.uv, bias);
    maps.surface = textureSampleBias(pbr_bindings::occlusion_texture, pbr_bindings::occlusion_sampler, in.uv, bias);
    maps.tissue = textureSampleBias(tissue_texture, tissue_sampler, in.uv, bias);
}
    maps.flags = material.flags;
    maps.alpha_cutoff = material.alpha_cutoff;
    maps.color = select(vec4(1.0), maps.color,
        (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u) * material.base_color;
    maps.surface = select(vec4(1.0, 1.0, 0.0, 0.0), maps.surface,
        (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_OCCLUSION_TEXTURE_BIT) != 0u);
    maps.tissue = select(vec4(0.0, 1.0, 1.0, 0.0), maps.tissue, values.fine.z > 0.5);
    // A recipe can give the whole skin one roughness. The other channels stay.
    maps.roughness = material.perceptual_roughness * select(1.0, maps.surface.g,
        (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_METALLIC_ROUGHNESS_TEXTURE_BIT) != 0u);
    maps.reflectance = material.reflectance.g;
    maps.emissive = material.emissive;
    return maps;
}

// The painted relief at a level of its image, as a direction: x to the right, y up.
@if(STANDARD_MATERIAL_NORMAL_MAP)
fn relief(in: VertexOutput, flags: u32, level: f32) -> vec3<f32> {
@if(BINDLESS) {
    let own = material_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    let texel = textureSampleLevel(bindless_textures_2d[own.normal_map_texture],
        bindless_samplers_filtering[own.normal_map_sampler], in.uv, level);
}
@else {
    let texel = textureSampleLevel(pbr_bindings::normal_map_texture, pbr_bindings::normal_map_sampler, in.uv, level);
}
    return direction_of(texel, flags);
}

@if(STANDARD_MATERIAL_NORMAL_MAP)
fn relief_size(in: VertexOutput) -> vec2<f32> {
@if(BINDLESS) {
    let own = material_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    return vec2<f32>(textureDimensions(bindless_textures_2d[own.normal_map_texture]));
}
@else {
    return vec2<f32>(textureDimensions(pbr_bindings::normal_map_texture));
}
}

fn tile(in: VertexOutput, furrows: bool, uv: vec2<f32>, du: vec2<f32>, dv: vec2<f32>) -> vec4<f32> {
@if(BINDLESS) {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    let own = skin_indices[slot];
    return textureSampleGrad(bindless_textures_2d[select(own.pores, own.furrows, furrows)],
        bindless_samplers_filtering[own.relief_sampler], uv, du, dv);
}
@else {
    if furrows {
        return textureSampleGrad(furrows_texture, relief_sampler, uv, du, dv);
    }
    return textureSampleGrad(pores_texture, relief_sampler, uv, du, dv);
}
}

// The fine relief of the skin at one point.
struct Fine {
    // The slopes along the texture, x to the right and y up.
    slope: vec2<f32>,
    // The mean square of the slopes that are too small for this pixel.
    lost: f32,
    // How deep the point lies in a pore or a line, from 0 to 1.
    pit: f32,
}

// Lay the tiles over the skin at one scale in millimeters. `repeats` is the power of two that
// gives this scale. The tile shows at the two nearest whole powers, so its scale stays the same
// where the texture stretches, and the two together do not repeat visibly.
fn fine_relief(in: VertexOutput, repeats: f32, depth: vec2<f32>, du: vec2<f32>, dv: vec2<f32>) -> Fine {
    if depth.x + depth.y < 0.004 {
        return Fine(vec2(0.0), 0.0, 0.0);
    }
    let first = floor(repeats);
    let share = repeats - first;
    let parts = vec2(1.0 - share, share) * inverseSqrt((1.0 - share) * (1.0 - share) + share * share);
    let a = tiles(in, first, depth * parts.x, du, dv);
    let b = tiles(in, first + 1.0, depth * parts.y, du, dv);
    return Fine(a.slope + b.slope, a.lost + b.lost, saturate(a.pit + b.pit));
}

// The pores and the fine lines at one whole power. Every other power is turned by a right angle.
fn tiles(in: VertexOutput, level: f32, depth: vec2<f32>, du: vec2<f32>, dv: vec2<f32>) -> Fine {
    let size = exp2(level);
    let turned = (i32(level) & 1) != 0;
    let at = in.uv * size + fract(level * 0.37);
    let uv = select(at, vec2(-at.y, at.x), turned);
    let dx = select(du, vec2(-du.y, du.x), turned) * size;
    let dy = select(dv, vec2(-dv.y, dv.x), turned) * size;
    let pores = tile(in, false, uv, dx, dy);
    let lines = tile(in, true, uv, dx, dy);
    let slope = slope_of_tile(pores) * depth.x + slope_of_tile(lines) * depth.y;
    let steep = vec2(pores.a, lines.a) * depth;
    let pit = saturate((0.62 - vec2(pores.b, lines.b)) * 2.4);
    return Fine(select(slope, vec2(-slope.y, slope.x), turned), 0.25 * dot(steep, steep), dot(pit, depth));
}

fn slope_of_tile(texel: vec4<f32>) -> vec2<f32> {
    let xy = texel.rg * 2.0 - 1.0;
    return xy * inverseSqrt(max(1.0 - dot(xy, xy), 0.05));
}

// The folds of an expression at one point.
struct Folds {
    slope: vec2<f32>,
    lost: f32,
    // How deep the point lies in a line, and how strongly the skin folds here, from 0 to 1.
    pit: f32,
    strength: f32,
}

// The tag of the mesh says how strongly a face folds: over the right and the left brow, and
// beside the right and the left eye, in six bits each. The last eight bits are the opening of the lips.
fn folds_at(in: VertexOutput, values: SkinValues, du: vec2<f32>, dv: vec2<f32>) -> Folds {
    var folds = Folds(vec2(0.0), 0.0, 0.0, 0.0);
    let tag = mesh[in.instance_index].tag;
    if (tag & 0xffffffu) == 0u || values.fine.w == 0.0 {
        return folds;
    }
    let parts = vec4<f32>((vec4(tag) >> vec4(0u, 6u, 12u, 18u)) & vec4(63u)) / 63.0;
    for (var i = 0; i < 3; i++) {
        let window = values.face[i];
        if any(in.uv < window.low) || any(in.uv > window.high) {
            continue;
        }
        let turned = i == 0;
        let at = select(in.uv, in.uv.yx, turned) * window.scale + window.offset;
        if any(at < vec2(0.0)) || any(at > vec2(1.0)) {
            break;
        }
        // The brows lie in the middle of the image, between the lines of the forehead and those
        // of the eyes.
        let left = smoothstep(0.46, 0.54, at.x);
        let under = smoothstep(0.49, 0.55, at.y);
        folds.strength = mix(mix(parts.x, parts.y, left), mix(parts.z, parts.w, left), under);
        if folds.strength == 0.0 {
            break;
        }
        let dx = select(du, du.yx, turned) * window.scale;
        let dy = select(dv, dv.yx, turned) * window.scale;
        let t = fold(in, at, dx, dy);
        let slope = slope_of_tile(t);
        let k = folds.strength * values.fine.w;
        folds.slope = select(slope, vec2(-slope.y, slope.x), turned) * k;
        folds.lost = 0.25 * t.a * t.a * k * k;
        folds.pit = (1.0 - t.b) * min(k, 1.0);
        break;
    }
    return folds;
}

fn fold(in: VertexOutput, at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
@if(BINDLESS) {
    let own = skin_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    return textureSampleGrad(bindless_textures_2d[own.folds],
        bindless_samplers_filtering[own.relief_sampler], at, dx, dy);
}
@else {
    return textureSampleGrad(folds_texture, relief_sampler, at, dx, dy);
}
}

// The paint has the shade of closed lips along the line where they meet. Light falls there when they
// part, and the shade of the open mouth is on the teeth.
fn part_lips(in: VertexOutput, values: SkinValues, closed: Maps) -> Maps {
    var maps = closed;
    let parted = f32(mesh[in.instance_index].tag >> 24u) / 255.0;
    if parted > 0.0 && all(in.uv > values.lips.xy) && all(in.uv < values.lips.zw) {
        let shade = parted * (1.0 - smoothstep(0.25, 0.8, maps.surface.r));
        maps.surface.r = mix(maps.surface.r, 0.85, shade);
        maps.color = vec4(maps.color.rgb * (1.0 + 1.1 * shade), maps.color.a);
    }
    return maps;
}

// The light that finds its way to a point in the mouth. The map has the depth of the mouth. The upper lip
// keeps the light from above off the teeth below its edge: the most right under it, and hardly any at the
// lower third of a crown. The shade has the warm color of the flesh around it.
fn in_mouth(in: VertexOutput, values: SkinValues, painted: f32) -> vec3<f32> {
    let tag = mesh[in.instance_index].tag;
    var light = painted;
    if tag > 0u {
        // The picture of the teeth has the upper arch in its top half, each crown from the neck to the
        // edge, and the gum at its left. The tag says how much of the crowns the lip covers.
        let row = in.uv.y * 2.0;
        let below = fract(row) - f32(min(tag, 255u) - 1u) / 254.0;
        if row >= 1.0 {
            light *= mix(0.35, 0.72, fract(row));
        } else if in.uv.x < 0.125 {
            light *= 0.40;
        } else {
            light *= mix(0.36, 0.94, smoothstep(-0.08, 0.50, below));
        }
    }
    light = pow(saturate(light), values.shelter.x);
    return light * mix(vec3(1.10, 0.92, 0.80), vec3(1.0), light);
}

// The skin at one point.
struct Skin {
    P: vec3<f32>,
    V: vec3<f32>,
    // The normal of the mesh, the normal with all relief, and the one that red light sees.
    G: vec3<f32>,
    N: vec3<f32>,
    soft: vec3<f32>,
    albedo: vec3<f32>,
    // The reflectance at a right angle, and the widths of the two highlights.
    f0: f32,
    tight: f32,
    wide: f32,
    // The share of the wide highlight, and its color.
    wide_share: f32,
    wide_color: vec3<f32>,
    // The wet film over the skin, and its width.
    coat: f32,
    coat_tight: f32,
    n_dot_v: f32,
    // The share of the relief that the viewer sees at this slope.
    shown: f32,
    // How open the folds of the maps are, from 0 to 1.
    open: f32,
    // The share of the light that finds its way into the mouth, and 1 on the skin.
    sheltered: vec3<f32>,
    // How far the light turns around the surface, in radians, for each channel.
    angle: vec3<f32>,
    // The way of the light in the tissue for each channel, in meters.
    width: vec3<f32>,
    // The share of light that a thin part lets through, and its thickness in meters.
    thin: f32,
    thickness: f32,
    free_path: vec3<f32>,
}

struct Lit {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
}

// The mean of the clamped cosine under a spherical Gaussian of the width `angle`, in radians:
// the light at a point of a sphere after it has spread in the skin. The fit of Hill for the
// irradiance of a spherical Gaussian. It stays within 3 percent of the diffusion of the measured
// skin profile over a sphere, for a radius from 4 mm up.
fn around(cosine: vec3<f32>, angle: vec3<f32>) -> vec3<f32> {
    let inverse = max(angle * angle, vec3(1e-5));
    let e = exp(-1.0 / inverse);
    let e2 = e * e;
    let scale = 1.0 + 2.0 * e2 - inverse;
    let bias = (e - e2) * inverse - e2;
    let x = sqrt(max(1.0 - scale, vec3(1e-6)));
    let x0 = 0.36 * cosine;
    let x1 = x / 1.44;
    let n = x0 + x1;
    let y = select(saturate(cosine), n * n / x, abs(x0) <= x1);
    return max(scale * y + bias, vec3(0.0));
}

// The reflection of one round lamp in one highlight, without the Fresnel term. `reach` goes to
// the middle of the lamp. The lamp shows as its point that is the nearest to the reflected ray.
struct Highlight {
    value: f32,
    fresnel: f32,
}

fn highlight(N: vec3<f32>, V: vec3<f32>, n_dot_v: f32, alpha: f32, reach: vec3<f32>, radius: f32) -> Highlight {
    let R = reflect(-V, N);
    let ray = max(dot(reach, R), 1e-4) * R - reach;
    let nearest = reach + ray * saturate(radius * inverseSqrt(max(dot(ray, ray), 1e-10)));
    let L = normalize(nearest);
    let spread = saturate(alpha + radius / (2.0 * length(reach)));
    let a = mix(alpha, spread, lighting::specular_fix_remap(alpha));
    let energy = alpha / spread;
    let H = normalize(L + V);
    let n_dot_l = saturate(dot(N, L));
    let value = lighting::D_GGX(a, saturate(dot(N, H)))
        * lighting::V_SmithGGXCorrelated(a, n_dot_v, max(n_dot_l, 1e-4)) * energy * energy * n_dot_l;
    return Highlight(value, pow(1.0 - saturate(dot(L, H)), 5.0));
}

// How much the skin faces the light, for each channel. Red light crosses more skin than blue
// light does, so it sees less of the relief. A pore is not much wider than the way of green and
// blue light either: with the full relief its lit side would look green.
fn facing(s: Skin, L: vec3<f32>) -> vec3<f32> {
    return vec3(
        dot(normalize(mix(s.soft, s.N, 0.14)), L),
        dot(normalize(mix(s.soft, s.N, 0.36)), L),
        dot(normalize(mix(s.soft, s.N, 0.46)), L),
    );
}

// The part of a slope of the relief that one can see from the direction `w`. At a flat angle, the
// slopes that turn to the viewer stand behind those before them: without this, the edge of a
// pore or of a wrinkle would flash at the outline of a face (Schuessler et al. 2017).
fn shown_from(G: vec3<f32>, N: vec3<f32>, w: vec3<f32>) -> f32 {
    return saturate(max(dot(G, w), 0.03) * dot(G, N) / max(dot(N, w), 1e-3));
}

// The part of a lamp that reaches the bottom of a fold. The painted occlusion gives the opening
// of the fold: light at a flat angle does not go in, and red light comes through its walls.
fn into_fold(s: Skin, L: vec3<f32>) -> vec3<f32> {
    let free = saturate(max(dot(s.G, L), 0.0) + 2.0 * s.open * s.open - 1.0);
    return mix(vec3(0.42, 0.16, 0.10), vec3(1.0), free) * s.sheltered;
}

// The light that the skin sends to the viewer from one lamp of one unit. `reach` goes to the lamp.
fn respond(s: Skin, reach: vec3<f32>, radius: f32, unshadowed: vec3<f32>) -> Lit {
    let distance = length(reach);
    let L = reach / distance;
    let seen = unshadowed * into_fold(s, L);
    let cosine = facing(s, L);
    let lamp = 0.5 * radius / distance;
    let light = around(cosine, sqrt(s.angle * s.angle + lamp * lamp));
    var lit: Lit;
    lit.diffuse = s.albedo * light * seen * (1.0 / PI);
    lit.specular = vec3(0.0);
    // The highlight does not enter the skin: it has the sharpest shadow.
    let free = seen.b * s.shown * shown_from(s.G, s.N, L);
    if free > 0.0 && dot(s.G, L) > -0.1 {
        let a = highlight(s.N, s.V, s.n_dot_v, s.tight, reach, radius);
        let b = highlight(s.N, s.V, s.n_dot_v, s.wide, reach, radius);
        let fresnel = s.f0 + (1.0 - s.f0) * a.fresnel;
        var oil = mix(vec3(a.value), b.value * s.wide_color, s.wide_share) * fresnel;
        if s.coat > 0.004 {
            let film = normalize(mix(s.G, s.N, 0.35));
            let c = highlight(film, s.V, max(dot(film, s.V), 1e-4), s.coat_tight, reach, radius);
            let share = (0.04 + 0.96 * c.fresnel) * s.coat;
            lit.diffuse *= 1.0 - share;
            oil = oil * (1.0 - share) * (1.0 - share) + c.value * share;
        }
        lit.specular = oil * free;
    }
    return lit;
}

// The light of a lamp behind a thin part. `way` is its way through the tissue, in meters.
fn through(s: Skin, L: vec3<f32>, way: f32) -> vec3<f32> {
    let behind = saturate((0.35 - dot(s.soft, L)) / 1.35);
    return s.albedo * exp(-way / s.free_path) * behind * s.thin * s.sheltered * (1.0 / PI);
}

fn occluded(open: f32, albedo: vec3<f32>) -> vec3<f32> {
    // Light that bounces in a fold takes the color of the skin (Jimenez et al. 2016).
    let a = 2.0404 * albedo - 0.3324;
    let b = -4.7951 * albedo + 0.6417;
    let c = 2.7552 * albedo + 0.6903;
    return max(vec3(open), ((open * a + b) * open + c) * open);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let values = values_of(in);
@if(VISIBILITY_RANGE_DITHER)
    pbr_functions::visibility_range_dither(in.position, in.visibility_range_dither);
    let maps = part_lips(in, values, maps_at(in, values));
    let double_sided = (maps.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    var pbr = pbr_input_from_vertex_output(in, is_front, double_sided);
    pbr.material.flags = maps.flags;
    let color = pbr_functions::alpha_discard(maps.flags, maps.alpha_cutoff, maps.color);

    var s: Skin;
    s.P = in.world_position.xyz;
    s.V = pbr.V;
    s.G = normalize(pbr.world_normal);
    s.N = s.G;
    s.soft = s.G;
    // The paint has the color of skin in an even light. Light that turns around in the tissue and
    // between the parts of a face meets the pigment more than once, which adds to that color, so
    // the tissue itself has less of it.
    s.albedo = mix(vec3(dot(color.rgb, vec3(0.2126, 0.7152, 0.0722))), color.rgb, 0.85);
    s.width = values.scatter.xyz;
    let step_x = dpdx(s.P);
    let step_y = dpdy(s.P);
    var lost = 0.0;
    var pit = 0.0;
    var fold_open = 1.0;
    // The size of a pixel on the surface.
    let footprint = max(length(step_x), length(step_y));
@if(VERTEX_UVS_A && VERTEX_TANGENTS && STANDARD_MATERIAL_NORMAL_MAP) {
    let size = relief_size(in);
    let du = dpdx(in.uv);
    let dv = dpdy(in.uv);
    let own = 0.5 * log2(max(max(dot(du * size, du * size), dot(dv * size, dv * size)), 1e-9));
    // The relief that red light sees is blurred over its way in the skin.
    let texels = sqrt(abs(du.x * dv.y - du.y * dv.x) * size.x * size.y / max(length(cross(step_x, step_y)), 1e-12));
    let blur = max(log2(max(3.0 * s.width.r * texels, 1e-3)), own);
    var sharp = relief(in, maps.flags, own + view_bindings::view.mip_bias);
    var soft = relief(in, maps.flags, blur);
    let folds = folds_at(in, values, du, dv);
    // An expression makes the folds that a face has deeper, and adds lines of its own.
    sharp = vec3(sharp.xy * (1.0 + 0.7 * folds.strength) + folds.slope * sharp.z, sharp.z);
    soft = vec3(soft.xy + 0.3 * folds.slope * soft.z, soft.z);
    lost = folds.lost;
    fold_open = 1.0 - 0.5 * folds.pit;
    s.albedo *= mix(vec3(1.0), vec3(0.80, 0.63, 0.58), folds.pit);
@if(VERTEX_UVS_B) {
    let fine = fine_relief(in, in.uv_b.y, maps.surface.ba * vec2(values.through.w, values.fine.x), du, dv);
    // The slopes of the two add up.
    sharp = vec3(sharp.xy + fine.slope * sharp.z, sharp.z);
    lost += fine.lost;
    // Less light comes out of the bottom of a pore, and the blood shows more.
    pit = fine.pit * values.fine.y;
    s.albedo *= mix(vec3(1.0), vec3(0.74, 0.58, 0.52), pit);
}
    let frame = pbr_functions::calculate_tbn_mikktspace(pbr.world_normal, in.world_tangent);
    s.N = normalize(frame * sharp);
    s.soft = normalize(frame * soft);
}
    pbr.N = s.N;

    // How strongly the surface bends, in 1/m.
@if(VERTEX_UVS_B)
    let bend = abs(in.uv_b.x);
@if(!VERTEX_UVS_B)
    let bend = 0.0;
    s.angle = min(s.width * sqrt(bend * bend + values.scatter.w * values.scatter.w), vec3(0.9));

    // A highlight widens where the normal changes inside a pixel, in place of a flicker
    // (Tokuyoshi and Kaplanyan 2019).
    let nx = dpdx(s.N);
    let ny = dpdy(s.N);
    let rough = min(0.5 * (dot(nx, nx) + dot(ny, ny)) + lost, 0.25);
    let base = clamp(maps.roughness, 0.05, 1.0);
    let tight = min(base * values.gloss.x, 1.0);
    let wide = min(base * values.gloss.y, 1.0);
    s.tight = sqrt(saturate(tight * tight * tight * tight + rough));
    s.wide = sqrt(saturate(wide * wide * wide * wide + rough));
    // The light of the wide highlight has turned around in the top layer of the skin, so it has
    // some of the color of the skin. In white it would lie on dark skin like dust.
    s.wide_share = values.gloss.z;
    s.wide_color = sqrt(color.rgb / max(max(color.r, max(color.g, color.b)), 1e-3));
    s.coat = maps.tissue.r;
    let film = max(maps.tissue.g, 0.089);
    s.coat_tight = sqrt(saturate(film * film * film * film + rough));
    s.n_dot_v = max(dot(s.N, s.V), 1e-4);
    s.shown = shown_from(s.G, s.N, s.V);
    s.open = maps.surface.r * fold_open;
    s.sheltered = vec3(1.0);
    let teeth = values.shelter.x > 0.0;
    if teeth {
        s.sheltered = in_mouth(in, values, s.open);
        s.open = 1.0;
        // Light goes around in a crown, so its sides are nearly as bright as its middle.
        s.soft = normalize(mix(s.G, s.V, 0.4));
    }
    s.f0 = 0.16 * maps.reflectance * maps.reflectance * (1.0 - 0.75 * pit);
    s.thin = saturate(maps.tissue.a * values.gloss.w);
    // The full thickness of the map is 5 cm.
    s.thickness = maps.tissue.b * 0.05;
    s.free_path = values.through.xyz;

    let receives = (pbr.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z
    ), in.world_position);
    // Farther away the blur of the shadow in the skin is smaller than a pixel.
    let near = footprint < 0.0015;

    var diffuse = vec3(0.0);
    var specular = vec3(0.0);
    let cluster = clustering::view_fragment_cluster_index(in.position.xy, view_z, pbr.is_orthographic);
    var ranges = clustering::unpack_clusterable_object_index_ranges(cluster);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_rect_light_index_offset; i++) {
        let id = clustering::get_clusterable_object_id(i);
        let light = &view_bindings::clustered_lights.data[id];
        let reach = (*light).position_radius.xyz - s.P;
        let distance_squared = dot(reach, reach);
        let distance = sqrt(distance_squared);
        let L = reach / distance;
        let radius = (*light).position_radius.w;
        var energy = lighting::getDistanceAttenuation(distance_squared, (*light).color_inverse_square_range.w);
        let spot = i >= ranges.first_spot_light_index_offset;
        if spot {
            var axis = vec3((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
            axis.y = sqrt(max(0.0, 1.0 - axis.x * axis.x - axis.z * axis.z));
            if ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
                axis.y = -axis.y;
            }
            let cone = saturate(dot(-axis, L) * (*light).light_custom_data.z + (*light).light_custom_data.w);
            energy *= cone * cone;
        }
        if energy <= 0.0 {
            continue;
        }
        let shadowed = receives && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u;
        // The light turns around the edge of the lit side a little; past that, nothing arrives.
        let edge = -2.6 * max(s.angle.r, 0.5 * radius / distance);
        let faces = dot(s.G, L) > edge || dot(s.soft, L) > edge;
        var seen = vec3(1.0);
        if shadowed && faces {
            let lamp = radius / distance;
            if spot && near {
                seen = visible(spot_place(id, s.P, s.G, 1.0), lamp, s.width, in.position.xy);
            } else if spot {
                seen = vec3(shadows::fetch_spot_shadow(id, in.world_position, s.G, (*light).shadow_map_near_z, in.position.xy));
            } else if near {
                seen = point_visible(id, s.P, s.G, lamp, s.width, in.position.xy);
            } else {
                seen = vec3(shadows::fetch_point_shadow(id, in.world_position, s.G, in.position.xy));
            }
        }
@if(CONTACT_SHADOWS && DEPTH_PREPASS) {
        if receives && faces && seen.r > 0.0 && view_bindings::contact_shadows_settings.linear_steps > 0u
            && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_CONTACT_SHADOWS_ENABLED_BIT) != 0u {
            // Two crowns that touch each other have no black line between them.
            seen *= mix(contact(s, in.position.xy, L), vec3(1.0), select(0.0, 0.7, teeth));
        }
}
        let E = (*light).color_inverse_square_range.rgb * energy;
        if faces && seen.r > 0.0 {
            let lit = respond(s, reach, radius, seen);
            diffuse += E * lit.diffuse;
            specular += E * lit.specular;
        }
        if s.thin > 0.05 && dot(s.soft, L) < 0.35 {
            var way = s.thickness;
            if shadowed && spot {
                way = way_through(spot_place(id, s.P - s.G * 0.0015, s.G, 0.0), in.position.xy);
            }
            diffuse += E * through(s, L, way);
        }
    }
    let count = view_bindings::lights.n_directional_lights;
    for (var i = 0u; i < count; i++) {
        let light = &view_bindings::lights.directional_lights[i];
        let L = (*light).direction_to_light;
        let shadowed = receives && ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u;
        let index = shadows::get_cascade_index(i, view_z);
        let mapped = shadowed && index < (*light).num_cascades;
        // Between two cascades, take the mean that Bevy takes.
        let inner = mapped && near
            && -view_z < (*light).cascades[index].far_bound * (1.0 - (*light).cascades_overlap_proportion);
        let faces = dot(s.G, L) > -2.6 * s.angle.r || dot(s.soft, L) > -2.6 * s.angle.r;
        var seen = vec3(1.0);
        if mapped && faces {
            if inner {
                let at = directional_place(i, index, s.P, s.G, 1.0);
                if at.inside {
                    // The disc of the sun covers half a degree.
                    seen = visible(at.place, 0.0047, s.width, in.position.xy);
                }
            } else {
                seen = vec3(shadows::fetch_directional_shadow(i, in.world_position, s.G, view_z, in.position.xy));
            }
            seen *= pbr.directional_shadow_factor;
        }
@if(CONTACT_SHADOWS && DEPTH_PREPASS) {
        if receives && faces && seen.r > 0.0 && view_bindings::contact_shadows_settings.linear_steps > 0u
            && ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_CONTACT_SHADOWS_ENABLED_BIT) != 0u {
            seen *= mix(contact(s, in.position.xy, L), vec3(1.0), select(0.0, 0.7, teeth));
        }
}
        let E = (*light).color.rgb;
        if faces && seen.r > 0.0 {
            let lit = respond(s, L * 100.0, 0.47, seen);
            diffuse += E * lit.diffuse;
            specular += E * lit.specular;
        }
        if s.thin > 0.05 && dot(s.soft, L) < 0.35 {
            var way = s.thickness;
            if inner {
                let at = directional_place(i, index, s.P - s.G * 0.0015, s.G, 0.0);
                if at.inside {
                    way = way_through(at.place, in.position.xy);
                }
            }
            diffuse += E * through(s, L, way);
        }
    }
@if(AREA_LIGHT_LUTS) {
@if(AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3)
    let first_rect = ranges.first_rect_light_index_offset;
@if(AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3)
    let last_rect = ranges.first_reflection_probe_index_offset;
@if(!AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3)
    let first_rect = 0u;
@if(!AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3)
    let last_rect = view_bindings::lights.n_rect_lights;
    for (var i = first_rect; i < last_rect; i++) {
@if(AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3)
        var light = lighting::unpack_clustered_rect_light(clustering::get_clusterable_object_id(i));
@if(!AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3)
        var light = view_bindings::lights.rect_lights[i];
        let lit = panel(s, light);
        diffuse += lit.diffuse;
        specular += lit.specular;
    }
}

    // The light of the surroundings: less in the folds that the map has and in those that the
    // camera sees.
    var open = s.open;
    var mirror_seen = 1.0;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    let measured = textureLoad(screen_space_ambient_occlusion_texture,
        vec2<i32>(in.position.xy - view_bindings::view.viewport.xy), 0i).r;
    let seen = select(measured, mix(measured, 1.0, 0.6), teeth);
    open = min(open, seen);
    // Lagarde and Rousiers 2014, for the wide highlight.
    mirror_seen = saturate(pow(s.n_dot_v + seen, exp2(-16.0 * s.wide - 1.0)) - 1.0 + seen);
}
    // In the shade a face lights itself a little: some of the light comes from the cheek, the neck
    // and the shoulder and has the color of the skin. With more of it, the shade looks orange.
    let bounced = s.albedo * mix(vec3(1.0), s.wide_color, 0.20);
    let ambient_open = occluded(open, s.albedo) * s.sheltered;
    // A reflected ray that goes into the surface finds no light.
    let R = reflect(-s.V, s.N);
    let horizon = saturate(1.0 + 1.1 * dot(R, s.G));
    var mirror_open = mirror_seen * open * horizon * horizon * s.shown * s.sheltered.g;
@if(DEPTH_PREPASS) {
    if s.n_dot_v < 0.5 {
        mirror_open *= mix(1.0, passed(s, in.position.xy, R), smoothstep(0.5, 0.3, s.n_dot_v));
    }
}
    let rough_wide = sqrt(s.wide);
    let rough_tight = sqrt(s.tight);
    let ab_tight = lighting::F_AB(rough_tight, s.n_dot_v);
    let ab_wide = lighting::F_AB(rough_wide, s.n_dot_v);
    let mirror_tight = (s.f0 * ab_tight.x + ab_tight.y) * (1.0 - s.wide_share);
    let mirror_wide = (s.f0 * ab_wide.x + ab_wide.y) * s.wide_share * s.wide_color;
    let film_normal = normalize(mix(s.G, s.N, 0.35));
    let film_share = s.coat * (0.04 + 0.96 * pow(1.0 - max(dot(film_normal, s.V), 1e-4), 5.0));

    var indirect = vec3(0.0);
    var mirrored = vec3(0.0);
    var found = false;
@if(IRRADIANCE_VOLUME) {
    indirect += irradiance_volume::irradiance_volume_light(s.P, s.soft, &ranges) * bounced * ambient_open;
    found = true;
}
@if(ENVIRONMENT_MAP) {
    // The irradiance with the soft normal, the two highlights at the levels of their roughness.
    let first = environment_map::compute_radiances(
        lighting::LayerLightingInput(s.soft, R, s.n_dot_v, rough_wide, s.wide), &ranges, s.P, found);
    let second = environment_map::compute_radiances(
        lighting::LayerLightingInput(s.N, R, s.n_dot_v, rough_tight, s.tight), &ranges, s.P, true);
    indirect += first.irradiance * bounced * ambient_open * (1.0 - mirror_tight - mirror_wide);
    mirrored += first.radiance * mirror_wide + second.radiance * mirror_tight;
    if s.coat > 0.004 {
        let wet = environment_map::compute_radiances(
            lighting::LayerLightingInput(film_normal, reflect(-s.V, film_normal), max(dot(film_normal, s.V), 1e-4),
                sqrt(s.coat_tight), s.coat_tight), &ranges, s.P, true);
        mirrored = mirrored * (1.0 - film_share) + wet.radiance * film_share;
        indirect *= 1.0 - film_share;
    }
    if s.thin > 0.05 {
        // Light from behind a thin part.
        let behind = environment_map::compute_radiances(
            lighting::LayerLightingInput(-s.soft, -s.soft, 1.0, 1.0, 1.0), &ranges, s.P, false);
        indirect += behind.irradiance * s.albedo * exp(-s.thickness / s.free_path) * s.thin;
    }
}
    indirect += pbr_ambient::ambient_light(in.world_position, s.soft, s.V, s.n_dot_v, bounced,
        vec3(s.f0), rough_wide, ambient_open);

    let light = diffuse + specular + indirect + mirrored * mirror_open;
    var out: FragmentOutput;
    out.color = vec4(light * view_bindings::view.exposure + maps.emissive.rgb * color.a, color.a);
    out.color = pbr_functions::main_pass_post_lighting_processing(pbr, out.color);
    return out;
}

// How far a ray runs behind what the camera sees there, in meters, at four distances from its
// start. Negative before it. As in `skin_shadow.wesl`, the samples stand in straight code.
@if(DEPTH_PREPASS)
fn under_seen(begin: vec3<f32>, way: vec3<f32>, at: vec4<f32>) -> vec4<f32> {
    let start = transforms::position_world_to_clip(begin);
    let step = view_bindings::view.clip_from_world * vec4(way, 0.0);
    let w = start.w + step.w * at;
    let x = (start.x + step.x * at) / w;
    let y = (start.y + step.y * at) / w;
    let port = view_bindings::view.viewport;
    let u = vec4<i32>(port.x + (0.5 + 0.5 * x) * port.z);
    let v = vec4<i32>(port.y + (0.5 - 0.5 * y) * port.w);
    let near = transforms::position_world_to_view(begin).z;
    let away = (view_bindings::view.view_from_world * vec4(way, 0.0)).z;
    return vec4(depth_seen(u.x, v.x), depth_seen(u.y, v.y), depth_seen(u.z, v.z), depth_seen(u.w, v.w))
        - (near + away * at);
}

@if(DEPTH_PREPASS)
fn depth_seen(x: i32, y: i32) -> f32 {
    return transforms::depth_ndc_to_view_z(textureLoad(view_bindings::depth_prepass_texture, vec2(x, y), 0));
}

// The shadows of the last millimeters, such as those of a lid or a lash, which the bias of a
// shadow map hides. The march on the screen stays that short: over a longer way, a nose that
// stands before the cheek on the screen shades it like a wall. The tissue passes red light on.
@if(CONTACT_SHADOWS && DEPTH_PREPASS)
fn contact(s: Skin, frag: vec2<f32>, L: vec3<f32>) -> vec3<f32> {
    let reach = min(view_bindings::contact_shadows_settings.length, 0.008);
    let begin = s.P + s.G * 0.0005;
    let jitter = utils::interleaved_gradient_noise(frag, view_bindings::globals.frame_count);
    let first = (vec4(0.0, 1.0, 2.0, 3.0) + jitter) / 8.0;
    let shade = max(shade_at(begin, L * reach, first), shade_at(begin, L * reach, first + 0.5));
    let most = max(max(shade.x, shade.y), max(shade.z, shade.w));
    return 1.0 - most * vec3(0.62, 0.90, 0.96);
}

@if(CONTACT_SHADOWS && DEPTH_PREPASS)
fn shade_at(begin: vec3<f32>, way: vec3<f32>, part: vec4<f32>) -> vec4<f32> {
    let under = under_seen(begin, way, part);
    let shade = smoothstep(vec4(0.0003), vec4(0.0014), under) * (1.0 - 0.6 * part);
    return select(vec4(0.0), shade, under < vec4(0.007));
}

// The share of a reflected ray that passes the body. At a flat angle the lower edge of a lip
// mirrors the chin and the jaw mirrors the neck. With the surroundings in their place, a bright
// line would run along each such edge.
@if(DEPTH_PREPASS)
fn passed(s: Skin, frag: vec2<f32>, R: vec3<f32>) -> f32 {
    let jitter = utils::interleaved_gradient_noise(frag, view_bindings::globals.frame_count);
    let begin = s.P + s.G * 0.0005;
    let first = (vec4(0.0, 1.0, 2.0, 3.0) + jitter) / 8.0;
    let hit = max(blocked(begin, R, first), blocked(begin, R, first + 0.5));
    return 1.0 - max(max(hit.x, hit.y), max(hit.z, hit.w));
}

@if(DEPTH_PREPASS)
fn blocked(begin: vec3<f32>, R: vec3<f32>, part: vec4<f32>) -> vec4<f32> {
    let under = under_seen(begin, R, 0.003 + 0.077 * part * part);
    return select(vec4(0.0), smoothstep(vec4(0.0004), vec4(0.0024), under), under < vec4(0.08));
}

// The light of a rectangular lamp: its diffuse part as one direction with the strength of the
// whole panel, its highlights with linearly transformed cosines.
@if(AREA_LIGHT_LUTS)
fn panel(s: Skin, light: mesh_view_types::RectLight) -> Lit {
    var lit = Lit(vec3(0.0), vec3(0.0));
    let half_w = light.right * light.width * 0.5;
    let half_h = light.up * light.height * 0.5;
    var corners = array<vec3<f32>, 4>(
        light.position + half_w - half_h,
        light.position - half_w - half_h,
        light.position - half_w + half_h,
        light.position + half_w + half_h,
    );
    if dot(cross(light.up, light.right), s.P - corners[0]) <= 0.0 {
        return lit;
    }
    var flow = vec3(0.0);
    for (var i = 0; i < 4; i++) {
        let a = normalize(corners[i] - s.P);
        let b = normalize(corners[(i + 1) % 4] - s.P);
        let c = cross(a, b);
        let sine = length(c);
        flow += c * (atan2(sine, dot(a, b)) / max(sine, 1e-6));
    }
    flow *= 0.5 / PI;
    let strength = length(flow);
    let L = flow / max(strength, 1e-6);
    let to_lamp = light.position - s.P;
    let E = light.color.rgb * lighting::getRangeFalloff(dot(to_lamp, to_lamp), 1.0 / max(light.range * light.range, 1e-4));
    let cosine = facing(s, L);
    let seen = into_fold(s, L);
    // The panel covers a cone of about this angle.
    let cone = 0.5 * sqrt(strength);
    lit.diffuse = E * s.albedo * around(cosine, sqrt(s.angle * s.angle + cone * cone)) * strength * seen;
    if s.thin > 0.05 {
        lit.diffuse += E * through(s, L, s.thickness) * PI * strength;
    }
    let a = panel_highlight(s, sqrt(s.tight), s.N, s.n_dot_v, s.f0, corners);
    let b = panel_highlight(s, sqrt(s.wide), s.N, s.n_dot_v, s.f0, corners);
    var oil = mix(vec3(a), b * s.wide_color, s.wide_share);
    if s.coat > 0.004 {
        let film = normalize(mix(s.G, s.N, 0.35));
        let share = s.coat * (0.04 + 0.96 * pow(1.0 - max(dot(film, s.V), 1e-4), 5.0));
        oil = oil * (1.0 - share) + s.coat * panel_highlight(s, sqrt(s.coat_tight), film, max(dot(film, s.V), 1e-4), 0.04, corners);
        lit.diffuse *= 1.0 - share;
    }
    lit.specular = E * oil * seen.b * s.shown * shown_from(s.G, s.N, L);
    return lit;
}

@if(AREA_LIGHT_LUTS)
fn panel_highlight(s: Skin, roughness: f32, N: vec3<f32>, n_dot_v: f32, f0: f32, corners: array<vec3<f32>, 4>) -> f32 {
    let uv = vec2(roughness, sqrt(1.0 - saturate(n_dot_v))) * (63.0 / 64.0) + 0.5 / 64.0;
    let m = textureSampleLevel(view_bindings::area_light_luts, view_bindings::area_light_luts_sampler, uv, 0, 0.0);
    let f = textureSampleLevel(view_bindings::area_light_luts, view_bindings::area_light_luts_sampler, uv, 1, 0.0);
    let inverse = mat3x3<f32>(vec3(m.x, 0.0, m.y), vec3(0.0, 1.0, 0.0), vec3(m.z, 0.0, m.w));
    return lighting::ltc_integrate_quad(N, s.V, s.P, inverse, corners) * (f0 * f.x + (1.0 - f0) * f.y);
}
