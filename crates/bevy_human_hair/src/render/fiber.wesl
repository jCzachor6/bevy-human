// How one fiber scatters light, and how much light crosses the hair around it. Direct lights
// and the light of the surroundings use the same lobes, so a hair has the same brightness
// under a lamp and under a panorama with the same energy.

const TAU: f32 = 6.28318530718;
const LUMA: vec3<f32> = vec3(0.2126, 0.7152, 0.0722);

// The energy of each reflection.
const PRIMARY: f32 = 0.2;
const SECONDARY: f32 = 0.5;
const TRANSMITTED: f32 = 0.22;
// The share of light that hair scatters many times and sends back like a matt surface.
const MATT: f32 = 0.6;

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

// How much lighter than the mean a hair is at a distance from its root: new hair is dark, and sun
// and wear bleach the ends of long hair. The same function as `look::grown`.
fn grown(arc: f32, length: f32) -> f32 {
    let long = smoothstep(0.03, 0.15, length);
    let root = mix(mix(0.85, 0.45, long), mix(1.02, 0.9, long), smoothstep(0.0, min(0.06, 0.4 * length), arc));
    return root * mix(1.0, 1.42, smoothstep(0.04, 0.28, arc));
}

// The colour of a fiber that is `more` times as bright as the mean one. Pigment takes light by its
// amount: more of the same pigment is darker and richer, less of it lighter and paler. The same
// function as `look::pigmented`.
fn pigmented(base: vec3<f32>, more: f32) -> vec3<f32> {
    let amount = 1.0 + log(more) / log(clamp(dot(base, LUMA), 1e-3, 0.35));
    return pow(base, vec3(clamp(amount, 0.4, 2.5)));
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

    // Light scattered many times inside the hair, without a direction along the fiber: a lock is
    // bright on the side that faces the lamp.
    let wrap = saturate((dot(normalize(0.7 * f.N + 0.6 * f.shell), L) + 0.25) / 1.25);
    let diffuse = f.albedo * (mix(wrap, cos_i, 0.25) * MATT / 3.14159265);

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
    return mix(passed_on(f), 1.0, pow(max(f.buried, 1e-4), path));
}

// The share of light that goes on from fiber to fiber inside the hair.
fn passed_on(f: Fiber) -> f32 {
    return 0.19 + 0.42 * dot(f.albedo, LUMA);
}

// The colour of light of which the share `open` reaches a fiber: the rest of it came through other
// fibers, and took their colour. So the depths of brown or red hair are warm and not gray.
fn seeped(f: Fiber, open: f32) -> vec3<f32> {
    let pigment = sqrt(f.albedo / max(dot(f.albedo, LUMA), 1e-4));
    return open * mix(pigment, vec3(1.0), saturate(open));
}
