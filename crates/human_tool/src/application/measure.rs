//! Headless timing of the build stages. A measurement is not a correctness check.
use crate::{
    ToolResult,
    ports::{ClipSource, HumanResolver, MaterialSource, RecipeReader},
    reports::{MeasureReport, StageTiming},
    requests::MeasureRequest,
};
use human_assets::{
    codec::baked::{decode_baked, encode_baked},
    export::{body_material, glb::write_glb},
};
use human_core::{
    animation::adapt_clip,
    export::{bake_clip, export_human},
    geometry::RenderGeometry,
    recipe::RootMotion,
    rig::skin_render_geometry_with_matrices,
};
use std::time::Instant;

/// Clip that is measured when the recipe has a rig but no clip.
const DEFAULT_CLIP: &str = "ual.core/animations/in_place/Walk_Loop";

fn timing(name: &str, mut samples: Vec<f64>) -> StageTiming {
    samples.sort_by(f64::total_cmp);
    // Nearest-rank percentile.
    let rank = |fraction: f64| {
        let index = (fraction * samples.len() as f64).ceil() as usize;
        samples[index.clamp(1, samples.len()) - 1]
    };
    StageTiming {
        stage: name.to_owned(),
        runs: samples.len(),
        median_ms: rank(0.5),
        p95_ms: rank(0.95),
        max_ms: samples[samples.len() - 1],
    }
}

fn repeat<T>(
    name: &str,
    runs: usize,
    stages: &mut Vec<StageTiming>,
    mut work: impl FnMut(usize) -> ToolResult<T>,
) -> ToolResult<T> {
    let mut samples = Vec::with_capacity(runs);
    let mut last = None;
    for run in 0..runs {
        let started = Instant::now();
        let value = std::hint::black_box(work(run)?);
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        last = Some(value);
    }
    stages.push(timing(name, samples));
    Ok(last.expect("at least one run"))
}

/// Time each stage of one recipe. The first resolve is reported alone, because it reads
/// files that the operating system does not have in memory yet.
pub fn measure(
    request: &MeasureRequest,
    recipes: &impl RecipeReader,
    resolver: &impl HumanResolver,
) -> ToolResult<MeasureReport> {
    let runs = request.runs.max(1);
    let mut stages = Vec::new();
    let started = Instant::now();
    let first = super::prepare(&request.build, recipes, resolver)?;
    let first_resolve_ms = started.elapsed().as_secs_f64() * 1000.0;
    drop(first);
    let prepared = repeat("resolve", runs.min(10), &mut stages, |_| {
        super::prepare(&request.build, recipes, resolver)
    })?;
    let resolved = &prepared.human;
    let generated = repeat("generate", runs, &mut stages, |_| {
        super::generate_human(resolved)
    })?;
    let notices = prepared.clips.notices()?;
    let human = repeat("export_model", runs, &mut stages, |_| {
        Ok(export_human(
            resolved,
            &generated,
            body_material(resolved),
            notices.clone(),
        )?)
    })?;
    let baked = repeat("bake_encode", runs, &mut stages, |_| {
        Ok(encode_baked(&human)?)
    })?;
    repeat("bake_decode", runs, &mut stages, |_| {
        Ok(decode_baked(&baked, &Default::default())?)
    })?;
    let recipe = resolved.recipe.recipe();
    // The material of the body. A painted skin is painted here: this stage has the
    // time of all its programs. It is the longest stage, so it has few runs.
    let body = repeat("body_material", runs.min(3), &mut stages, |_| {
        let mut mesh = human.meshes[0].clone();
        prepared
            .clips
            .material(resolved, &mut mesh, Some(&recipe.surface))
    })?;
    // The material of each other surface. The images of the face parts are painted here.
    let mut materials = repeat("materials", runs.min(10), &mut stages, |_| {
        human.meshes[1..]
            .iter()
            .map(|mesh| prepared.clips.material(resolved, &mut mesh.clone(), None))
            .collect::<ToolResult<Vec<_>>>()
    })?;
    materials.insert(0, body);
    let mut clip_name = None;
    let mut clips = Vec::new();
    if let (Some(fitted), Some(rig), Some(export_rig)) = (&generated.rig, &resolved.rig, &human.rig)
    {
        let source = match resolved.clip.as_deref() {
            Some(clip) => clip.clone(),
            None => prepared.clips.clip(&DEFAULT_CLIP.parse()?)?,
        };
        let adapted = repeat("adapt_clip", runs, &mut stages, |_| {
            Ok(adapt_clip(&rig.profile, &source, fitted)?)
        })?;
        clip_name = Some(format!("{} ({} keys)", source.id, adapted.samples.len()));
        let baked_clip = bake_clip(&adapted, RootMotion::InPlace);
        let rest: Vec<RenderGeometry> = human
            .meshes
            .iter()
            .map(|mesh| RenderGeometry {
                positions: mesh.positions.clone(),
                normals: mesh.normals.clone(),
                ..Default::default()
            })
            .collect();
        // One frame of the complete-weight path: sample, joint matrices, all surfaces.
        repeat("cpu_full_frame", runs, &mut stages, |run| {
            let time = baked_clip.duration * (run as f32 + 0.5) / runs as f32;
            let mut locals = export_rig.pose_local.clone();
            for (local, sample) in locals.iter_mut().zip(baked_clip.sample(time)) {
                *local = sample;
            }
            let matrices = export_rig.joint_matrices(&locals)?;
            let mut vertices = 0;
            for (geometry, mesh) in rest.iter().zip(&human.meshes) {
                vertices += skin_render_geometry_with_matrices(geometry, &mesh.weights, &matrices)?
                    .positions
                    .len();
            }
            Ok(vertices)
        })?;
        clips.push(baked_clip);
    }
    let (glb, _) = repeat("glb_write", runs.min(10), &mut stages, |_| {
        Ok(write_glb(&human, &materials, &clips)?)
    })?;
    Ok(MeasureReport {
        recipe: request.build.recipe.clone(),
        build_key: human.identity.build_key,
        vertices: human.meshes.iter().map(|m| m.positions.len()).sum(),
        triangles: human.meshes.iter().map(|m| m.indices.len() / 3).sum(),
        meshes: human.meshes.len(),
        joints: human.rig.as_ref().map_or(0, |rig| rig.names.len()),
        influences: human
            .meshes
            .iter()
            .flat_map(|m| &m.weights)
            .map(Vec::len)
            .sum(),
        clip: clip_name,
        baked_bytes: baked.len(),
        glb_bytes: glb.len(),
        first_resolve_ms,
        stages,
        optimized: !cfg!(debug_assertions),
    })
}
