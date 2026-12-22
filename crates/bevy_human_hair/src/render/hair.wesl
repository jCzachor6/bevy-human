// The color pass of the hair. Each fiber has a narrow white reflection from its
// cuticle, a weaker and broader reflection tinted by its pigment, and a little light
// that passes through it at thin edges against the light. Light that enters a dense
// lock from inside the hair fades. The lights, shadow maps, ambient light, exposure,
// fog and tone mapping are those of the Bevy view.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_bindings::mesh,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    clustered_forward as clustering,
    shadows,
    pbr_functions,
    pbr_types,
    pbr_ambient,
    pbr_lighting::getDistanceAttenuation,
};
import bevy_human_hair::render::common::{
    hair, strand_at, sample_color, sample_surface, sample_flow, sample_lock, strand_coverage,
    strand_share, sharpen, gray_share, rank_variance, NO_STRAND,
    VIEW_SHADED, VIEW_COLOR, VIEW_OPACITY, VIEW_TANGENT, VIEW_ROUGHNESS, VIEW_SHADOW,
};

@if(HAIR_MULTISAMPLED)
import bevy_human_hair::render::common::covered_samples;

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;

const TAU: f32 = 6.28318530718;
const LUMA: vec3<f32> = vec3(0.2126, 0.7152, 0.0722);

struct Fiber {
    // Linear colour of the fiber.
    albedo: vec3<f32>,
    // The width of the primary reflection, in the sum of the sines of the angles to the
    // fiber.
    width: f32,
    // The tilt of the cuticle scales, in radians.
    tilt: f32,
    // The strength of the reflections of the small lock around the fiber.
    gloss: f32,
    // The direction of the fiber, from the root to the tip.
    T: vec3<f32>,
    // The normal of the strip on the side of the viewer, with the relief of the fibers.
    N: vec3<f32>,
    // The normal of the shell of the whole hair, which does not change from one strip
    // to the next.
    shell: vec3<f32>,
    // 0 inside a dense lock, 1 for a single strand or a thin edge.
    thin: f32,
    // 1 where the strip lies on the outline of the hair as the viewer sees it.
    silhouette: f32,
    // The share of light that reaches the strip straight through the hair above it.
    buried: f32,
}

fn gaussian(width: f32, x: f32) -> f32 {
    return exp(-0.5 * x * x / (width * width)) / (sqrt(TAU) * width);
}

// Reflectance of the cuticle, with the index of refraction of keratin.
fn cuticle(cos_theta: f32) -> f32 {
    let f0 = 0.046;
    return f0 + (1.0 - f0) * pow(1.0 - saturate(cos_theta), 5.0);
}

// The light that one fiber sends toward V for a unit of light from L.
fn scatter(f: Fiber, L: vec3<f32>, V: vec3<f32>) -> vec3<f32> {
    let sin_i = clamp(dot(L, f.T), -1.0, 1.0);
    let sin_o = clamp(dot(V, f.T), -1.0, 1.0);
    let cos_i = sqrt(1.0 - sin_i * sin_i);
    let cos_o = sqrt(1.0 - sin_o * sin_o);
    // The cosine of half the difference of the angles to the fiber.
    let cos_d = sqrt(saturate(0.5 + 0.5 * (cos_i * cos_o + sin_i * sin_o)));
    let lp = L - f.T * sin_i;
    let vp = V - f.T * sin_o;
    let cos_phi = dot(lp, vp) * inverseSqrt(max(dot(lp, lp) * dot(vp, vp), 1e-8));
    let cos_half_phi = sqrt(saturate(0.5 + 0.5 * cos_phi));
    let sum = sin_i + sin_o;

    // The primary reflection: white and narrow, toward the root.
    let fresnel = cuticle(sqrt(saturate(0.5 + 0.5 * dot(L, V))));
    let primary = gaussian(f.width, sum + 2.0 * f.tilt) * 0.2 * cos_half_phi * fresnel;

    // The secondary reflection: light that crosses the fiber twice, so it takes its
    // colour. Broader and toward the tip.
    let twice = pow(f.albedo, vec3(0.75 / max(cos_d, 0.25)));
    let glint = cos_half_phi * cos_half_phi;
    let secondary = gaussian(f.width * 2.4, sum - 3.0 * f.tilt)
        * (0.05 + 0.25 * glint * glint) * 0.3 * twice;

    // Transmission: light that crosses the fiber once, strongest with the light behind
    // it, only where the hair is thin.
    let once = pow(f.albedo, vec3(0.42 / max(cos_d, 0.25)));
    let behind = exp(-3.4 * (1.0 + cos_phi));
    let through = gaussian(f.width * 0.6, sum - f.tilt) * behind * 0.22 * once * f.thin;

    // Light scattered many times inside the hair, without a direction along the fiber.
    let toward_view = normalize(V - f.T * sin_o + f.N * 0.35);
    let wrap = saturate((dot(toward_view, L) + 0.55) / 1.55);
    let diffuse = f.albedo * (mix(wrap, cos_i, 0.4) * 0.75 / 3.14159265);

    return ((primary + secondary) * f.gloss + through) * cos_i + diffuse;
}

// How much light from L reaches a fiber through the hair around it, without shadow
// maps: light from outside the hair arrives, light from inside the hair crosses the
// hair and the head and fades. Only thin fibers on the outline of the hair, where the
// light passes the head, let some of it through.
fn volume(f: Fiber, L: vec3<f32>) -> f32 {
    let inside = 1.0 - smoothstep(-0.45, 0.3, dot(f.shell, L));
    return exp(-mix(3.2, 0.9, f.thin * f.silhouette) * inside);
}

// How much light from L crosses the hair above a fiber. Light that comes in at an angle
// crosses more of it. Light hair passes some light on from fiber to fiber; dark hair
// takes it. A shadow map cannot show this hair: its bias is wider than the hair is deep.
fn through_hair(f: Fiber, L: vec3<f32>) -> f32 {
    let path = 1.0 / max(dot(f.shell, L), 0.25);
    let passed = 0.06 + 0.5 * dot(f.albedo, LUMA);
    return mix(passed, 1.0, pow(max(f.buried, 1e-4), path));
}

// The shadow of a directional light. Where the shadow map holds hair just in front of
// the fiber, light passes through a few fibers; deep in the hair or behind the head it
// does not.
fn directional_shadow(
    id: u32,
    P: vec3<f32>,
    N: vec3<f32>,
    view_z: f32,
    frag: vec2<f32>,
    thin: f32,
) -> f32 {
    let light = &view_bindings::lights.directional_lights[id];
    let hard = shadows::fetch_directional_shadow(id, vec4(P, 1.0), N, view_z, frag);
    if hard >= 0.999 {
        return 1.0;
    }
    let cascade_index = shadows::get_cascade_index(id, view_z);
    if cascade_index >= (*light).num_cascades {
        return hard;
    }
    let cascade = &(*light).cascades[cascade_index];
    let offset = (*light).shadow_normal_bias * (*cascade).texel_size * N;
    let local = shadows::world_to_directional_light_local(id, cascade_index, vec4(P + offset, 1.0));
    if local.w == 0.0 {
        return hard;
    }
    // Units of shadow depth per meter toward the light.
    let m = (*cascade).clip_from_world;
    let rate = max(abs(dot(vec3(m[0].z, m[1].z, m[2].z), (*light).direction_to_light)), 1e-6);
    let size = vec2<i32>(textureDimensions(view_bindings::directional_shadow_textures));
    let texel = vec2<i32>(local.xy * vec2<f32>(size));
    let layer = i32((*light).depth_texture_base_index + cascade_index);
    var ahead = 0.0;
    var count = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(texel + vec2(x, y), vec2(0), size - vec2(1));
            @if(NO_ARRAY_TEXTURES_SUPPORT)
            let blocker = textureLoad(view_bindings::directional_shadow_textures, at, 0);
            @if(!NO_ARRAY_TEXTURES_SUPPORT)
            let blocker = textureLoad(view_bindings::directional_shadow_textures, at, layer, 0);
            let meters = (blocker - local.z) / rate;
            if meters > 0.0 {
                ahead += meters;
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return hard;
    }
    let free_path = mix(0.005, 0.018, thin);
    return mix(exp(-(ahead / count) / free_path), 1.0, hard);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var out: FragmentOutput;
    // Before any branch: the levels of the maps follow the screen derivatives.
@if(VERTEX_UVS_A)
    let uv = in.uv;
@if(!VERTEX_UVS_A)
    let uv = vec2(0.5);
@if(VERTEX_UVS_B)
    let strand = strand_at(uv, in.uv_b);
@if(!VERTEX_UVS_B)
    let strand = strand_at(uv, NO_STRAND);
    let color = sample_color(strand);
    let surface = sample_surface(strand);
    let flow = sample_flow(strand);
    // Two random values of the fiber, or their mean where a pixel holds several fibers.
    let fiber = surface.ba;
@if(VERTEX_COLORS)
    let light = in.color.w;
@if(!VERTEX_COLORS)
    let light = 1.0;
    let alpha = strand_coverage(color.a, strand, fiber, light);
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
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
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
    let share = strand_share(strand, P);
    var cut = alpha < hair.cutoff;
@if(HAIR_MULTISAMPLED)
    out.color.a = sharp * covered_samples(strand, share);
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
    let d = flow.xy * 2.0 - 1.0;
    let T = normalize(d.x * across + d.y * along + vec3(1e-7));
    let relief = flow.zw * 2.0 - 1.0;
    let side = select(-1.0, 1.0, front);
    let N = normalize(outward * side * 0.8 + (relief.x * across + relief.y * along) * 0.45);

    // Pigment: the tint, a gradient from the root to the tip and the variation of the
    // fibers. The rank of a fiber decides whether it is gray, along its whole length.
    let lum = max(dot(color.rgb, LUMA), 1e-4) / max(hair.mean, 1e-4);
    let gradient = mix(0.88, 1.0, smoothstep(0.0, 0.35, local.y))
        * mix(1.0, 1.08, smoothstep(0.6, 1.0, local.y));
    let gray = gray_share(fiber, hair.gray.w);
    // Some groups lie deeper in the hair or grew darker.
    let shade = mix(0.93, 1.05, fract(group * 13.71 + 0.37));
    let dyed = hair.pigment.rgb * pow(lum, hair.pigment.w) * gradient * shade;
    let grayed = hair.gray.rgb * lum * mix(0.92, 1.0, local.y);
    // Light hair stays below the white point.
    let albedo = min(mix(dyed, grayed, gray), vec3(0.8));

    // Roughness and tilt vary between groups of strips, between small locks and between
    // fibers, so a highlight breaks up into strands that light up one after another.
    let lock = sample_lock(strand);
    let group_rough = mix(0.82, 1.22, fract(group * 5.37 + 0.13));
    let rough = clamp((0.06 + 0.12 * surface.r) * group_rough * mix(0.85, 1.15, fiber.x), 0.07, 0.2);
    let tilt = 0.035 + 0.045 * fract(group * 3.71 + 0.29) + 0.08 * (fiber.y - 0.667)
        + 0.1 * (lock.y - 0.5);
    let is_orthographic = view_bindings::view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(in.world_position, is_orthographic);
    // Where the fibers of one pixel point in several directions or have several tilts, as
    // at a distance or where strips cross, the reflection widens instead of flickering
    // between them.
    let spread = length(fwidth(T));
    let width = min(sqrt(rough * rough + 0.04 * spread * spread + 0.027 * rank_variance(fiber)), 0.24);
    // Single strands and flyaways are thin. A dense strip is thin only where its fibers
    // thin out, at its sides and its tip.
    let lean = 1.0 - min(local.x, 1.0 - local.x) * 2.0;
    let thin = saturate(strand.fine + 0.3 * pow(lean, 4.0) * (1.0 - strand.fine) + 0.25 * smoothstep(0.75, 1.0, local.y)
        + 0.4 * strand.edge);

    var f: Fiber;
    f.albedo = albedo;
    f.width = width;
    f.tilt = tilt;
    f.gloss = mix(0.3, 1.7, lock.x) * agrees;
    f.T = T;
    f.N = N;
    f.shell = shell;
    f.thin = thin;
    f.silhouette = pow(1.0 - abs(dot(shell, V)), 2.0);
    f.buried = buried;

    // Hair is darker near the scalp, where the strands around it take the light, and
    // the atlas darkens the inside of each lock.
    let root = mix(0.7, 1.0, smoothstep(0.0, 0.02, arc));
    // The occlusion of the atlas only darkens each fiber toward its root.
    let occlusion = mix(1.0, surface.g, 0.35) * root;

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
    let ranges = clustering::unpack_clusterable_object_index_ranges(cluster);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_rect_light_index_offset; i++) {
        let id = clustering::get_clusterable_object_id(i);
        let light = &view_bindings::clustered_lights.data[id];
        let to_light = (*light).position_radius.xyz - P;
        let distance_squared = dot(to_light, to_light);
        let L = to_light * inverseSqrt(max(distance_squared, 1e-8));
        var energy = getDistanceAttenuation(distance_squared, (*light).color_inverse_square_range.w);
        let spot = i >= ranges.first_spot_light_index_offset;
        if spot {
            var spot_dir = vec3((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
            spot_dir.y = sqrt(max(0.0, 1.0 - spot_dir.x * spot_dir.x - spot_dir.z * spot_dir.z));
            if ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
                spot_dir.y = -spot_dir.y;
            }
            let cone = saturate(dot(-spot_dir, L) * (*light).light_custom_data.z + (*light).light_custom_data.w);
            energy *= cone * cone;
        }
        var shadow = 1.0;
        if receives && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            if spot {
                shadow = shadows::fetch_spot_shadow(id, in.world_position, outward, (*light).shadow_map_near_z, in.position.xy);
            } else {
                shadow = shadows::fetch_point_shadow(id, in.world_position, outward, in.position.xy);
            }
            // Fine strands take a softer shadow.
            shadow = mix(shadow, 1.0, 0.4 * thin);
        }
        shadow = min(shadow, through_hair(f, L));
        let E = (*light).color_inverse_square_range.rgb * energy;
        let visible = shadow * volume(f, L);
        direct += E * scatter(f, L, V) * visible;
        reached += dot(E, LUMA) * visible;
        offered += dot(E, LUMA);
    }
    let directional_count = view_bindings::lights.n_directional_lights;
    for (var i = 0u; i < directional_count; i++) {
        let light = &view_bindings::lights.directional_lights[i];
        let L = (*light).direction_to_light;
        var shadow = 1.0;
        if receives && ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow = directional_shadow(i, P, outward, view_z, in.position.xy, thin);
        }
        shadow = min(shadow, through_hair(f, L));
        let E = (*light).color.rgb;
        let visible = shadow * volume(f, L);
        direct += E * scatter(f, L, V) * visible;
        reached += dot(E, LUMA) * visible;
        offered += dot(E, LUMA);
    }

    // Ambient light, darker inside the hair.
    var ambient_occlusion = occlusion * mix(0.45, 1.0, buried);
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    let ssao = textureLoad(screen_space_ambient_occlusion_texture, vec2<i32>(in.position.xy - view_bindings::view.viewport.xy), 0i).r;
    ambient_occlusion = min(ambient_occlusion, ssao);
}
    let n_dot_v = max(dot(N, V), 1e-4);
    let ambient = pbr_ambient::ambient_light(
        in.world_position, N, V, n_dot_v, albedo, vec3(0.0), 1.0, vec3(ambient_occlusion)
    ) + view_bindings::lights.ambient_color.rgb * 0.018 * ambient_occlusion;

    let lit = (direct * mix(1.0, occlusion, 0.55) + ambient) * view_bindings::view.exposure;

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
