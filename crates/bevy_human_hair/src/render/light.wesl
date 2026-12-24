// The light that arrives at a fiber: through the shadow maps of every kind of light, from
// rectangular lights, and from the surroundings of the view.
import bevy_pbr::render::{
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    shadows,
    pbr_lighting,
    clustered_forward::ClusterableObjectIndexRanges,
};
import bevy_render::maths::orthonormalize;
import bevy_human_hair::render::fiber::{
    Fiber, scatter, volume, through_hair, passed_on, seeped, cuticle, stained,
    LUMA, PRIMARY, SECONDARY, TRANSMITTED, MATT, TWICE, ONCE,
};

@if(ENVIRONMENT_MAP) import bevy_pbr::light_probe::environment_map;
@if(IRRADIANCE_VOLUME) import bevy_pbr::light_probe::irradiance_volume;
@if(CONTACT_SHADOWS && DEPTH_PREPASS) import bevy_pbr::render::pbr_functions::calculate_contact_shadow;

// The shadow of a surface that is `hard`, where the blocker lies `depth` meters before the
// fiber: a few fibers let the light pass, a head does not.
fn softened(hard: f32, depth: f32, thin: f32) -> f32 {
    return mix(exp(-depth / mix(0.005, 0.018, thin)), 1.0, hard);
}

// One texel of the shadow maps of the directional and the spot lights.
fn blocker(texel: vec2<i32>, layer: i32) -> f32 {
    @if(NO_ARRAY_TEXTURES_SUPPORT)
    return textureLoad(view_bindings::directional_shadow_textures, texel, 0);
    @if(!NO_ARRAY_TEXTURES_SUPPORT)
    return textureLoad(view_bindings::directional_shadow_textures, texel, layer, 0);
}

// The shadow of a directional light.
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
            let meters = (blocker(at, layer) - local.z) / rate;
            if meters > 0.0 {
                ahead += meters;
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return hard;
    }
    return softened(hard, ahead / count, thin);
}

// The direction in which a spot light shines.
fn spot_direction(id: u32) -> vec3<f32> {
    let light = &view_bindings::clustered_lights.data[id];
    let xz = (*light).light_custom_data.xy;
    let y = sqrt(max(0.0, 1.0 - dot(xz, xz)));
    let down = ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u;
    return vec3(xz.x, select(y, -y, down), xz.y);
}

// The shadow of a spot light. Its map lies beside those of the directional lights.
fn spot_shadow(id: u32, P: vec3<f32>, N: vec3<f32>, frag: vec2<f32>, thin: f32) -> f32 {
    let light = &view_bindings::clustered_lights.data[id];
    let near = (*light).shadow_map_near_z;
    let hard = shadows::fetch_spot_shadow(id, vec4(P, 1.0), N, near, frag);
    if hard >= 0.999 {
        return 1.0;
    }
    // The place on the map, as `fetch_spot_shadow` finds it.
    let local = (P - (*light).position_radius.xyz) * orthonormalize(-spot_direction(id));
    let away = max(-local.z, 1e-4);
    let uv = local.xy / ((*light).spot_light_tan_angle * away) * vec2(0.5, -0.5) + vec2(0.5);
    let size = vec2<i32>(textureDimensions(view_bindings::directional_shadow_textures));
    let texel = vec2<i32>(uv * vec2<f32>(size));
    let layer = i32(id) + view_bindings::lights.spot_light_shadowmap_offset;
    var ahead = 0.0;
    var count = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(texel + vec2(x, y), vec2(0), size - vec2(1));
            let meters = away - near / max(blocker(at, layer), 1e-6);
            if meters > 0.0 {
                ahead += meters;
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return hard;
    }
    return softened(hard, ahead / count, thin);
}

// The shadow of a point light.
fn point_shadow(id: u32, P: vec3<f32>, N: vec3<f32>, frag: vec2<f32>, thin: f32) -> f32 {
    let hard = shadows::fetch_point_shadow(id, vec4(P, 1.0), N, frag);
    if hard >= 0.999 {
        return 1.0;
    }
    @if(PCSS_SAMPLERS_AVAILABLE && !NO_CUBE_ARRAY_TEXTURES_SUPPORT && !WEBGL2) {
        let light = &view_bindings::clustered_lights.data[id];
        let way = P - (*light).position_radius.xyz;
        let depth = textureSampleLevel(
            view_bindings::point_shadow_textures,
            view_bindings::point_shadow_textures_linear_sampler,
            way * vec3(1.0, 1.0, -1.0),
            i32(id),
            0i,
        );
        // The inverse of the projection of the map gives the distance along the largest axis.
        let c = (*light).light_custom_data;
        let near = abs(c.z - depth * c.w) / max(abs(c.x - depth * c.y), 1e-6);
        let axis = max(abs(way.x), max(abs(way.y), abs(way.z)));
        return softened(hard, max(axis - near, 0.0), thin);
    }
    return hard;
}

// The shadow of the locks just in front of a fiber, which are nearer than the bias of a
// shadow map. Light finds a way between the fibers of a lock, so it is never black.
fn contact_shadow(P: vec3<f32>, frag: vec2<f32>, L: vec3<f32>, thin: f32) -> f32 {
    @if(CONTACT_SHADOWS && DEPTH_PREPASS) {
        let steps = view_bindings::contact_shadows_settings.linear_steps;
        if steps > 0u {
            return mix(calculate_contact_shadow(P, frag, L, steps), 1.0, 0.35 + 0.5 * thin);
        }
    }
    return 1.0;
}

// The solid angle of a triangle from the origin (Van Oosterom and Strackee).
fn solid_angle(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> f32 {
    let la = length(a);
    let lb = length(b);
    let lc = length(c);
    let above = abs(dot(a, cross(b, c)));
    let below = la * lb * lc + dot(a, b) * lc + dot(a, c) * lb + dot(b, c) * la;
    return 2.0 * atan2(above, below);
}

struct Surroundings {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
}

@if(ENVIRONMENT_MAP)
fn from_direction(d: vec3<f32>, roughness: f32) -> pbr_lighting::LayerLightingInput {
    var layer: pbr_lighting::LayerLightingInput;
    layer.N = d;
    layer.R = d;
    layer.NdotV = 1.0;
    layer.perceptual_roughness = roughness;
    // Bevy bends the reflection of a rough surface to its normal. These directions are exact.
    layer.roughness = 0.0;
    return layer;
}

// The light of the surroundings that one fiber sends toward V: the integrals of the lobes of
// `scatter`, with the environment map of the view, its reflection probes and its irradiance
// volumes.
fn surroundings(
    f: Fiber,
    V: vec3<f32>,
    P: vec3<f32>,
    ranges: ptr<function, ClusterableObjectIndexRanges>,
) -> Surroundings {
    var out: Surroundings;
    let sin_o = clamp(dot(V, f.T), -1.0, 1.0);
    // The hair scatters the light like a matt surface that faces the way of its lock.
    let facing = normalize(0.7 * f.shell + 0.6 * f.N + 0.2 * V);
    let open = seeped(f, mix(passed_on(f), 1.0, pow(max(f.buried, 1e-4), 1.4)));
    // Around a fiber lie others, which take much of the light that comes from everywhere. On dark
    // hair the white reflection is most of what the eye sees.
    let bright = PRIMARY * mix(1.5, 0.55, smoothstep(0.004, 0.05, dot(f.albedo, LUMA)));
    var known = false;
    @if(IRRADIANCE_VOLUME) {
        let light = irradiance_volume::irradiance_volume_light(P, facing, ranges);
        out.diffuse = f.albedo * open * light * MATT;
        known = true;
        // Without an environment map the reflections show the same soft light. The numbers are
        // the shares of the two lobes outside the hair.
        @if(!ENVIRONMENT_MAP)
        out.specular = light * (vec3(0.014) + 0.28 * stained(f.albedo, 1.0, TWICE))
            * open * f.gloss;
    }
    @if(ENVIRONMENT_MAP) {
        if !known {
            let light = environment_map::compute_radiances(from_direction(facing, 1.0), ranges, P, false);
            out.diffuse = f.albedo * open * light.irradiance * MATT;
        }
        // The reflections of a fiber lie on a cone around it. Three samples cover the part of
        // the cone that is outside the hair: toward the viewer and 70 degrees to each side.
        // The last two numbers are the shares of the two lobes around each sample.
        let ahead = normalize(V - f.T * sin_o + f.N * 1e-4);
        let beside = cross(f.T, ahead);
        let sin_i = clamp(-sin_o - 2.0 * f.tilt, -0.98, 0.98);
        let cos_i = sqrt(1.0 - sin_i * sin_i);
        let cos_o = sqrt(max(1.0 - sin_o * sin_o, 1e-4));
        let twice = stained(f.albedo, cos_o, TWICE);
        var sides = array<vec4<f32>, 3>(
            vec4(1.0, 0.0, 1.203, 0.35),
            vec4(0.342, 0.94, 0.985, 0.203),
            vec4(0.342, -0.94, 0.985, 0.203),
        );
        for (var i = 0; i < 3; i++) {
            let side = sides[i];
            let L = f.T * sin_i + (ahead * side.x + beside * side.y) * cos_i;
            let light = environment_map::compute_radiances(from_direction(L, 0.5), ranges, P, true);
            let fresnel = cuticle(sqrt(saturate(0.5 + 0.5 * dot(L, V))));
            let share = vec3(bright * side.z * fresnel) + SECONDARY * side.w * twice;
            out.specular += light.radiance * share * seeped(f, volume(f, L) * through_hair(f, L))
                * (cos_i * f.gloss);
        }
        // Bright surroundings behind a thin edge shine through it.
        if f.thin > 0.01 {
            let sin_t = clamp(-sin_o + f.tilt, -0.98, 0.98);
            let cos_t = sqrt(1.0 - sin_t * sin_t);
            let L = f.T * sin_t - ahead * cos_t;
            let light = environment_map::compute_radiances(from_direction(L, 0.5), ranges, P, true);
            out.specular += light.radiance * stained(f.albedo, cos_o, ONCE)
                * (1.42 * TRANSMITTED * cos_t * f.thin * volume(f, L) * through_hair(f, L));
        }
    }
    return out;
}

// The light of a rectangular light. Its lobes are as wide as the light is long along the
// fiber.
@if(AREA_LIGHT_LUTS)
fn rect_light(id: u32, f: Fiber, V: vec3<f32>, P: vec3<f32>) -> vec3<f32> {
    let light = pbr_lighting::unpack_clustered_rect_light(id);
    let to_light = light.position - P;
    if dot(cross(light.up, light.right), to_light) >= 0.0 {
        return vec3(0.0);
    }
    let half_width = light.right * light.width * 0.5;
    let half_height = light.up * light.height * 0.5;
    let a = to_light - half_width - half_height;
    let b = to_light + half_width - half_height;
    let c = to_light + half_width + half_height;
    let d = to_light - half_width + half_height;
    let angle = solid_angle(a, b, c) + solid_angle(a, c, d);
    let square = max(dot(to_light, to_light), 1e-6);
    let L = to_light * inverseSqrt(square);
    // A box has the deviation of its half length over the root of three.
    let along = abs(dot(half_width, f.T)) + abs(dot(half_height, f.T));
    let spread = min(along * inverseSqrt(3.0 * square), 0.6);
    let falloff = pbr_lighting::getRangeFalloff(square, 1.0 / max(light.range * light.range, 1e-4));
    return light.color.rgb * scatter(f, L, V, spread) * seeped(f, volume(f, L) * through_hair(f, L))
        * (angle * falloff);
}
