//! Build outputs: the native baked file and GLB.
use crate::{
    ToolError, ToolResult,
    ports::{ClipSource, HumanResolver, MaterialSource, PreparedHuman, RecipeReader},
    reports::{Artifact, BakeReport, BakedRigReport, GlbReport},
    requests::{BuildRequest, ClipSelection, ExportRequest},
};
use human_assets::{
    codec::baked::{PREBUILT_VERSION, encode_prebuilt},
    export::{body_material, glb::write_glb},
    generate::{Assembled, assemble},
};
use human_core::{
    animation::{ANIMATION_ADAPTER_VERSION, ClipVariant, SourceClip, adapt_clip},
    export::{BakedClip, ExportHuman, bake_clip, export_human},
    outline::Outline,
    recipe::RootMotion,
};

fn build_export<C: MaterialSource>(
    prepared: &PreparedHuman<C>,
) -> ToolResult<(Assembled, ExportHuman)> {
    let built = assemble(&prepared.human, None)?;
    let human = export_human(
        &prepared.human,
        &built.generated,
        body_material(&prepared.human),
        prepared.clips.notices()?,
    )?;
    Ok((built, human))
}

/// Encode the complete build result: all weights, the fitted rig, and the source lock.
pub fn bake(
    request: &BuildRequest,
    recipes: &impl RecipeReader,
    resolver: &impl HumanResolver,
) -> ToolResult<Artifact<BakeReport>> {
    let prepared = super::prepare(request, recipes, resolver)?;
    let (built, human) = build_export(&prepared)?;
    let bytes = encode_prebuilt(
        &prepared.human,
        &built.generated,
        built.hair.as_deref(),
        &human,
    )?;
    let lists = || human.meshes.iter().flat_map(|mesh| &mesh.weights);
    let report = BakeReport {
        recipe: request.recipe.clone(),
        artifact_version: PREBUILT_VERSION,
        bytes: bytes.len(),
        build_key: human.identity.build_key,
        meshes: human.meshes.len(),
        vertices: human.meshes.iter().map(|m| m.positions.len()).sum(),
        triangles: human.meshes.iter().map(|m| m.indices.len() / 3).sum(),
        rig: human.rig.as_ref().map(|rig| BakedRigReport {
            id: rig.asset.clone(),
            signature: rig.signature,
            joints: rig.names.len(),
            influences: lists().map(Vec::len).sum(),
            max_influences: lists().map(Vec::len).max().unwrap_or(0),
        }),
        packages: human.identity.packages.clone(),
        notices: human.identity.notices.len(),
    };
    Ok(Artifact { bytes, report })
}

/// Without an explicit policy, a clip keeps what its source variant contains.
fn default_policy(variant: ClipVariant) -> RootMotion {
    match variant {
        ClipVariant::InPlace => RootMotion::InPlace,
        ClipVariant::RootMotion => RootMotion::Preserve,
    }
}

/// Write a static GLB, or a GLB with a four-influence skin and the selected adapted clips.
pub fn export_glb(
    request: &ExportRequest,
    recipes: &impl RecipeReader,
    resolver: &impl HumanResolver,
) -> ToolResult<Artifact<GlbReport>> {
    let prepared = super::prepare(&request.build, recipes, resolver)?;
    let resolved = &prepared.human;
    let (built, mut human) = build_export(&prepared)?;
    let recipe = resolved.recipe.recipe();
    let mut clips: Vec<BakedClip> = Vec::new();
    let wants_clips = request.clips != ClipSelection::Recipe;
    if request.static_mesh {
        human = human.into_static()?;
    } else if let Some(fitted) = built.generated.rig.as_ref() {
        let profile = &resolved
            .rig
            .as_ref()
            .ok_or(ToolError::MissingRigProfile)?
            .profile;
        let outline = Outline::of(&built.generated);
        // The recipe clip keeps the recipe policy in each kind of selection.
        let recipe_clip = recipe.pose.animation.as_ref();
        let mut add = |clip: &SourceClip| -> ToolResult<()> {
            let recipe_policy = recipe_clip
                .filter(|animation| animation.asset == clip.id)
                .map(|animation| animation.root_motion);
            let policy = request
                .root_motion
                .or(recipe_policy)
                .unwrap_or_else(|| default_policy(clip.variant));
            let mut adapted = adapt_clip(profile, clip, fitted)?;
            if let Some(outline) = &outline {
                adapted.clear_arms(outline);
            }
            clips.push(bake_clip(&adapted, policy));
            Ok(())
        };
        match &request.clips {
            ClipSelection::Recipe => {
                if let Some(clip) = resolved.clip.as_deref() {
                    add(clip)?;
                }
            }
            ClipSelection::Listed(ids) => {
                for id in ids {
                    add(&prepared.clips.clip(id)?)?;
                }
            }
            ClipSelection::All => {
                for variant in [ClipVariant::InPlace, ClipVariant::RootMotion] {
                    for clip in prepared.clips.clips(variant)? {
                        add(&clip?)?;
                    }
                }
            }
        }
    } else if wants_clips {
        return Err(ToolError::ClipsNeedRig);
    }
    let materials = human
        .meshes
        .iter()
        .enumerate()
        .map(|(index, mesh)| {
            prepared.clips.material(
                &prepared.human,
                &mesh.material,
                (index == 0).then_some(&recipe.surface),
            )
        })
        .collect::<ToolResult<Vec<_>>>()?;
    let (bytes, summary) = write_glb(&human, &materials, &clips)?;
    Ok(Artifact {
        bytes,
        report: GlbReport {
            recipe: request.build.recipe.clone(),
            summary,
            build_key: human.identity.build_key,
            root_motion: clips.iter().map(|clip| clip.root_motion).collect(),
            adapter_version: ANIMATION_ADAPTER_VERSION,
        },
    })
}
