// How one fiber scatters light, and how much light crosses the hair around it. Direct lights
// and the light of the surroundings use the same lobes, so a hair has the same brightness
// under a lamp and under a panorama with the same energy.

const TAU: f32 = 6.28318530718;
const LUMA: vec3<f32> = vec3(0.2126, 0.7152, 0.0722);

// The energy of each reflection.
const PRIMARY: f32 = 0.2;
const SECONDARY: f32 = 0.3;
const TRANSMITTED: f32 = 0.22;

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

// The colour that light takes on its way through a fiber: twice across it, or once.
fn stained(albedo: vec3<f32>, cos_d: f32, times: f32) -> vec3<f32> {
    return pow(albedo, vec3(times / max(cos_d, 0.25)));
}

const TWICE: f32 = 0.75;
const ONCE: f32 = 0.42;

// The light that one fiber sends toward V for a unit of light from L. `spread` is the width
// of the light source as the fiber sees it along its length, in radians.
fn scatter(f: Fiber, L: vec3<f32>, V: vec3<f32>, spread: f32) -> vec3<f32> {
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
    let width = sqrt(f.width * f.width + spread * spread);

    // The primary reflection: white and narrow, toward the root.
    let fresnel = cuticle(sqrt(saturate(0.5 + 0.5 * dot(L, V))));
    let primary = gaussian(width, sum + 2.0 * f.tilt) * PRIMARY * cos_half_phi * fresnel;

    // The secondary reflection: light that crosses the fiber twice, so it takes its
    // colour. Broader and toward the tip.
    let glint = cos_half_phi * cos_half_phi;
    let secondary = gaussian(width * 2.4, sum - 3.0 * f.tilt)
        * (0.05 + 0.25 * glint * glint) * SECONDARY * stained(f.albedo, cos_d, TWICE);

    // Transmission: light that crosses the fiber once, strongest with the light behind
    // it, only where the hair is thin.
    let behind = exp(-3.4 * (1.0 + cos_phi));
    let through = gaussian(width * 0.6, sum - f.tilt) * behind * TRANSMITTED
        * stained(f.albedo, cos_d, ONCE) * f.thin;

    // Light scattered many times inside the hair, without a direction along the fiber.
    let wrap = saturate((dot(toward_view(f, V, sin_o), L) + 0.55) / 1.55);
    let diffuse = f.albedo * (mix(wrap, cos_i, 0.4) * 0.75 / 3.14159265);

    return ((primary + secondary) * f.gloss + through) * cos_i + diffuse;
}

// The middle of the directions from which light comes back after many bounces.
fn toward_view(f: Fiber, V: vec3<f32>, sin_o: f32) -> vec3<f32> {
    return normalize(V - f.T * sin_o + f.N * 0.35);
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
    return mix(passed_on(f), 1.0, pow(max(f.buried, 1e-4), path));
}

// The share of light that goes on from fiber to fiber inside the hair.
fn passed_on(f: Fiber) -> f32 {
    return 0.13 + 0.45 * dot(f.albedo, LUMA);
}
