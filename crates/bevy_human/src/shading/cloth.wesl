// The color pass of the garments.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(BINDLESS)
import bevy_pbr::render::mesh_bindings::mesh;

// The layout matches `ClothValues` in `cloth.rs`.
struct ClothValues {
    reserved: vec4<f32>,
}

// With bindless materials, the slot of the instance selects a row of the index table, and
// the row gives the place of each resource in its array.
@if(BINDLESS) {
struct ClothIndices {
    values: u32, // 50
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> cloth_indices: array<ClothIndices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> cloth_values: array<ClothValues>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> cloth_values: ClothValues;
}

fn values_of(in: VertexOutput) -> ClothValues {
@if(BINDLESS) {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    return cloth_values[cloth_indices[slot].values];
}
@else {
    return cloth_values;
}
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let values = values_of(in);
    var pbr = pbr_input_from_standard_material(in, is_front);
    pbr.material.base_color = alpha_discard(pbr.material.flags, pbr.material.alpha_cutoff, pbr.material.base_color);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr) + values.reserved;
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
