// The normal maps of the generated surfaces.
import bevy_pbr::render::pbr_types;

// The direction in tangent space that a texel of a normal map stands for. `flags` are those of
// the standard material.
//
// A compressed map has two channels, x and y, and an edited one has three. Bevy asks the flags
// for this in its own code. A shader that samples a normal map itself needs this function, or
// the surface is dark where the map is compressed.
fn direction_of(texel: vec4<f32>, flags: u32) -> vec3<f32> {
    var direction = texel.xyz * 2.0 - 1.0;
    if (flags & pbr_types::STANDARD_MATERIAL_FLAGS_TWO_COMPONENT_NORMAL_MAP) != 0u {
        direction.z = sqrt(max(1.0 - dot(direction.xy, direction.xy), 0.0));
    }
    if (flags & pbr_types::STANDARD_MATERIAL_FLAGS_FLIP_NORMAL_MAP_Y) != 0u {
        direction.y = -direction.y;
    }
    return direction;
}
