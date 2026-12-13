// All solver quantities are in world metres. The same fitted rest frame
// drives the pins, bend reference and visible mesh, including after a seek.
struct Frame {
    head: mat4x4f,
    torso: mat4x4f,
    to_chest: mat4x4f,
    to_mesh: mat4x4f,
    capsules: array<vec4f, 16>,
    motion: vec4f,  // damping factor, omega^2, max offset, collider clearance
    air: vec4f,     // velocity, gravity
    shape: vec4u,   // nodes per strand (1 for solid), field size, trace offset, bundle
    clock: vec4f,   // interpolation, fitted scale, dt, max motion per step
    origin: vec4f,  // fitted chest joint
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage,read> rest: array<vec4f>;
@group(0) @binding(2) var<storage,read_write> pos: array<vec4f>;
@group(0) @binding(3) var<storage,read_write> velocity: array<vec4f>;
@group(0) @binding(4) var<storage,read_write> reference: array<vec4f>;
@group(0) @binding(5) var<storage,read_write> trial: array<vec4f>;
@group(0) @binding(6) var<storage,read_write> inertia: array<vec4f>;
@group(0) @binding(7) var<storage,read_write> gradient: array<vec4f>;
@group(0) @binding(8) var<storage,read_write> scatter_sum: array<vec4u>;
@group(0) @binding(9) var<storage,read> delta: array<vec4f>;
@group(0) @binding(10) var<storage,read> raw: array<vec4f>;
@group(0) @binding(11) var<storage,read_write> last_grad: array<vec4f>;
@group(0) @binding(12) var<storage,read_write> last_update: array<vec4f>;
@group(0) @binding(13) var<storage,read_write> fault: atomic<u32>;
@group(0) @binding(21) var<storage,read> inverse_bound: array<f32>;

fn fitted_point(r:vec4f)->vec3f {
    let a=(frame.head*vec4f(r.xyz,1.)).xyz;
    let b=(frame.torso*vec4f(r.xyz-frame.origin.xyz,1.)).xyz;
    return mix(a,b,max(0.,r.w));
}

fn limit(v:vec3f, maximum:f32) -> vec3f {
    return v * min(1.,maximum / max(length(v),1.e-9));
}

@compute @workgroup_size(64)
fn hair_predict(@builtin(global_invocation_id) id: vec3u) {
    let i=id.x;
    if i>=arrayLength(&rest) {return;}
    let dt=frame.clock.z;
    let r=rest[i];
    let x=fitted_point(r);
    let pin=select(0.,1.,r.w<0.);
    let drift=x-reference[i].xyz;
    reference[i]=vec4f(x,pin);
    var force=vec3f(0.,-frame.air.w,0.);
    if frame.shape.x==1u {
        // The volume uses isotropic drag. Rods use their transverse velocity.
        force+=2.8*(frame.air.xyz-velocity[i].xyz);
    }
    let displacement=mix(drift,velocity[i].xyz*dt,frame.motion.x)+force*dt*dt;
    let y=select(pos[i].xyz+displacement,x,pin>0.5);
    inertia[i]=vec4f(y,pos[i].w);
    trial[i]=vec4f(select(pos[i].xyz+limit(displacement,frame.clock.w),x,pin>0.5),pin);
}

@compute @workgroup_size(64)
fn hair_gradient(@builtin(global_invocation_id) id: vec3u) {
    let i=id.x;
    if i>=arrayLength(&trial) {return;}
    let r=reference[i];
    let y=inertia[i];
    let x=trial[i].xyz;
    let dt=frame.clock.z;
    let g=y.w*((x-y.xyz)/(dt*dt)+frame.motion.y*(x-r.xyz));
    gradient[i]=vec4f(g,r.w);
    scatter_sum[2u*i]=vec4u(0);
    scatter_sum[2u*i+1u]=vec4u(0);
}

@compute @workgroup_size(64)
fn hair_accept(@builtin(global_invocation_id) id: vec3u) {
    let i=id.x;
    if i>=arrayLength(&trial) {return;}
    let prev=pos[i].xyz;
    let cur=trial[i];
    var next=cur.xyz;
    if cur.w<0.5 {
        var proposal=delta[i].xyz;
        if frame.shape.x>1u {
            // Keep the learned step inside the descent region of the
            // quadratic upper bound. This also protects very small graphs.
            let center=-raw[i].xyz*inverse_bound[i];
            proposal=center+limit(proposal-center,0.98*length(center));
        }
        next=prev+limit(cur.xyz-prev+proposal,frame.clock.w);
    }
    last_grad[i]=raw[i];
    last_update[i]=vec4f(next-cur.xyz,0.);
    trial[i]=vec4f(next,cur.w);
}
