// The last vertices are skin samples, not additional degrees of freedom.
// Binding weights include the smooth fade into the ordinary skinned torso.
struct Binding { nodes: vec4<u32>, weights: vec4<f32> }
struct Pose { start: vec4<f32>, end: vec4<f32> }
struct Region { start: u32, stop: u32, skin: u32, decay: f32 }
@group(0) @binding(0) var<uniform> region: Region;
@group(0) @binding(1) var<storage, read> table: array<Binding>;
@group(0) @binding(2) var<storage, read> pose: array<Pose>;
@group(0) @binding(3) var<storage, read_write> state: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> delta: array<vec4<f32>>;

// Damp velocity relative to the moving chest so walking at constant speed
// does not leave a permanent offset. The predictor uses this velocity.
@compute @workgroup_size(64)
fn damp_solid(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = region.start + id.x;
    if i >= region.stop { return; }
    let base = (pose[i].end.xyz - pose[i].start.xyz) * 300.;
    state[i] = vec4<f32>(mix(base, state[i].xyz, region.decay), state[i].w);
}

@compute @workgroup_size(64)
fn embed_skin(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&table) { return; }
    let b = table[id.x];
    let i = region.skin + id.x;
    var x = pose[i].end.xyz;
    for (var k = 0u; k < 4u; k++) {
        let j = b.nodes[k];
        x += b.weights[k] * (state[j].xyz - pose[j].end.xyz);
    }
    state[i] = vec4<f32>(x, state[i].w);
}

// Evaluate proposed motion of the contact surface, including the animated
// base only during prediction. DAT clips the shirt against this trial surface.
// The embedded samples have no independent motion. The reaction on
// the volume is the transpose of the contact gradient (transfer_contact).
fn motion(i: u32, prediction: bool) -> vec3<f32> {
    return select(vec3<f32>(0.), pose[i].end.xyz - pose[i].start.xyz, prediction);
}
fn trial(index: u32, prediction: bool) {
    if index >= arrayLength(&table) { return; }
    let b = table[index];
    let i = region.skin + index;
    var dx = motion(i, prediction);
    for (var k = 0u; k < 4u; k++) {
        let j = b.nodes[k];
        dx += b.weights[k] * (delta[j].xyz - motion(j, prediction));
    }
    delta[i] = vec4<f32>(dx, 0.);
}
@compute @workgroup_size(64)
fn trial_prediction(@builtin(global_invocation_id) id: vec3<u32>) { trial(id.x, true); }
@compute @workgroup_size(64)
fn trial_iteration(@builtin(global_invocation_id) id: vec3<u32>) { trial(id.x, false); }
