//! Prepare a whole visual set from the fitted rest products and the maps of
//! this generation. There is deliberately no recipe resolver or painter here.
mod archive;
mod atlas;
use super::*;
use crate::{HumanHiddenParts, HumanLodShadows, registry::BuiltBody};
pub(super) use archive::Archive;
use human_core::{
    build::GeneratedHuman,
    geometry::Bounds,
    lod::{REDUCTION_VERSION, ReducedSurface, SurfaceKind, reduce},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spec {
    pub level: Level,
    pub proxy: bool,
    pub split: bool,
    hidden: Vec<HumanPart>,
}

impl Spec {
    pub fn new(world: &World, root: Entity, level: Level) -> Self {
        let mask = world.get::<HumanHiddenParts>(root);
        let proxy = match world
            .get::<HumanLodShadows>(root)
            .copied()
            .unwrap_or_default()
        {
            HumanLodShadows::Automatic => level == Level::L2,
            HumanLodShadows::Proxy => true,
            _ => false,
        };
        let hidden = if level == Level::L3 {
            mask.into_iter().flat_map(|m| m.iter().cloned()).collect()
        } else {
            Vec::new()
        };
        Self {
            level,
            proxy,
            split: mask.is_some() && level != Level::L0,
            hidden,
        }
    }
}

pub(super) struct Source(pub Vec<Input>);

pub(super) struct Input {
    part: HumanPart,
    paint: PaintKey,
    fit: ContentDigest,
    indices: ContentDigest,
    archive: Arc<Archive>,
    overrides: Option<Surface>,
    look: Option<bevy_human_hair::HairLook>,
    dress: Option<GarmentLook>,
    kind: SurfaceKind,
}

impl Input {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        part: HumanPart,
        paint: PaintKey,
        fit: ContentDigest,
        geometry: &RenderGeometry,
        archive: Arc<Archive>,
        overrides: Option<Surface>,
        look: Option<bevy_human_hair::HairLook>,
        dress: Option<GarmentLook>,
        recipe: &human_core::HumanRecipe,
    ) -> Self {
        let kind = match &part {
            HumanPart::Body
                if recipe.model.as_str() == human_core::profile::hm08::MODEL
                    && recipe.geometry.proxy.is_none() =>
            {
                SurfaceKind::Hm08Body
            }
            HumanPart::Body => SurfaceKind::Body,
            HumanPart::Hair | HumanPart::Beard => SurfaceKind::Garment,
            HumanPart::Attachment(_) => match FaceKind::from_material(&paint.id) {
                Some(kind) => SurfaceKind::Face(kind),
                None => SurfaceKind::Garment,
            },
        };
        let indices = ContentDigest::of(
            &geometry
                .indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        Self {
            part,
            paint,
            fit,
            indices,
            archive,
            overrides,
            look,
            dress,
            kind,
        }
    }

    fn opaque(&self) -> bool {
        let m = &self.archive.material;
        !m.alpha_blend
            && m.alpha_cutoff.is_none()
            && m.color_srgba[3] >= 1.
            && self
                .overrides
                .as_ref()
                .is_none_or(|o| o.tint_srgba[3] >= 1.)
    }
}

impl RenderCache {
    pub(crate) fn enable_detail(&mut self) {
        self.archives = Some(Arc::new(Cache::new(0)));
    }
}

impl Prepared {
    /// The pixels of each fiber atlas in the main memory, from which every level takes its
    /// images. The hair and the beard can share one.
    pub(super) fn fibers(&self) -> Vec<&Arc<bevy_human_hair::FiberImages>> {
        let inputs = self.source.iter().flat_map(|source| &source.0);
        let archived = inputs.filter_map(|input| input.archive.fibers());
        let hair = self.surfaces.iter().filter_map(|s| s.paint.hair.as_ref());
        let mut all: Vec<_> = archived.chain(hair.map(|hair| hair.atlas())).collect();
        all.sort_by_key(|atlas| Arc::as_ptr(atlas));
        all.dedup_by(|a, b| Arc::ptr_eq(a, b));
        all
    }

    pub fn has_source(&self) -> bool {
        self.source.is_some()
    }

    pub fn source_only(&self) -> Self {
        Self {
            source: self.source.clone(),
            times: HumanBuildTimes::default(),
            binds: self.binds.clone(),
            spec: Spec::default(),
            surfaces: Vec::new(),
            #[cfg(feature = "cloth-motion")]
            cloth: None,
        }
    }

    pub fn counts(&self) -> (usize, usize, Option<Bounds>) {
        let mut vertices = 0;
        let mut triangles = 0;
        let mut bounds: Option<Bounds> = None;
        for surface in self.surfaces.iter().filter(|s| !s.proxy) {
            vertices += surface.mesh.vertices;
            triangles += surface.mesh.triangles;
            if let Some(b) = surface.mesh.bounds {
                bounds = Some(bounds.map_or(b, |a| Bounds {
                    min: a.min.min(b.min),
                    max: a.max.max(b.max),
                }));
            }
        }
        (vertices, triangles, bounds)
    }
}

struct Builder<'a> {
    inputs: &'a [Input],
    generated: &'a GeneratedHuman,
    /// The guides and the strips of the hair and the beard.
    hair: &'a human_assets::generate::HairBuilds,
    cache: &'a RenderCache,
    skinning: Option<Skinning>,
    spec: &'a Spec,
}

impl Builder<'_> {
    fn original(&self, i: usize) -> (&RenderGeometry, &[Vec<Influence>]) {
        if i == 0 {
            (&self.generated.body, &self.generated.body_weights)
        } else {
            let a = &self.generated.attachments[i - 1];
            (&a.geometry, &a.skin_weights)
        }
    }

    fn reduced(&self, i: usize) -> HumanResult<ReducedSurface> {
        let (g, w) = self.original(i);
        if self.inputs[i].part.hair().is_some() {
            // The garment reducer collapses the tips of the strips and cuts their tiles.
            return match self.strips(i, self.spec.level) {
                Some(strips) => Ok(strips),
                None => reduce(g, w, self.inputs[i].kind, Level::L0),
            };
        }
        reduce(g, w, self.inputs[i].kind, self.spec.level)
    }

    /// The hair at a detail level, with the locks in their places.
    fn strips(&self, i: usize, level: Level) -> Option<ReducedSurface> {
        let build = self.hair.get(&self.inputs[i].part.hair()?)?;
        let atlas = self.inputs[i].archive.fibers()?;
        let surface = &self.generated.attachments[i - 1];
        Some(bevy_human_hair::levels::reduce(build, surface, atlas, level).surface)
    }

    fn groups(&self) -> Vec<Vec<usize>> {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, input) in self.inputs.iter().enumerate() {
            if self.spec.level == Level::L3 {
                match input.kind {
                    SurfaceKind::Face(_) => {
                        if !self.spec.hidden.contains(&input.part) {
                            groups[0].push(i);
                        }
                        continue;
                    }
                    SurfaceKind::Garment
                        if !self.spec.split && input.opaque() && self.inputs[0].opaque() =>
                    {
                        groups[0].push(i);
                        continue;
                    }
                    _ => {}
                }
            }
            if self.spec.level != Level::L0
                && !self.spec.split
                && input.opaque()
                && matches!(input.kind, SurfaceKind::Garment)
                && let Some(same) = groups.iter_mut().find(|group| {
                    let first = &self.inputs[group[0]];
                    matches!(first.kind, SurfaceKind::Garment) && first.paint == input.paint
                })
            {
                same.push(i);
            } else {
                groups.push(vec![i]);
            }
        }
        groups
    }

    // Ordered fits determine the UV tiles. Recolouring a tile keeps the same mesh.
    fn geometry_key(&self, group: &[usize], atlas: bool) -> ContentDigest {
        let mut bytes = REDUCTION_VERSION.to_le_bytes().to_vec();
        bytes.extend([self.spec.level as u8, atlas as u8]);
        for &i in group {
            let input = &self.inputs[i];
            if let Some(kind) = input.part.hair() {
                bytes.extend(bevy_human_hair::levels::REDUCTION_VERSION.to_le_bytes());
                bytes.push(self.hair.contains_key(&kind) as u8);
            }
            bytes.extend(input.fit.0);
            bytes.extend(input.indices.0);
        }
        ContentDigest::of(&bytes)
    }

    // The projected facial marks depend on the fit as well as the source pixels.
    fn atlas_key(&self, group: &[usize], geometry: ContentDigest) -> ContentDigest {
        let mut bytes = geometry.0.to_vec();
        for &i in group {
            let input = &self.inputs[i];
            bytes.extend(input.paint.source.0);
            bytes.extend(ContentDigest::of(input.paint.id.as_str().as_bytes()).0);
            if let Some(o) = &input.overrides {
                for v in o.tint_srgba {
                    bytes.extend(v.to_le_bytes());
                }
                for v in [o.roughness, o.metallic] {
                    bytes.extend(v.unwrap_or(-1.).to_le_bytes());
                }
            }
            for v in input
                .dress
                .iter()
                .flat_map(|look| look.dyes.iter().flatten())
            {
                bytes.extend(v.to_le_bytes());
            }
        }
        ContentDigest::of(&bytes)
    }

    fn surface(&self, group: &[usize], proxy: bool) -> HumanResult<PreparedSurface> {
        let level = self.spec.level;
        let first = &self.inputs[group[0]];
        let atlas = level == Level::L3 && group[0] == 0 && !proxy;
        let identity = self.geometry_key(group, atlas);
        let mut paint_key = first.paint.clone();
        paint_key.level = level;
        if atlas {
            paint_key.source = self.atlas_key(group, identity);
        }
        let paint = if proxy {
            Arc::new(atlas::plain(&first.archive.material))
        } else {
            self.cache.paints.get_or_build(paint_key.clone(), || {
                if atlas {
                    atlas::paint(self, group)
                } else {
                    first.archive.restore(level, first.kind)
                }
            })?
        };
        let hair = paint.hair.as_ref().filter(|_| !proxy);
        let hair = hair.map(|hair| &**hair.atlas());
        let tangents = paint.needs_tangents();
        let key = MeshKey {
            fit: if proxy {
                ContentDigest::of(b"joint-shadow-boxes")
            } else {
                first.fit
            },
            indices: identity,
            gpu: self.skinning == Some(Skinning::Gpu4),
            cpu: self.skinning == Some(Skinning::CpuFull),
            tangents,
            level,
            version: REDUCTION_VERSION,
        };
        let mesh = self.cache.meshes.get_or_build(key, || {
            let build = |g: &RenderGeometry, w: &[Vec<Influence>]| {
                let extras = Extras::Full { tangents, hair };
                prepare_mesh(&first.paint.id, g, w, self.skinning, extras)
            };
            if level == Level::L0 && !proxy {
                let (g, w) = self.original(group[0]);
                return build(g, w);
            }
            let reduced = if proxy {
                self.shadow(group)
            } else if atlas {
                atlas::geometry(self, group)?
            } else {
                let mut joined = self.reduced(group[0])?;
                for &i in &group[1..] {
                    joined.append(self.reduced(i)?);
                }
                joined
            };
            build(&reduced.geometry, &reduced.weights)
        })?;
        Ok(PreparedSurface {
            paint_key: (!proxy).then_some(paint_key),
            mesh,
            paint,
            part: first.part.clone(),
            proxy,
            overrides: if atlas || proxy {
                None
            } else {
                first.overrides.clone()
            },
            look: if proxy { None } else { first.look },
            dress: if proxy { None } else { first.dress },
        })
    }

    /// Enclose referenced rest points by dominant joint. Each box follows one
    /// bone, so the proxy uses the active skeleton without a second solver.
    fn shadow(&self, group: &[usize]) -> ReducedSurface {
        let mut boxes = std::collections::BTreeMap::<u32, Bounds>::new();
        let mut hair = Vec::new();
        for &i in group {
            // Long hair fills little of its box. Its own closed outline casts the shadow.
            if self.inputs[i].part.hair().is_some()
                && let Some(strips) = self.strips(i, Level::L3)
            {
                hair.push(strips);
                continue;
            }
            let (g, w) = self.original(i);
            for &id in &g.indices {
                let p = g.positions[id as usize];
                let joint = w
                    .get(id as usize)
                    .and_then(|list| list.iter().max_by(|a, b| a.weight.total_cmp(&b.weight)))
                    .map_or(0, |v| v.bone);
                let b = boxes.entry(joint).or_insert(Bounds { min: p, max: p });
                b.min = b.min.min(p);
                b.max = b.max.max(p);
            }
        }
        let mut out = ReducedSurface::default();
        for (bone, b) in boxes {
            let half = ((b.max - b.min) * 0.46).max(Vec3::splat(0.005));
            let center = (b.max + b.min) * 0.5;
            let g = &mut out.geometry;
            let first = g.positions.len() as u32;
            for k in 0..8 {
                let sign = |mask| if k & mask == 0 { -1. } else { 1. };
                let normal = Vec3::new(sign(1), sign(2), sign(4));
                g.positions.push(center + normal * half);
                g.normals.push(normal.normalize());
                g.uvs.push(Vec2::ZERO);
                g.render_to_logical.push(first + k as u32);
                if self.skinning.is_some() {
                    out.weights.push(vec![Influence { bone, weight: 1. }]);
                }
            }
            for [a, b, c, d] in [
                [0, 2, 3, 1],
                [4, 5, 7, 6],
                [0, 1, 5, 4],
                [2, 6, 7, 3],
                [0, 4, 6, 2],
                [1, 3, 7, 5],
            ] {
                g.indices.extend([a, b, c, a, c, d].map(|i| first + i));
            }
        }
        for hair in hair {
            out.append(hair);
        }
        out
    }
}

pub(crate) fn prepare_level(
    body: &BuiltBody,
    cache: &RenderCache,
    spec: Spec,
) -> HumanResult<Prepared> {
    let source = body
        .surfaces
        .source
        .as_ref()
        .ok_or_else(|| error("missing detail inputs"))?;
    let builder = Builder {
        inputs: &source.0,
        generated: &body.variant.products.generated,
        hair: &body.variant.products.hair,
        cache,
        skinning: body.skinning,
        spec: &spec,
    };
    let begin = std::time::Instant::now();
    let mut surfaces = Vec::new();
    for group in builder.groups() {
        if spec.level != Level::L0
            && group
                .iter()
                .all(|&i| builder.original(i).0.indices.is_empty())
        {
            continue;
        }
        surfaces.push(builder.surface(&group, false)?);
    }
    if spec.proxy {
        // The camera mask can remove hands or the whole body in first person.
        // The light still sees the complete actor through its own proxy.
        let shadow: Vec<_> = source
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, input)| {
                (!matches!(input.kind, SurfaceKind::Face(_))
                    && !builder.original(i).0.indices.is_empty())
                .then_some(i)
            })
            .collect();
        if !shadow.is_empty() {
            surfaces.push(builder.surface(&shadow, true)?);
        }
    }
    if surfaces.is_empty() {
        return Err(error("no visible triangles for this detail level"));
    }
    // The images come out of the archive. Nearly all of the time is for the meshes.
    let times = HumanBuildTimes {
        meshes: begin.elapsed(),
        ..Default::default()
    };
    #[cfg_attr(not(feature = "cloth-motion"), expect(unused_mut))]
    let mut prepared = Prepared {
        source: Some(source.clone()),
        times,
        surfaces,
        binds: body.surfaces.binds.clone(),
        spec,
        #[cfg(feature = "cloth-motion")]
        cloth: None,
    };
    #[cfg(feature = "cloth-motion")]
    if prepared.spec.level == Level::L0 && body.moves {
        prepared.fit_cloth(&body.variant, body.stage, body.skinning, cache);
    }
    Ok(prepared)
}
