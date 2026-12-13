// The depth field and the guide solver only READ the sampled surface.
// Both sides of the torso are rasterized from the current triangles.
// Projecting along the fitted torso Z axis keeps contacts stable at seams.
struct Sample { a:vec4f, b:vec4f }
@group(0) @binding(14) var<storage,read> triangles: array<vec4u>;
@group(0) @binding(15) var<storage,read> skinned: array<Sample>;
@group(0) @binding(16) var<storage,read> history: array<vec4f>;
@group(0) @binding(17) var<storage,read_write> depths: array<atomic<u32>>;

fn pixel(p:vec3f)->vec3f {
    let v=p/frame.clock.y;
    return vec3f((v.xy+vec2f(0.4,0.54))*(f32(frame.shape.y)/0.8),v.z);
}

fn corner(id:u32)->vec3f {
    var p:vec3f;
    if (id & 0x80000000u)!=0u {
        let v=skinned[id & 0x7fffffffu];
        p=mix(v.a.xyz,v.b.xyz,frame.clock.x);
    } else {
        p=history[id+frame.shape.z].xyz;
    }
    return pixel((frame.to_chest*vec4f(p,1.)).xyz);
}

fn det(a:vec2f,b:vec2f)->f32 {return a.x*b.y-a.y*b.x;}

@compute @workgroup_size(64)
fn hair_depth(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=arrayLength(&triangles) {return;}
    let f=triangles[id.x];
    let a=corner(f.x);
    let b=corner(f.y);
    let c=corner(f.z);
    let d=det(b.xy-a.xy,c.xy-a.xy);
    if abs(d)<1.e-6 {return;}
    let lo=vec2i(max(vec2f(0.),floor(min(a.xy,min(b.xy,c.xy)))));
    let hi=vec2i(min(vec2f(f32(frame.shape.y)-1.),ceil(max(a.xy,max(b.xy,c.xy)))));
    for(var y=lo.y;y<=hi.y;y++) {
        for(var x=lo.x;x<=hi.x;x++) {
            let q=vec2f(f32(x),f32(y))+0.5-a.xy;
            let u=det(q,c.xy-a.xy)/d;
            let v=det(b.xy-a.xy,q)/d;
            if u>=-0.001 && v>=-0.001 && u+v<=1.001 {
                let z=clamp(a.z+u*(b.z-a.z)+v*(c.z-a.z),-0.9,0.9);
                let idx=2u*(u32(y)*frame.shape.y+u32(x));
                atomicMax(&depths[idx],bitcast<u32>(1.-z));
                atomicMax(&depths[idx+1u],bitcast<u32>(1.+z));
            }
        }
    }
}

fn collide(p:vec3f,clearance:f32,front:bool)->vec3f {
    var x=p;
    let count=select(1u,8u,frame.shape.y>0u);
    for(var j=0u;j<count;j++){
        let a=frame.capsules[2u*j];
        let axis=frame.capsules[2u*j+1u].xyz-a.xyz;
        let t=clamp(dot(x-a.xyz,axis)/max(dot(axis,axis),1.e-10),0.,1.);
        let diff=x-(a.xyz+t*axis);
        let dist=max(length(diff),1.e-7);
        x+=diff*max(0.,(a.w+clearance)/dist-1.);
    }
    if frame.shape.y==0u {return x;}
    var chest=(frame.to_chest*vec4f(x,1.)).xyz;
    let cell=pixel(chest);
    let n=i32(frame.shape.y);
    let coord=vec2i(floor(cell.xy));
    if any(coord<vec2i(1)) || any(coord>=vec2i(n-1)) {return x;}
    // Keep the side of the fitted lock. During a deep landing the back
    // can move past the chest plane. Its Z sign is not a side identifier.
    var depth=0.;
    // A conservative footprint also covers sub-pixel openings at cloth seams.
    for(var y=coord.y-1;y<=coord.y+1;y++){
        for(var col=coord.x-1;col<=coord.x+1;col++){
            let i=2u*u32(y*n+col)+select(0u,1u,front);
            depth=max(depth,bitcast<f32>(atomicLoad(&depths[i])));
        }
    }
    if depth<=0. {return x;}
    let sign_z=select(-1.,1.,front);
    let surface=(depth-1.)*frame.clock.y;
    chest.z=sign_z*max(sign_z*chest.z,surface+clearance);
    return (frame.torso*vec4f(chest,1.)).xyz;
}

// Process one strand per lane. Its root-to-tip pass bounds extension without
// racing adjacent segments. Each Jelly node can finish independently.
@compute @workgroup_size(64)
fn hair_finish(@builtin(global_invocation_id) id:vec3u) {
    let stride=frame.shape.x;
    let first=id.x*stride;
    if first>=arrayLength(&pos) {return;}
    let dt=frame.clock.z;
    for(var k=0u;k<stride;k++) {
        let i=first+k;
        let r=reference[i];
        let p=pos[i];
        var x=r.xyz;
        if r.w<0.5 {
            x+=limit(trial[i].xyz-r.xyz,frame.motion.z);
            if stride>1u {
                let prev=pos[i-1u].xyz;
                let len=distance(rest[i].xyz,rest[i-1u].xyz);
                x=collide(x,frame.motion.w,rest[i].z>frame.origin.z);
                let diff=x-prev;
                let dist=max(length(diff),1.e-7);
                x=prev+diff*(clamp(dist,len*0.94,len*1.04)/dist);
            }
        }
        if !all(abs(x-r.xyz)<vec3f(1.0)) {
            atomicOr(&fault,1u);
            x=r.xyz;
        }
        // Collision recovery can move a node much further than its dynamic
        // motion. Do not feed a large recovery displacement back as velocity.
        let speed_limit=min(frame.clock.w,length(trial[i].xyz-p.xyz)+0.00025);
        velocity[i]=vec4f(limit(x-p.xyz,speed_limit)/dt,r.w);
        pos[i]=vec4f(x,p.w);
    }
}

struct Embedding { ids:vec4u, weights:vec4f }
@group(0) @binding(18) var<storage,read> hair_points: array<vec4f>;
@group(0) @binding(19) var<storage,read> embedding: array<Embedding>;
@group(0) @binding(20) var<storage,read_write> visible: array<vec4f>;

fn along(a:u32,b:u32,offset:vec3f)->vec3f {
    let t0=normalize(reference[b].xyz-reference[a].xyz);
    let t1=normalize(pos[b].xyz-pos[a].xyz);
    let v=cross(t0,t1);
    // Rotate the radial offset with the backbone. The mesh contains the weave.
    return cross(v,offset)+cross(v,cross(v,offset))/max(1.+dot(t0,t1),0.02);
}

@compute @workgroup_size(64)
fn hair_deform(@builtin(global_invocation_id) id:vec3u) {
    let i=id.x;
    if i>=arrayLength(&hair_points) {return;}
    let bind=embedding[i];
    let base=fitted_point(hair_points[i]);
    let weight=dot(bind.weights,vec4f(1.));
    var p=base;
    if weight>0.00001 {
        var centroid=vec3f(0.);
        for(var k=0u;k<4u;k++){
            let j=bind.ids[k];
            let w=bind.weights[k];
            p+=w*(pos[j].xyz-reference[j].xyz);
            centroid+=w*reference[j].xyz;
        }
        if frame.shape.w>0u {
            let radial=limit(base-centroid/weight,0.04);
            p+=weight*along(bind.ids.x,bind.ids.y,radial);
        }
        p=mix(p,collide(p,0.003,hair_points[i].z>frame.origin.z),min(weight,1.));
    }
    if !all(abs(p-base)<vec3f(1.)) {
        atomicOr(&fault,1u);
        p=base;
    }
    visible[i]=frame.to_mesh*vec4f(p,1.);
    if frame.shape.x==1u && i==0u {
        // The opposite corners of the fitted grid define the volume center.
        let center=(reference[0].xyz+reference[arrayLength(&reference)-1u].xyz)*0.5;
        visible[arrayLength(&hair_points)]=frame.to_mesh*vec4f(center,1.);
    }
}
