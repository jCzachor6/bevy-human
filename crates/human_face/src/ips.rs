//! The embedded Infinite Props runtime.

use crate::{MapKind, PaintInput, PaintJob, Painted};
use human_core::ContentDigest;
use infinite_props::{HostMesh, HostMeshTriangle, ImageKind, InputValue, Program, Request};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub(crate) fn version() -> [u32; 3] {
    infinite_props::library().product
}

/// Each program is loaded one time and kept by its digest. The runtime generates one
/// request of a program at a time and queues the others; different programs generate
/// at the same time.
fn loaded(job: &PaintJob<'_>) -> Result<Arc<Program>, String> {
    static PROGRAMS: Mutex<BTreeMap<ContentDigest, Arc<Program>>> = Mutex::new(BTreeMap::new());
    let mut programs = PROGRAMS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(program) = programs.get(&job.digest) {
        return Ok(Arc::clone(program));
    }
    let program = Arc::new(
        Program::load(job.program).map_err(|error| format!("cannot load the program: {error}"))?,
    );
    programs.insert(job.digest, Arc::clone(&program));
    Ok(program)
}

/// The mesh regions of a program, by name, with the size of the canvas that the program
/// paints each one on.
pub(crate) fn regions(bytes: &[u8]) -> Result<Vec<(String, [u32; 2])>, String> {
    let program =
        Program::load(bytes).map_err(|error| format!("cannot load the program: {error}"))?;
    let contract = program.mesh().ok_or("the program has no mesh regions")?;
    contract
        .draws
        .iter()
        .map(|draw| {
            let name = contract.regions[draw.region as usize].name.clone();
            let size = draw
                .size
                .ok_or_else(|| format!("the region `{name}` has no canvas size"))?;
            Ok((name, size))
        })
        .collect()
}

pub(crate) fn run(job: &PaintJob<'_>) -> Result<Painted, String> {
    let program = loaded(job)?;
    let mut request = Request::seed(job.seed);
    for (name, value) in job.inputs {
        let declared = program
            .input(name)
            .ok_or_else(|| format!("the program has no input `{name}`"))?;
        let value = match (declared.default, value) {
            (InputValue::Color(_), PaintInput::Color(color)) => InputValue::Color(*color),
            (InputValue::F32(_), PaintInput::Number(number)) => InputValue::F32(*number),
            _ => return Err(format!("the input `{name}` is of another kind")),
        };
        request = request.input(*name, value);
    }
    if let Some(mesh) = job.mesh {
        // Each triangle has its own three corners.
        let mut host = HostMesh::new(
            (0..mesh.corners.len() as u32).collect(),
            mesh.corners.clone(),
        );
        for region in &mesh.regions {
            let triangles = region
                .triangles
                .iter()
                .map(|(index, uvs)| HostMeshTriangle {
                    index: *index,
                    uvs: *uvs,
                })
                .collect();
            host = host.region(region.name, triangles);
        }
        request = request.mesh(host);
    }
    if let Some((width, height)) = job.size {
        request = request.size(width, height);
    }
    let generated = human_core::program_time::timed(|| program.generate(&request))
        .map_err(|error| error.to_string())?;
    let mut normal = None;
    let mut maps = Vec::new();
    for image in generated.images {
        let kind = match image.kind {
            ImageKind::Normal => {
                normal = Some(image.rgba);
                continue;
            }
            ImageKind::Ao => MapKind::Ao,
            ImageKind::Roughness => MapKind::Roughness,
            ImageKind::Specular => MapKind::Specular,
            ImageKind::Clearcoat => MapKind::Clearcoat,
            ImageKind::ClearcoatRoughness => MapKind::ClearcoatRoughness,
            ImageKind::Subsurface => MapKind::Subsurface,
            ImageKind::Thickness => MapKind::Thickness,
            ImageKind::Anisotropy => MapKind::Anisotropy,
            // Skin does not glow. This map alone has a value for each channel, so the skin
            // has the places of its fine relief in it: the pores in red, the lines in green.
            ImageKind::Emission => {
                for (kind, channel) in [(MapKind::Pores, 0), (MapKind::Furrows, 1)] {
                    let gray = |pixel: &[u8; 4]| {
                        let value = pixel[channel];
                        [value, value, value, pixel[3]]
                    };
                    let pixels = image.rgba.as_chunks::<4>().0;
                    maps.push((kind, pixels.iter().flat_map(gray).collect()));
                }
                continue;
            }
            // bevy-human paints no metal and no clear glass.
            _ => continue,
        };
        maps.push((kind, image.rgba));
    }
    Ok(Painted {
        width: generated.width,
        height: generated.height,
        rgba: generated.rgba,
        normal,
        maps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::face::{FaceKind, InputKind, program, program_digest};
    use std::collections::BTreeSet;

    /// The recipe validator reads the inputs from a table in `human_core`. The table
    /// and the compiled programs must agree on each name and kind, in order.
    #[test]
    fn the_input_table_of_the_validator_agrees_with_the_programs() {
        for kind in FaceKind::ALL {
            let job = PaintJob {
                name: kind.name(),
                program: program(kind),
                digest: program_digest(kind),
                seed: 0,
                inputs: &[],
                mesh: None,
                size: None,
            };
            let program = loaded(&job).expect("program");
            let declared: Vec<(&str, bool)> = program
                .inputs()
                .iter()
                .map(|input| {
                    assert!(
                        matches!(input.default, InputValue::Color(_) | InputValue::F32(_)),
                        "{}: the input {} is not a colour or a float",
                        kind.name(),
                        input.name
                    );
                    (
                        input.name.as_str(),
                        matches!(input.default, InputValue::Color(_)),
                    )
                })
                .collect();
            let table: Vec<(&str, bool)> = kind
                .painted_inputs()
                .iter()
                .map(|(name, expected)| (*name, *expected == InputKind::Color))
                .collect();
            assert_eq!(declared, table, "{}", kind.name());
        }
    }

    /// The painter gives each skin program the tone, the side, the age and the inputs
    /// of its layer, and puts its image on the canvas of its region. The compiled
    /// programs must declare these inputs and paint these rows.
    #[test]
    fn the_skin_programs_agree_with_the_table() {
        use human_core::skin::{
            BAND_OVERLAP, COMMON_INPUTS, LAYERS, Paints, TONE,
            mesh::RegionMesh,
            paint::{CHART, band},
        };
        // A mesh for a program with mesh regions: one small triangle for each region.
        let tiny_mesh = |names: &[String]| {
            let mut mesh = RegionMesh::default();
            let count = names.len() as f32;
            for (index, name) in names.iter().enumerate() {
                let top = (index as f32 + 0.1) / count;
                let bottom = (index as f32 + 0.9) / count;
                mesh.push(
                    Box::leak(name.clone().into_boxed_str()),
                    [[0.1, top], [0.9, top], [0.1, bottom]],
                    [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                );
            }
            mesh
        };
        let job = |name: &'static str, bytes: &'static [u8]| PaintJob {
            name,
            program: bytes,
            digest: ContentDigest::of(bytes),
            seed: 1,
            inputs: &[],
            mesh: None,
            size: None,
        };
        // For each input: its name, and whether it is a colour.
        let declared = |job: &PaintJob<'_>| -> BTreeMap<String, bool> {
            loaded(job)
                .expect("program")
                .inputs()
                .iter()
                .map(|input| {
                    assert!(
                        matches!(input.default, InputValue::Color(_) | InputValue::F32(_)),
                        "{}: the input {} is not a colour or a float",
                        job.name,
                        input.name
                    );
                    (
                        input.name.clone(),
                        matches!(input.default, InputValue::Color(_)),
                    )
                })
                .collect()
        };
        let tone = job("tone", TONE);
        assert_eq!(
            declared(&tone),
            BTreeMap::from([("tone".into(), true), ("gender".into(), false)])
        );
        let image = run(&tone).expect("tone");
        assert_eq!((image.width, image.height, image.rgba[3]), (1, 1, 255));
        let kinds: Vec<MapKind> = image.maps.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [MapKind::Roughness, MapKind::Specular]);
        assert_eq!(COMMON_INPUTS, ["tone", "side", "age", "gender"]);
        for (index, layer) in LAYERS.iter().enumerate() {
            let mut expected = BTreeMap::from([
                ("tone".to_string(), true),
                ("side".to_string(), false),
                ("age".to_string(), false),
                ("gender".to_string(), false),
            ]);
            for (name, kind) in layer.inputs {
                expected.insert((*name).into(), *kind == InputKind::Color);
            }
            for (place, program) in layer.programs.iter().enumerate() {
                let mut job = job(program.name, program.bytes);
                let mut expected = expected.clone();
                if index == 0 {
                    // Only the base has additional inputs for specific regions.
                    expected.extend(
                        program
                            .region
                            .inputs()
                            .iter()
                            .map(|name| ((*name).to_string(), false)),
                    );
                }
                // Each program paints through a mesh with a triangle for each of its
                // regions. The canvas of its chart is the canvas of its region, or the rows
                // of its band: the painter places each triangle by that size.
                let contract = loaded(&job).expect("program");
                let contract = contract.mesh().expect("a skin program has mesh regions");
                let regions: Vec<String> = contract
                    .regions
                    .iter()
                    .map(|region| region.name.clone())
                    .collect();
                let chart = regions
                    .iter()
                    .position(|region| region == CHART)
                    .expect("a chart");
                let sizes: Vec<_> = contract
                    .draws
                    .iter()
                    .filter(|draw| draw.region as usize == chart)
                    .map(|draw| draw.size)
                    .collect();
                let (_, _, rows) = band(layer.programs, program);
                // A colour program has twice the pixels of its region along each edge.
                let scale = if program.paints == Paints::Color {
                    2
                } else {
                    1
                };
                // The roots of the hair and of a beard paint on charts of their own only.
                let own = [Some([program.region.size().0 * scale, rows * scale])];
                let elsewhere = [human_core::hair::SCALP, human_core::skin::STUBBLE];
                assert_eq!(
                    sizes,
                    if elsewhere.contains(&layer.name) {
                        &[]
                    } else {
                        &own[..]
                    },
                    "{}: the canvas of the chart",
                    program.name
                );
                let tiny = tiny_mesh(&regions);
                job.mesh = Some(&tiny);
                assert_eq!(declared(&job), expected, "{}", program.name);
                let image = run(&job).expect(program.name);
                let (width, height) = program.region.size();
                assert_eq!(image.width, width * scale, "{}", program.name);
                let end = program.top + image.height / scale;
                // A band paints to the middle of the rows that it shares with the next
                // band, or to the end of its canvas.
                match layer.programs[place + 1..]
                    .iter()
                    .find(|next| next.region == program.region && next.paints == program.paints)
                {
                    Some(next) => assert!(
                        end >= next.top + BAND_OVERLAP / 2 && end <= height,
                        "{}",
                        program.name
                    ),
                    None => assert_eq!(end, height, "{}", program.name),
                }
                if let Some(normal) = &image.normal {
                    assert_eq!(normal.len(), image.rgba.len(), "{}", program.name);
                    assert!(normal.chunks(4).all(|pixel| pixel[3] == 255));
                }
                let kinds: Vec<MapKind> = image.maps.iter().map(|(kind, _)| *kind).collect();
                assert_eq!(kinds, skin_maps(program.name), "{}", program.name);
                for (_, map) in &image.maps {
                    assert_eq!(map.len(), image.rgba.len(), "{}", program.name);
                }
                // The base paints the pixels of its triangles, each with full alpha.
                if index == 0 {
                    assert!(
                        image.rgba.chunks(4).any(|pixel| pixel[3] == 255)
                            && image.rgba.chunks(4).all(|pixel| pixel[3] % 255 == 0),
                        "{}: the base is not opaque on its triangles",
                        program.name
                    );
                }
            }
        }
        // With an age, the programs of its layer paint their maps.
        {
            let layer = LAYERS.iter().find(|layer| layer.name == "age").unwrap();
            let inputs = [("age", PaintInput::Number(1.0))];
            let tiny = tiny_mesh(&[CHART.to_string()]);
            for program in layer.programs {
                let job = PaintJob {
                    inputs: &inputs,
                    mesh: Some(&tiny),
                    ..job(program.name, program.bytes)
                };
                let image = run(&job).expect(program.name);
                let kinds: Vec<MapKind> = image.maps.iter().map(|(kind, _)| *kind).collect();
                let expected: &[MapKind] = match program.name {
                    "age_head" => &[],
                    "age_head_maps" => &[MapKind::Ao, MapKind::Pores, MapKind::Furrows],
                    _ => &[MapKind::Ao],
                };
                assert_eq!(kinds, expected, "{}", program.name);
            }
        }
    }

    /// Each program of the makeup has the inputs of its part, and paints on the chart of the eyes or
    /// on the strips of the lips. Also the strongest makeup ends before the border of its canvas:
    /// past it, nothing paints on with it.
    #[test]
    fn the_makeup_programs_agree_with_the_table() {
        use human_core::{
            makeup::{CANVAS, EYE, LAYERS, around_eyes},
            skin::{COMMON_INPUTS, mesh::RegionMesh},
        };
        for layer in LAYERS {
            // The regions, one above the other, each with its whole canvas. A place with paint.
            let (regions, (width, height), maps, middle): (&[&str], _, &[MapKind], _) =
                if around_eyes(layer) {
                    let maps = &[MapKind::Ao, MapKind::Roughness, MapKind::Clearcoat];
                    // Above the pupil the paint begins at the roots of the lashes.
                    (&[EYE], CANVAS, maps, (288, 165))
                } else {
                    let maps = &[
                        MapKind::Roughness,
                        MapKind::Clearcoat,
                        MapKind::ClearcoatRoughness,
                    ];
                    // The middle of the lower lip.
                    (&["upper_lip", "lower_lip"], (256, 144), maps, (230, 205))
                };
            let count = regions.len() as f32;
            let mut mesh = RegionMesh::default();
            let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            for (index, region) in regions.iter().enumerate() {
                for triangle in [[0, 1, 2], [0, 2, 3]] {
                    let local = triangle.map(|corner| corners[corner]);
                    let on_image = local.map(|[x, y]: [f32; 2]| [x, (index as f32 + y) / count]);
                    mesh.push(region, on_image, local);
                }
            }
            let size = (width, height * regions.len() as u32);

            let bytes = layer.programs[0].bytes;
            let strongest: Vec<_> = layer
                .inputs
                .iter()
                .filter(|(_, kind)| *kind != InputKind::Color)
                .map(|(name, _)| (*name, PaintInput::Number(1.0)))
                .collect();
            for seed in 0..3 {
                let job = PaintJob {
                    name: layer.name,
                    program: bytes,
                    digest: ContentDigest::of(bytes),
                    seed,
                    inputs: if seed == 0 { &strongest } else { &[] },
                    mesh: Some(&mesh),
                    size: Some(size),
                };
                let program = loaded(&job).expect(layer.name);
                let declared: BTreeMap<_, _> = program
                    .inputs()
                    .iter()
                    .map(|input| {
                        let color = matches!(input.default, InputValue::Color(_));
                        (input.name.clone(), color)
                    })
                    .collect();
                let common = COMMON_INPUTS.map(|name| (name.to_string(), name == "tone"));
                let own = layer
                    .inputs
                    .iter()
                    .map(|(name, kind)| ((*name).to_string(), *kind == InputKind::Color));
                assert_eq!(declared, common.into_iter().chain(own).collect());

                let image = run(&job).expect(layer.name);
                assert_eq!((image.width, image.height), size, "{}", layer.name);
                let kinds: BTreeSet<_> = image.maps.iter().map(|(kind, _)| *kind).collect();
                assert_eq!(kinds, maps.iter().copied().collect(), "{}", layer.name);
                assert!(image.normal.is_none());
                let alpha = |x: u32, y: u32| image.rgba[((y * size.0 + x) * 4 + 3) as usize];
                // The strips of the lips go on at the centre line of the face.
                for x in 0..size.0 {
                    assert_eq!(
                        (alpha(x, 0), alpha(x, size.1 - 1)),
                        (0, 0),
                        "{}",
                        layer.name
                    );
                }
                for y in (0..size.1).filter(|_| around_eyes(layer)) {
                    assert_eq!(
                        (alpha(0, y), alpha(size.0 - 1, y)),
                        (0, 0),
                        "{}",
                        layer.name
                    );
                }
                let paint = alpha(middle.0, middle.1);
                assert!(paint > 90, "{}: {paint}", layer.name);
            }
        }
    }

    /// The material maps of each skin program, in the order of the runtime. The kinds of
    /// the age layer need an age to show.
    fn skin_maps(name: &str) -> Vec<MapKind> {
        use MapKind::*;
        match name {
            "head_maps" => vec![
                Roughness, Ao, Pores, Furrows, Subsurface, Thickness, Specular,
            ],
            "torso" => vec![Roughness, Ao, Pores, Furrows, Specular],
            "legs" => vec![Roughness, Pores, Furrows, Specular],
            "hand_maps" => vec![
                Roughness,
                Ao,
                Pores,
                Furrows,
                Subsurface,
                Thickness,
                Clearcoat,
                ClearcoatRoughness,
                Specular,
            ],
            "lips" | "lids" => vec![
                Roughness,
                Ao,
                Subsurface,
                Thickness,
                Clearcoat,
                ClearcoatRoughness,
                Specular,
            ],
            "foot" => vec![
                Roughness,
                Ao,
                Pores,
                Furrows,
                Clearcoat,
                ClearcoatRoughness,
                Specular,
            ],
            "mouth" | "socket" => vec![Roughness, Ao, Clearcoat, ClearcoatRoughness, Specular],
            "complexion_head_maps" => vec![Roughness, Ao, Pores, Furrows, Specular],
            "moles_head" | "moles_body" => vec![Roughness],
            "blush_head" | "blush_body" | "blush_hand" | "stubble_maps" => vec![Roughness],
            "dirt_head_maps" | "dirt_body" | "dirt_hand_maps" => vec![Roughness, Specular],
            _ => Vec::new(),
        }
    }

    #[test]
    fn complexion_keeps_wet_margins_clear_and_puts_pores_on_the_nose() {
        use human_core::skin::{layer, mesh::RegionMesh, paint::CHART};
        let [colour, maps] = layer("complexion").unwrap().programs else {
            panic!("the complexion has a colour program and a program of maps");
        };
        let mut mesh = RegionMesh::default();
        let [a, b, c, d] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        for triangle in [[a, b, c], [c, d, a]] {
            mesh.push(CHART, triangle, triangle);
        }
        let paint = |program: &human_core::skin::Program, side, cavity| {
            run(&PaintJob {
                name: program.name,
                program: program.bytes,
                digest: ContentDigest::of(program.bytes),
                seed: 7,
                inputs: &[
                    ("side", PaintInput::Number(side)),
                    ("cavity", PaintInput::Number(cavity)),
                ],
                mesh: Some(&mesh),
                size: None,
            })
            .unwrap()
        };
        // The sides have marks of their own. The shade of the cavities changes neither the
        // colour nor the relief.
        let marks = paint(colour, 0., 1.);
        assert!(marks.rgba != paint(colour, 1., 1.).rgba);
        assert!(marks.rgba == paint(colour, 0., 0.).rgba);
        let right = paint(maps, 0., 1.);
        let no_cavity = paint(maps, 0., 0.);
        assert!(right.normal != paint(maps, 1., 1.).normal);
        assert!(right.normal == no_cavity.normal);
        let map = |kind| {
            right
                .maps
                .iter()
                .find(|(k, _)| *k == kind)
                .unwrap()
                .1
                .as_slice()
        };
        let ao = map(MapKind::Ao);
        let shine = map(MapKind::Specular);
        let rough = map(MapKind::Roughness);
        let (pores, furrows) = (map(MapKind::Pores), map(MapKind::Furrows));
        let normal = right.normal.as_ref().unwrap();
        for (x, y) in [(617, 411), (678, 551), (673, 489), (300, 450)] {
            let i = (y * right.width as usize + x) * 4;
            assert_eq!(
                marks.rgba[(2 * y * marks.width as usize + 2 * x) * 4 + 3],
                0
            );
            assert_eq!(&normal[i..i + 3], &[128, 128, 255]);
            assert_eq!([ao[i], shine[i], rough[i]], [255; 3]);
            assert_eq!([pores[i], furrows[i]], [0; 2]);
        }
        // The nose has open pores and few lines, the skin beside the eye the opposite.
        let at = |x: usize, y: usize| (y * right.width as usize + x) * 4;
        let (nose, eye) = (at(684, 462), at(584, 410));
        assert!(pores[nose] > 200 && furrows[nose] < 60);
        assert!(pores[eye] < 60 && furrows[eye] > 120);
        assert!(
            no_cavity
                .maps
                .iter()
                .filter(|(k, _)| matches!(k, MapKind::Ao | MapKind::Specular))
                .all(|(_, map)| map.iter().all(|v| *v == 255))
        );
        assert!(
            (0..ao.len())
                .step_by(4)
                .any(|i| ao[i] < 246 && shine[i] < 246)
        );
        assert!(rough.iter().any(|v| *v < 240));
    }

    /// The runtime refuses an input that the program does not declare, and a value of
    /// another kind. A program is loaded one time.
    #[test]
    fn a_job_with_a_wrong_input_fails_and_a_program_is_loaded_one_time() {
        let kind = FaceKind::Eyes;
        let job = |inputs: &'static [(&'static str, PaintInput)]| PaintJob {
            name: kind.name(),
            program: program(kind),
            digest: program_digest(kind),
            seed: 3,
            inputs,
            mesh: None,
            size: None,
        };
        assert!(Arc::ptr_eq(
            &loaded(&job(&[])).unwrap(),
            &loaded(&job(&[])).unwrap()
        ));
        let image = run(&job(&[("pupil", PaintInput::Number(0.5))])).expect("image");
        assert_eq!((image.width, image.height), (1024, 1024));
        assert_eq!(image.rgba.len(), 1024 * 1024 * 4);
        assert_eq!(image.normal, None);
        let unknown = run(&job(&[("colour", PaintInput::Number(1.0))])).unwrap_err();
        assert!(unknown.contains("no input `colour`"), "{unknown}");
        let kind_error = run(&job(&[("pupil", PaintInput::Color([0, 0, 0, 255]))])).unwrap_err();
        assert!(kind_error.contains("another kind"), "{kind_error}");
    }
}
