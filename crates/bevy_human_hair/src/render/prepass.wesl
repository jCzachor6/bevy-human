// Depth, normals, motion vectors and shadow maps of the hair. Every pass cuts the strips
// at the coverage of the color pass.
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    render::{mesh_bindings::mesh, pbr_functions},
};
import bevy_human_hair::render::common::{
    hair, strand_at, sample_color, sample_surface, strand_coverage, sharpen,
    NO_STRAND,
};

@if(HAIR_MULTISAMPLED)
import bevy_human_hair::render::common::covered_samples;

@if(MOTION_VECTOR_PREPASS)
import bevy_pbr::render::pbr_prepass_functions::calculate_motion_vector;

fn cut(in: VertexOutput) {
@if(VERTEX_UVS_A) {
    @if(VERTEX_UVS_B)
    let strand = strand_at(in.uv, in.uv_b);
    @if(!VERTEX_UVS_B)
    let strand = strand_at(in.uv, NO_STRAND);
    @if(VERTEX_COLORS)
    let light = in.color.w;
    @if(!VERTEX_COLORS)
    let light = 1.0;
    let fiber = sample_surface(strand).ba;
    let alpha = strand_coverage(sample_color(strand).a, strand, fiber, light);
    let sharp = sharpen(alpha);
    // A single strand is thinner than a texel of a shadow map and would leave a row of
    // dots. The color pass moves its sides, so it writes the depth of the strand itself.
    if strand.layer == hair.strand_tile {
        discard;
    }
    // With several samples the color pass covers a share of the samples of an edge
    // pixel. Write depth only where it covers all of them, so that the hair behind
    // shows through the other samples.
    @if(HAIR_MULTISAMPLED)
    if sharp * covered_samples(strand, 1.0) < 1.0 {
        discard;
    }
    @if(!HAIR_MULTISAMPLED)
    if alpha < hair.cutoff {
        discard;
    }
}
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    cut(in);
    var out: FragmentOutput;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(NORMAL_PREPASS) {
    let front = pbr_functions::winding_corrected_front_facing(mesh[in.instance_index].flags, is_front);
    let normal = normalize(in.world_normal) * select(-1.0, 1.0, front);
    out.normal = vec4(normal * 0.5 + vec3(0.5), 1.0);
}
@if(MOTION_VECTOR_PREPASS)
    out.motion_vector = calculate_motion_vector(in.world_position, in.previous_world_position);
    return out;
}
@else
@fragment
fn fragment(in: VertexOutput) {
    cut(in);
}
