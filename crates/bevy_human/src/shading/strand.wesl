// The brows and the lashes. The mesh has two vertices at each knot of a hair, both on its
// middle line. The vertex stage moves them apart to the width of the hair, square to the view.
// A hair that is narrower than a pixel gets one pixel and covers a part of it, so it is as
// soft and as dark as the real one, with and without multisampling.
//
// The part has strips on the skin and on the eye as well: the bed of a brow, the shade of a
// lid, the line of the lash roots and the tears.
import bevy_pbr::render::{
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
    mesh_bindings::mesh,
    mesh_functions,
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    skinning,
    view_transformations::position_world_to_clip,
};

// The layout matches `StrandValues` in `strand.rs`.
struct StrandValues {
    // The roughness along and across a hair, and the strength of its highlight.
    fibre: vec3<f32>,
    // How far the normal of a hair turns from the skin below it to the viewer.
    round: f32,
    // The light that reaches the root and the tip of a hair between the others.
    light: vec2<f32>,
    // The cover of the strips on the skin, as a factor of their image.
    bed: f32,
    // The first row of the tears in the image, which have a sixteenth of its height. No row of a
    // brow is below it.
    tears: f32,
    // The roughness of the tears.
    film: f32,
}

// With bindless materials, the slot of the instance selects a row of the index table, and
// the row gives the place of each resource in its array.
@if(BINDLESS) {
struct StrandIndices {
    values: u32, // 50
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> strand_indices: array<StrandIndices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> strand_values: array<StrandValues>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> strand_values: StrandValues;
}

@vertex
fn vertex(in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(in, in.instance_index);
@if(SKINNED) {
    let world_from_local = skinning::skin_model(vertex.joint_indices, vertex.joint_weights, in.instance_index);
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
}
@else {
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, in.instance_index);
}
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(vertex.position, 1.0));
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, in.instance_index);
    out.position = position_world_to_clip(out.world_position.xyz);
    out.uv = vec2(vertex.uv.x, vertex.uv_b.y);
    out.uv_b = vec2(0.0);

    let side = sign(vertex.uv_b.x);
    if side != 0.0 {
        let place = out.world_position.xyz;
        let to_viewer = select(
            view.world_position - place,
            view.world_from_view[2].xyz,
            view.clip_from_view[3].w == 1.0,
        );
        let across = normalize(cross(out.world_tangent.xyz, to_viewer) + vec3(1e-9, 0.0, 0.0));
        // The size of a pixel at the distance of the hair.
        let pixel = 2.0 * out.position.w / (view.clip_from_view[1].y * view.viewport.w);
        let half_width = abs(vertex.uv_b.x) * length(world_from_local[0].xyz) / pixel;
        let drawn = max(half_width, 0.5) + 0.5;
        out.world_position = vec4(place + across * (side * drawn * pixel), 1.0);
        out.position = position_world_to_clip(out.world_position.xyz);
        // The distance from the middle and half of the width, both in pixels.
        out.uv_b = vec2(side * drawn, half_width);
    }
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        in.instance_index, mesh_functions::get_world_from_local(in.instance_index)[3]);
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
@if(BINDLESS)
    let values = strand_values[strand_indices[mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu].values];
@else
    let values = strand_values;
    var pbr = pbr_input_from_standard_material(in, true);
    let half_width = in.uv_b.y;
    var out: FragmentOutput;

    if half_width > 0.0 {
        // The part of the pixel that the hair covers.
        let edge = clamp(max(half_width, 0.5) + 0.5 - abs(in.uv_b.x), 0.0, 1.0);
        pbr.material.base_color.a *= edge * min(2.0 * half_width, 1.0);
        if pbr.material.base_color.a < 0.002 {
            discard;
        }
        // A hair is a thin cylinder: seen from here it has all normals square to itself. The skin
        // below it tells which side of the face it is on.
        let along = normalize(in.world_tangent.xyz);
        let facing = normalize(pbr.V - along * dot(pbr.V, along) + vec3(1e-6, 0.0, 0.0));
        pbr.N = normalize(mix(pbr.world_normal, facing, values.round));
        pbr.material.perceptual_roughness = values.fibre.x;
        pbr.material.reflectance *= values.fibre.z;
@if(STANDARD_MATERIAL_ANISOTROPY) {
        // Light spreads around the cylinder and stays together along it.
        pbr.anisotropy_strength = values.fibre.y;
        pbr.anisotropy_T = normalize(cross(pbr.N, along) + vec3(1e-6, 0.0, 0.0));
        pbr.anisotropy_B = along;
}
        // The other hairs take a part of the light, most of it at the root. That goes for the
        // light of the lamps as well, so it is a factor of the colour.
        let light = mix(values.light.x, values.light.y, smoothstep(0.0, 0.7, in.uv.x));
        pbr.material.base_color = vec4(pbr.material.base_color.rgb * light, pbr.material.base_color.a);
        pbr.specular_occlusion *= light;
        out.color = apply_pbr_lighting(pbr);
    } else if in.uv.y > values.tears {
        // Only the reflections of the tears show. Their brightness is their cover. The film goes
        // over into the wet surface of the eye, which has a reflection of its own: so it begins
        // without an edge there, and it ends before both corners.
        let from_eye = 16.0 * (in.uv.y - values.tears);
        let film = smoothstep(0.2, 0.75, from_eye)
            * smoothstep(0.02, 0.16, min(in.uv.x, 1.0 - in.uv.x));
        pbr.material.base_color = vec4(0.0, 0.0, 0.0, 1.0);
        pbr.material.perceptual_roughness = values.film;
@if(STANDARD_MATERIAL_ANISOTROPY)
        pbr.anisotropy_strength = 0.0;
        let light = apply_pbr_lighting(pbr).rgb * film;
        let cover = clamp(max(light.r, max(light.g, light.b)), 0.01, 1.0);
        out.color = vec4(light / cover, cover);
    } else {
        pbr.material.base_color.a *= values.bed;
        pbr.material.perceptual_roughness = 1.0;
        pbr.material.reflectance = vec3(0.0);
@if(STANDARD_MATERIAL_ANISOTROPY)
        pbr.anisotropy_strength = 0.0;
        out.color = apply_pbr_lighting(pbr);
    }
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
