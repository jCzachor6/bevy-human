// The color pass of the hair. Each fiber has a narrow white reflection from its
// cuticle, a weaker and broader reflection tinted by its pigment, and a little light
// that passes through it at thin edges against the light. Light that enters a dense
// lock from inside the hair fades. The lights, shadow maps, environment maps, exposure,
// fog and tone mapping are those of the Bevy view.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_bindings::mesh,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    clustered_forward as clustering,
    pbr_functions,
    pbr_types,
    pbr_ambient,
    pbr_lighting::getDistanceAttenuation,
};
import bevy_human_hair::render::common::{
    hair, strand_at, sample_fiber, sample_flow, lock_values, strand_coverage,
    strand_share, sharpen, gray_share, rank_variance, NO_PLACE, NO_STRAND,
    VIEW_SHADED, VIEW_COLOR, VIEW_OPACITY, VIEW_TANGENT, VIEW_ROUGHNESS, VIEW_SHADOW,
};
import bevy_human_hair::render::fiber::{
    Fiber, scatter, volume, through_hair, seeped, grown, pigmented, LUMA,
};
import bevy_human_hair::render::light::{
    directional_shadow, spot_shadow, point_shadow, spot_direction, contact_shadow, surroundings,
};

@if(AREA_LIGHT_LUTS)
import bevy_human_hair::render::light::rect_light;

@if(HAIR_MULTISAMPLED)
import bevy_human_hair::render::common::covered_samples;

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::ssao::utils::ssao_multibounce;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var out: FragmentOutput;
    // Before any branch: the levels of the maps follow the screen derivatives.
@if(VERTEX_UVS_A)
    let uv = in.uv;
@if(!VERTEX_UVS_A)
    let uv = NO_PLACE;
@if(VERTEX_UVS_B)
    let strand = strand_at(uv, in.uv_b);
@if(!VERTEX_UVS_B)
    let strand = strand_at(uv, NO_STRAND);
    let fiber = sample_fiber(strand);
    let flow = sample_flow(strand);
    // The gray rank of the fiber and its spread, or their means where a pixel holds several.
    // All single hairs show the same tile: the group value of its strip gives each one its rank,
    // and below its tone. A hair thinner than a pixel stands for those beside it as well: both
    // come near to the means of all hairs, so that fine hair does not glitter.
    let single = strand.layer == hair.strand_tile;
    let share = strand_share(strand, in.world_position.xyz);
    let own = fract(strand.group * 39.55);
    let of_many = mix(vec2(0.5, 2.0 / 3.0), vec2(own, 4.0 * own * (1.0 - own)), share);
    let ranks = select(vec2(fiber.b, flow.z), of_many, single);
@if(VERTEX_COLORS)
    let light = in.color.w;
@if(!VERTEX_COLORS)
    let light = 1.0;
    let alpha = strand_coverage(strand, fiber, flow, light);
    // The hair above the strip thins out toward the edge of the hair as well.
    let buried = 1.0 - (1.0 - light) * (1.0 - strand.edge) * (1.0 - strand.edge);
    let sharp = sharpen(alpha);
    let P = in.world_position.xyz;
    let front = pbr_functions::winding_corrected_front_facing(mesh[in.instance_index].flags, is_front);
    let outward = normalize(in.world_normal);
    // The fitted frame: U across the strip, V from the root to the tip.
    var across = vec3(1.0, 0.0, 0.0);
    var along = vec3(0.0, -1.0, 0.0);
@if(VERTEX_TANGENTS) {
    across = normalize(in.world_tangent.xyz);
    along = cross(outward, across) * in.world_tangent.w;
}
@if(!VERTEX_TANGENTS) {
    // Without tangents, the frame follows the texture on the screen.
    let dp1 = dpdx(P);
    let dp2 = dpdy(P);
    let duv1 = strand.dx;
    let duv2 = strand.dy;
    let perp2 = cross(dp2, outward);
    let perp1 = cross(outward, dp1);
    across = normalize(perp2 * duv1.x + perp1 * duv2.x + vec3(1e-9));
    along = normalize(perp2 * duv1.y + perp1 * duv2.y + vec3(1e-9));
}

    // The shell of the hair, in the fitted frame so that it follows skinning, and the
    // share of light that reaches the strip through the hair above it.
    var shell = outward;
    // How far the strip runs with the hair around it.
    var agrees = 1.0;
@if(VERTEX_COLORS) {
    shell = in.color.x * across + in.color.y * along + in.color.z * outward + vec3(1e-7);
    agrees = saturate(length(shell));
    shell = normalize(shell);
}

    // The pass keeps the same coverage as the depth and shadow passes. A strand thinner
    // than a pixel covers a share of the samples; with one sample per pixel, that share of
    // the strands stays, each as a whole line.
    let view_mode = hair.view;
    var cut = alpha < hair.cutoff;
@if(HAIR_MULTISAMPLED)
    out.color.a = sharp * covered_samples(strand, share, flow.w);
@if(!HAIR_MULTISAMPLED) {
    cut = cut || share < fract(strand.group * 61.7);
    out.color.a = 1.0;
    if cut && view_mode != VIEW_OPACITY {
        discard;
    }
}

    let arc = strand.arc;
    let group = strand.group;
    let local = strand.local;

    // The fiber direction of the atlas, through the fitted frame. The frame of the
    // front face also serves the back face: a fiber keeps its direction.
    let slope = flow.x * 2.0 - 1.0;
    let T = normalize(slope * across + sqrt(max(1.0 - slope * slope, 0.01)) * along);
    let side = select(-1.0, 1.0, front);
    // A lock is round: its fibers face away from its middle.
    let N = normalize(outward * side + (local.x - 0.5) * 1.1 * across);

    // Pigment: the tint, a gradient from the root to the tip and the variation of the
    // fibers and of their locks. The rank of a fiber decides whether it is gray, along its
    // whole length.
    let lock = lock_values(strand, flow.w);
    let tone = select(1.0, 1.0 + 1.2 * share * (fract(group * 48.31 + 0.2) - 0.5), single);
    let lum = max(fiber.r * fiber.r, 1e-4) / max(hair.mean, 1e-4) * tone;
    // Some locks grew lighter than the rest, and the small locks inside them differ a little.
    let varied = mix(-0.55, 0.45, fract(group * 13.71 + 0.37)) + mix(-0.4, 0.4, lock.y);
    let shade = exp2(varied * mix(0.35, 1.0, smoothstep(0.03, 0.12, strand.length)));
    let gray = gray_share(ranks, hair.gray.w);
    let dyed = pigmented(hair.pigment.rgb, pow(lum, hair.pigment.w) * grown(arc, strand.length) * shade);
    let grayed = hair.gray.rgb * lum * mix(1.0, shade, 0.4) * mix(0.92, 1.0, local.y);
    // Light hair stays below the white point.
    let albedo = min(mix(dyed, grayed, gray), vec3(0.8));

    // Roughness and tilt vary between groups of strips, a little between small locks and most
    // between bunches of fibers, so a highlight breaks up into thin strands that light up one
    // after another.
    let group_rough = mix(0.82, 1.22, fract(group * 5.37 + 0.13));
    let rough = clamp(0.115 * group_rough * mix(0.85, 1.15, fiber.b) * mix(0.9, 1.1, lock.y), 0.07, 0.2);
    let tilt = 0.035 + 0.045 * fract(group * 3.71 + 0.29) + 0.2 * (flow.y - 0.5)
        + 0.05 * (lock.y - 0.5);
    let is_orthographic = view_bindings::view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(in.world_position, is_orthographic);
    // Where the fibers of one pixel point in several directions or have several tilts, as
    // at a distance or where strips cross, the reflection widens instead of flickering
    // between them.
    let spread = length(fwidth(T));
    let width = min(sqrt(rough * rough + 0.04 * spread * spread + 0.027 * rank_variance(ranks)), 0.24);
    // Single strands and flyaways are thin. A dense strip is thin only where its fibers
    // thin out, at its sides and its tip.
    let lean = 1.0 - min(local.x, 1.0 - local.x) * 2.0;
    let thin = saturate(strand.fine + 0.3 * pow(lean, 4.0) * (1.0 - strand.fine) + 0.25 * smoothstep(0.75, 1.0, local.y)
        + 0.4 * strand.edge);

    var f: Fiber;
    f.albedo = albedo;
    f.width = width;
    f.tilt = tilt;
    f.gloss = mix(0.65, 1.35, fract(group * 23.17 + 0.61)) * mix(0.7, 1.3, lock.x)
        * mix(0.6, 1.4, fract(flow.y * 5.0 + lock.y)) * agrees;
    f.T = T;
    f.N = N;
    f.shell = shell;
    f.thin = thin;
    f.silhouette = pow(1.0 - abs(dot(shell, V)), 2.0);
    f.buried = buried;

    // Hair is darker near the scalp, where the strands around it take the light, and between
    // the upper fibers of each lock.
    let root = mix(0.7, 1.0, smoothstep(0.0, 0.02, arc));
    let sunk = mix(1.0, fiber.g, 1.0 - 0.6 * strand.fine);
    let occlusion = root * mix(sunk * sunk, 1.0, 0.2);

    let receives = (mesh[in.instance_index].flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z
    ), in.world_position);

    var direct = vec3(0.0);
    var reached = 0.0;
    var offered = 0.0;
    let cluster = clustering::view_fragment_cluster_index(in.position.xy, view_z, is_orthographic);
    var ranges = clustering::unpack_clusterable_object_index_ranges(cluster);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_rect_light_index_offset; i++) {
        let id = clustering::get_clusterable_object_id(i);
        let light = &view_bindings::clustered_lights.data[id];
        let to_light = (*light).position_radius.xyz - P;
        let distance_squared = max(dot(to_light, to_light), 1e-8);
        let L = to_light * inverseSqrt(distance_squared);
        var energy = getDistanceAttenuation(distance_squared, (*light).color_inverse_square_range.w);
        let spot = i >= ranges.first_spot_light_index_offset;
        if spot {
            let cone = saturate(dot(-spot_direction(id), L) * (*light).light_custom_data.z + (*light).light_custom_data.w);
            energy *= cone * cone;
        }
        if energy <= 0.0 {
            continue;
        }
        var shadow = through_hair(f, L);
        if receives && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            if spot {
                shadow = min(shadow, spot_shadow(id, P, outward, in.position.xy, thin));
            } else {
                shadow = min(shadow, point_shadow(id, P, outward, in.position.xy, thin));
            }
        }
        if receives && shadow > 0.01
            && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_CONTACT_SHADOWS_ENABLED_BIT) != 0u {
            shadow *= contact_shadow(P, in.position.xy, L, thin);
        }
        let E = (*light).color_inverse_square_range.rgb * energy;
        let visible = shadow * volume(f, L);
        // The deviation of a disk is half of its radius.
        let spread = 0.5 * (*light).position_radius.w * inverseSqrt(distance_squared);
        direct += E * scatter(f, L, V, min(spread, 0.6)) * seeped(f, visible);
        reached += dot(E, LUMA) * visible;
        offered += dot(E, LUMA);
    }
    let directional_count = view_bindings::lights.n_directional_lights;
    for (var i = 0u; i < directional_count; i++) {
        let light = &view_bindings::lights.directional_lights[i];
        let L = (*light).direction_to_light;
        var shadow = through_hair(f, L);
        if receives && ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow = min(shadow, directional_shadow(i, P, outward, view_z, in.position.xy, thin));
        }
        if receives && shadow > 0.01
            && ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_CONTACT_SHADOWS_ENABLED_BIT) != 0u {
            shadow *= contact_shadow(P, in.position.xy, L, thin);
        }
        let E = (*light).color.rgb;
        let visible = shadow * volume(f, L);
        direct += E * scatter(f, L, V, 0.0) * seeped(f, visible);
        reached += dot(E, LUMA) * visible;
        offered += dot(E, LUMA);
    }
@if(AREA_LIGHT_LUTS && AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3) {
    for (var i = ranges.first_rect_light_index_offset; i < ranges.first_reflection_probe_index_offset; i++) {
        direct += rect_light(clustering::get_clusterable_object_id(i), f, V, P);
    }
}

    // The light of the surroundings and the ambient light, darker inside the hair.
    var open = vec3(occlusion);
    var open_shine = occlusion;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    // The occlusion of the screen takes the strips for walls. Light finds a way between fibers.
    let closed = textureLoad(screen_space_ambient_occlusion_texture, vec2<i32>(in.position.xy - view_bindings::view.viewport.xy), 0i).r;
    let ssao = mix(0.3, 1.0, closed);
    open = min(open, ssao_multibounce(ssao, albedo));
    open_shine = min(open_shine, ssao);
}
    let around = surroundings(f, V, P, &ranges);
    let n_dot_v = max(dot(N, V), 1e-4);
    let deep = mix(0.55, 1.0, buried);
    let ambient = pbr_ambient::ambient_light(
        in.world_position, N, V, n_dot_v, albedo, vec3(0.0), 1.0, open * deep
    ) + view_bindings::lights.ambient_color.rgb * 0.018 * open_shine * deep;
    let indirect = around.diffuse * open + around.specular * open_shine + ambient;

    let lit = (direct * mix(1.0, occlusion, 0.75) + indirect) * view_bindings::view.exposure;

    if view_mode == VIEW_SHADED {
        var pbr_input = pbr_types::pbr_input_new();
        pbr_input.material.flags = pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
        pbr_input.frag_coord = in.position;
        pbr_input.world_position = in.world_position;
        pbr_input.world_normal = outward;
        pbr_input.N = N;
        pbr_input.V = V;
        pbr_input.is_orthographic = is_orthographic;
        let shaded = pbr_functions::main_pass_post_lighting_processing(pbr_input, vec4(lit, 1.0));
        out.color = vec4(shaded.rgb, out.color.a);
    } else if view_mode == VIEW_COLOR {
        out.color = vec4(albedo, out.color.a);
    } else if view_mode == VIEW_OPACITY {
        // Gray coverage; red where the color pass cuts the strip.
        out.color = vec4(mix(vec3(alpha), vec3(0.9, 0.08, 0.05), select(0.0, 0.6, cut)), 1.0);
    } else if view_mode == VIEW_TANGENT {
        out.color = vec4(T * 0.5 + 0.5, out.color.a);
    } else if view_mode == VIEW_ROUGHNESS {
        out.color = vec4(vec3(saturate((width - 0.07) / 0.2)), out.color.a);
    } else {
        // VIEW_SHADOW: the share of the direct light that reaches the fiber.
        let share = select(1.0, reached / offered, offered > 0.0) * root;
        out.color = vec4(vec3(share), out.color.a);
    }
    return out;
}
