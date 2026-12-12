// Adapt Bevy's two pose samples to the fixed-step tinyNeDO pin and capsule inputs.
struct Pair { start: vec4<f32>, end: vec4<f32> }
struct Capsule { a: vec4<f32>, b: vec4<f32>, velocity: vec4<f32> }
struct CapsuleSet { header: vec4<u32>, items: array<Capsule, 32> }
@group(0) @binding(0) var<uniform> shape: vec4<u32>;
@group(0) @binding(1) var<storage, read> position: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> targets: array<Pair>;
@group(0) @binding(3) var<storage, read> poses: array<Pair>;
@group(0) @binding(4) var<uniform> clock: vec4<f32>;
@group(0) @binding(5) var<uniform> step: vec4<u32>;
@group(0) @binding(6) var<storage, read_write> pins: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> capsules: CapsuleSet;
@group(0) @binding(8) var<storage, read_write> fault: atomic<u32>;

@compute @workgroup_size(64)
fn interpolate(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= shape.x + 4u { return; }
    let pose = poses[i];
    let alpha = clamp(clock.x + f32(step.x) * clock.y, 0., 1.);
    let dest = mix(pose.start, pose.end, alpha);
    targets[i] = Pair(targets[i].end, dest);
    if i < shape.x { pins[i] = vec4<f32>(dest.xyz, 1.); }
}

@compute @workgroup_size(2)
fn fit_capsules(@builtin(local_invocation_index) i: u32) {
    let a = targets[shape.x + 2u * i];
    let b = targets[shape.x + 2u * i + 1u];
    let velocity = ((a.end.xyz - a.start.xyz) + (b.end.xyz - b.start.xyz)) * 150.;
    if i == 0u { capsules.header = vec4<u32>(2u, 0u, 0u, 0u); }
    capsules.items[i] = Capsule(a.end, vec4<f32>(b.end.xyz, 0.), vec4<f32>(velocity, 0.));
}

@compute @workgroup_size(64)
fn check_positions(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= shape.x { return; }
    if !all(abs(position[id.x].xyz) < vec3<f32>(1e15)) { atomicOr(&fault, 1u); }
}
