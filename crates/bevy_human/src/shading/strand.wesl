// The color pass of the eyebrows and the eyelashes.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(BINDLESS)
import bevy_pbr::render::mesh_bindings::mesh;

// The layout matches `StrandValues` in `strand.rs`.
struct StrandValues {
    reserved: vec4<f32>,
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

fn values_of(in: VertexOutput) -> StrandValues {
@if(BINDLESS) {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    return strand_values[strand_indices[slot].values];
}
@else {
    return strand_values;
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
