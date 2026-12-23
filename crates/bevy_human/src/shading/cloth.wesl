// The color pass of the garments.
//
// `human_core::garment` describes the texture coordinates and the images. A garment has one
// set of coordinates: the whole part of V selects its own sheet, a trim that all garments
// share, or a plain fabric. All of them are flat pieces of cloth with a size in meters, so the
// slopes of every relief add up, and the change of the coordinates over a pixel turns them
// into a normal. The surface needs no tangents, and a mirrored panel needs no care.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::PbrInput,
};

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::{screen_space_ambient_occlusion_texture, view};
@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::ssao::utils::ssao_multibounce;

@if(BINDLESS)
import bevy_pbr::render::mesh_bindings::mesh;
@if(BINDLESS)
import bevy_render::bindless::{
    bindless_samplers_filtering, bindless_textures_2d, bindless_textures_2d_array,
};

// The layout matches `ClothValues` in `cloth.rs`.
struct ClothValues {
    // For each fabric: its linear dye, and how many tiles cover a meter.
    dyes: array<vec4<f32>, 3>,
    // For each fabric: the linear color that it wears to, and how its roughness changes there.
    worn: array<vec4<f32>, 3>,
    // For each fabric: sheen, metal, strength of the relief, and how much it creases.
    traits: array<vec4<f32>, 3>,
    // The size of the sheet in meters, the wear and the dirt. A size of 0 is a garment without
    // garment images.
    sheet: vec4<f32>,
}

// With bindless materials, the slot of the instance selects a row of the index table, and
// the row gives the place of each resource in its array.
@if(BINDLESS) {
struct ClothIndices {
    values: u32,         // 50
    relief: u32,         // 51
    sheet_sampler: u32,  // 52
    first: u32,          // 53
    second: u32,         // 54
    third: u32,          // 55
    tile_sampler: u32,   // 56
    trims: u32,          // 57
    trim_relief: u32,    // 58
    trim_sampler: u32,   // 59
    grime: u32,          // 60
    crumple: u32,        // 61
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> cloth_indices: array<ClothIndices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> cloth_values: array<ClothValues>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> cloth_values: ClothValues;
@group(constants::MATERIAL_BIND_GROUP) @binding(51) var relief_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(52) var sheet_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(53) var first_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(54) var second_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(55) var third_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(56) var tile_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(57) var trims_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(58) var trim_relief_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(59) var trim_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(60) var grime_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(61) var crumple_texture: texture_2d<f32>;
}

// See `human_core::garment`.
const TRIM_LENGTH: f32 = 0.32;
const TRIM_WIDTH: f32 = 0.04;
const FIRST_PLAIN: u32 = 64u;
const GRIME_SIZE: f32 = 0.6;
const CRUMPLE_SIZE: f32 = 1.0;
// The tiles that every garment has after its three fabrics.
const GRIME: u32 = 3u;
const CRUMPLE: u32 = 4u;
// The brightness of a sheet that shows the dye as it is.
const NEUTRAL: f32 = 0.84;
// The zero of a slope in 8 bits.
const FLAT: f32 = 0.501961;
// Dry mud.
const DIRT: vec3<f32> = vec3(0.118, 0.085, 0.055);

fn values_of(in: VertexOutput) -> ClothValues {
@if(BINDLESS) {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    return cloth_values[cloth_indices[slot].values];
}
@else {
    return cloth_values;
}
}

// A place on flat cloth and its change over a pixel.
struct Place {
    at: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
}

fn scaled(p: Place, scale: vec2<f32>) -> Place {
    return Place(p.at * scale, p.dx * scale, p.dy * scale);
}

fn sheet_relief(in: VertexOutput, p: Place) -> vec4<f32> {
@if(BINDLESS) {
    let t = cloth_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    return textureSampleGrad(bindless_textures_2d[t.relief], bindless_samplers_filtering[t.sheet_sampler], p.at, p.dx, p.dy);
}
@else {
    return textureSampleGrad(relief_texture, sheet_sampler, p.at, p.dx, p.dy);
}
}

fn trim_color(in: VertexOutput, layer: i32, p: Place) -> vec4<f32> {
@if(BINDLESS) {
    let t = cloth_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    return textureSampleGrad(bindless_textures_2d_array[t.trims], bindless_samplers_filtering[t.trim_sampler], p.at, layer, p.dx, p.dy);
}
@else {
    return textureSampleGrad(trims_texture, trim_sampler, p.at, layer, p.dx, p.dy);
}
}

fn trim_relief(in: VertexOutput, layer: i32, p: Place) -> vec4<f32> {
@if(BINDLESS) {
    let t = cloth_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    return textureSampleGrad(bindless_textures_2d_array[t.trim_relief], bindless_samplers_filtering[t.trim_sampler], p.at, layer, p.dx, p.dy);
}
@else {
    return textureSampleGrad(trim_relief_texture, trim_sampler, p.at, layer, p.dx, p.dy);
}
}

// The tile of a fabric, of the grime or of the creases.
fn fabric_tile(in: VertexOutput, slot: u32, p: Place) -> vec4<f32> {
@if(BINDLESS) {
    let t = cloth_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu];
    var texture = t.grime;
    if slot == 0u {
        texture = t.first;
    } else if slot == 1u {
        texture = t.second;
    } else if slot == 2u {
        texture = t.third;
    } else if slot == CRUMPLE {
        texture = t.crumple;
    }
    return textureSampleGrad(bindless_textures_2d[texture], bindless_samplers_filtering[t.tile_sampler], p.at, p.dx, p.dy);
}
@else {
    if slot == 0u {
        return textureSampleGrad(first_texture, tile_sampler, p.at, p.dx, p.dy);
    } else if slot == 1u {
        return textureSampleGrad(second_texture, tile_sampler, p.at, p.dx, p.dy);
    } else if slot == 2u {
        return textureSampleGrad(third_texture, tile_sampler, p.at, p.dx, p.dy);
    } else if slot == CRUMPLE {
        return textureSampleGrad(crumple_texture, tile_sampler, p.at, p.dx, p.dy);
    }
    return textureSampleGrad(grime_texture, tile_sampler, p.at, p.dx, p.dy);
}
}

// Turn the normal against a slope on the cloth. `p` is in meters, as the world is.
fn tilt(in: VertexOutput, N: vec3<f32>, slope: vec2<f32>, p: Place) -> vec3<f32> {
    let px = dpdx(in.world_position.xyz);
    let py = dpdy(in.world_position.xyz);
    let r1 = cross(py, N);
    let r2 = cross(N, px);
    let det = dot(px, r1);
    let rise = vec2(dot(slope, p.dx), dot(slope, p.dy));
    let gradient = sign(det) * (rise.x * r1 + rise.y * r2);
    return normalize(abs(det) * N - gradient);
}

fn dress(in: VertexOutput, is_front: bool, values: ClothValues, input: PbrInput) -> PbrInput {
    var pbr = input;
    let uv = Place(in.uv, dpdx(in.uv), dpdy(in.uv));
    let tile = u32(max(in.uv.y, 0.0));
    var color = vec4(NEUTRAL, 0.0, 0.0, 1.0);
    var relief = vec4(FLAT, FLAT, 1.0, FLAT);
    // The place in meters.
    var cloth = Place(vec2(uv.at.x, fract(uv.at.y)), uv.dx, uv.dy);
    if tile == 0u {
        // The standard material has read the sheet already.
        color = pbr.material.base_color;
        relief = sheet_relief(in, uv);
        cloth = scaled(uv, values.sheet.xy);
    } else if tile < FIRST_PLAIN {
        let layer = i32(tile) - 1;
        color = trim_color(in, layer, cloth);
        relief = trim_relief(in, layer, cloth);
        cloth = scaled(cloth, vec2(TRIM_LENGTH, TRIM_WIDTH));
    } else {
        color.g = select(0.0, 1.0, tile == FIRST_PLAIN + 1u);
        color.b = select(0.0, 1.0, tile >= FIRST_PLAIN + 2u);
    }

    var parts = vec3(max(1.0 - color.g - color.b, 0.0), color.g, color.b);
    parts /= max(parts.x + parts.y + parts.z, 1e-3);
    var slope = vec2(0.0);
    var dye = vec3(0.0);
    var worn = vec4(0.0);
    var traits = vec4(0.0);
    var roughness = 0.0;
    for (var k = 0u; k < 3u; k++) {
        let part = parts[k];
        if part < 0.004 {
            continue;
        }
        let t = fabric_tile(in, k, scaled(cloth, vec2(values.dyes[k].w)));
        slope += part * values.traits[k].z * (t.rg - FLAT) * 4.0;
        let dyed = values.dyes[k].rgb;
        dye += part * dyed * (t.b * 2.0);
        roughness += part * t.a;
        // Worn metal is bare. Worn cloth and leather keep a lighter shade of their dye.
        let bare = mix(0.16, 1.0, values.traits[k].y);
        let faded = mix(dyed * 1.75 + 0.012, values.worn[k].rgb, bare);
        worn += part * vec4(faded * (t.b * 2.0), values.worn[k].w);
        traits += part * values.traits[k];
    }

    // Wear and dirt follow their masks, and the clouds and spots of the grime break them up.
    let grime = fabric_tile(in, GRIME, scaled(cloth, vec2(1.0 / GRIME_SIZE)));
    // The creases of the cloth. Raised places rub off, and dirt stays in the hollows.
    let crumple = fabric_tile(in, CRUMPLE, scaled(cloth, vec2(1.0 / CRUMPLE_SIZE)));
    let crease = traits.w;
    let used = (relief.a - FLAT) * 2.0;
    let shade = relief.b * mix(1.0, crumple.a, crease);
    let rubbed = max(used, 0.0) + 0.30 * grime.r + 0.18 * grime.b + crease * 0.5 * (crumple.b - 0.5);
    let wear_at = 1.62 - 1.42 * values.sheet.z;
    let wear = smoothstep(wear_at - 0.22, wear_at + 0.22, rubbed) * step(0.001, values.sheet.z);
    let soiled = max(-used, 0.0) + 0.35 * (1.0 - shade) + 0.36 * grime.r + 0.22 * grime.g;
    let dirt_at = 1.66 - 1.32 * values.sheet.w;
    let dirt = smoothstep(dirt_at - 0.42, dirt_at + 0.42, soiled) * step(0.001, values.sheet.w);
    // Dyed cloth is never quite even.
    let cloud = (1.0 + 0.16 * (grime.r - 0.5)) * mix(1.0, crumple.b * 2.0, crease * 0.35);

    var albedo = mix(dye, worn.rgb, wear * 0.62) * (color.r / NEUTRAL) * cloud;
    albedo = mix(albedo, DIRT * (0.75 + 0.5 * grime.b) * (0.6 + 0.4 * color.r), dirt * 0.80);
    roughness = clamp(mix(roughness + worn.w * wear, 0.94, dirt * 0.8), 0.06, 1.0);
    let metal = traits.y * (1.0 - 0.75 * dirt);

    // The inside of the cloth shows the relief of the outside turned around.
    let outside = select(-1.0, 1.0, is_front);
    slope = slope * (1.0 - 0.45 * wear) * (1.0 - 0.4 * dirt) + (relief.rg - FLAT) * 4.0;
    slope += (crumple.rg - FLAT) * 4.0 * crease;
    pbr.N = tilt(in, pbr.N, slope * outside, cloth);

    // Loose fibers catch the light at the outline of a fold.
    let facing = saturate(dot(pbr.N, pbr.V));
    let fuzz = traits.x * pow(1.0 - facing, 3.0) * (1.0 - 0.6 * dirt);
    albedo += fuzz * (albedo * 1.6 + vec3(0.035));

    pbr.material.base_color = vec4(albedo, color.a);
    pbr.material.perceptual_roughness = roughness;
    pbr.material.metallic = metal;
    pbr.material.reflectance = vec3(mix(0.5, 0.34, saturate(traits.x * 4.0)));
    // The standard material tinted the occlusion with the data of the sheet. Do it again.
    pbr.diffuse_occlusion = vec3(shade);
    pbr.specular_occlusion = shade;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    let pixel = vec2<i32>(in.position.xy - view.viewport.xy);
    let open = textureLoad(screen_space_ambient_occlusion_texture, pixel, 0i).r;
    pbr.diffuse_occlusion *= ssao_multibounce(open, albedo);
    let rough = roughness * roughness;
    pbr.specular_occlusion *= saturate(pow(facing + open, exp2(-16.0 * rough - 1.0)) - 1.0 + open);
}
    return pbr;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let values = values_of(in);
    var pbr = pbr_input_from_standard_material(in, is_front);
    if values.sheet.x > 0.0 {
        pbr = dress(in, is_front, values, pbr);
    }
    pbr.material.base_color = alpha_discard(pbr.material.flags, pbr.material.alpha_cutoff, pbr.material.base_color);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr);
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
