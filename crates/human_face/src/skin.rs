//! The painted skin of the body.
//!
//! One program rolls the skin tone. Each program of each layer then paints its rectangle
//! of the skin image through its mesh: the runtime puts the paint of each region on the
//! triangles of the body, mirrors it for the left side and turns its directions. A layer
//! that is painted for each side has a run for the right side and a run for the left
//! side. The base is put into the skin image as it is painted; each other layer goes over
//! it and fades at the borders of its island. The result has the colour, the normal
//! directions and the material maps.

mod relief;

pub use relief::{ReliefTile, painted_relief, relief};

use crate::{
    Failure, MapKind, MaterialMaps, Packed, PaintInput, PaintJob, Painted, run, typed_inputs,
};
use human_core::{
    ContentDigest, ErrorCode, HumanError, HumanResult,
    recipe::{FaceInput, Skin},
    skin::{
        FADE, INPUTS, LAYERS, Layer, Layout, NO_OWNER, PLACEMENTS, Program, Region, SIZE, STITCH,
        SeamPixel, TONE, image_key,
        paint::{Paint, Side},
        seed,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A flat direction of a normal image.
const FLAT: [u8; 3] = [128, 128, 255];

/// The images of a painted skin. Each has `human_core::skin::SIZE` pixels at each side,
/// as tight RGBA8 rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinImage {
    /// The colour: sRGB, opaque.
    pub color: Arc<Vec<u8>>,
    /// The normal directions: red is x to the right, green is y up, blue is z to the
    /// viewer, and `(128, 128, 255)` is flat. The values are linear data.
    pub normal: Arc<Vec<u8>>,
    /// The material maps that the programs paint. The skin has no anisotropy.
    pub maps: MaterialMaps,
}

impl SkinImage {
    /// The memory of the images, in bytes.
    pub fn bytes(&self) -> usize {
        self.color.len() + self.normal.len() + self.maps.bytes()
    }
}

/// What the skin of one human is painted from.
#[derive(Clone, Copy, Debug)]
pub struct SkinRequest<'a> {
    pub skin: &'a Skin,
    /// The seed of the face. It is the seed of a skin that has no seed of its own.
    pub face_seed: u32,
    /// The age of the body, from 0 to 1.
    pub age: f64,
    pub layout: &'a Layout,
    /// The largest number of programs that run at the same time. The images do not
    /// depend on it.
    pub threads: usize,
}

impl SkinRequest<'_> {
    /// The identity of the images of this request: the programs, the layout, and each
    /// value that a program gets. The number of threads is not a part of it.
    pub fn key(&self) -> HumanResult<ContentDigest> {
        image_key(self.skin, self.face_seed, self.age, self.layout)
    }
}

/// The programs of a skin: the program of the tone, and the layers in paint order.
/// The first layer is the base.
struct Table<'a> {
    tone: &'a [u8],
    layers: &'a [Layer],
}

/// What runs a program: the painter of the host, or the embedded runtime.
type Runner<'a> = &'a (dyn Fn(&PaintJob<'_>) -> Result<Painted, Failure> + Sync);

/// One program run of a layer.
struct Task<'a> {
    layer: usize,
    program: &'a Program,
    /// The side of the run: a layer that is painted for each side has two runs.
    side: Side,
    seed: u32,
    inputs: Vec<(&'a str, PaintInput)>,
}

/// The plain skin: the colour and the material maps of the tone program. A pixel that no
/// region owns has it.
struct Plain {
    color: [u8; 3],
    maps: Vec<(MapKind, u8)>,
}

impl Plain {
    /// The value of a map of the plain skin: the value of the tone program, or the
    /// neutral value of the kind.
    fn value(&self, kind: MapKind) -> u8 {
        self.maps
            .iter()
            .find(|(known, _)| *known == kind)
            .map_or(kind.neutral()[0], |(_, value)| *value)
    }
}

fn failed(pointer: &str, message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanInfrastructure, pointer, message)
}

/// The pointer of a layer in the recipe. The first layer is the base.
fn pointer(layers: &[Layer], layer: usize) -> String {
    if layer == 0 {
        "/skin".into()
    } else {
        format!("/skin/layers/{}", layers[layer].name)
    }
}

/// Paint the skin of one human.
pub fn paint(request: &SkinRequest<'_>) -> HumanResult<SkinImage> {
    paint_with(
        request,
        &Table {
            tone: TONE,
            layers: LAYERS,
        },
        &run,
    )
}

fn paint_with(
    request: &SkinRequest<'_>,
    table: &Table<'_>,
    runner: Runner<'_>,
) -> HumanResult<SkinImage> {
    let layers = table.layers;
    let skin_seed = seed(request.skin, request.face_seed);
    let skin_inputs = typed_inputs("/skin/inputs", INPUTS, &request.skin.inputs)?;

    // The tone comes first: each other program gets it.
    let tone_inputs: Vec<_> = skin_inputs
        .iter()
        .copied()
        .filter(|(name, _)| *name == "tone")
        .collect();
    let painted_tone = runner(&PaintJob {
        name: "skin/tone",
        program: table.tone,
        digest: ContentDigest::of(table.tone),
        seed: skin_seed,
        inputs: &tone_inputs,
        mesh: None,
        size: None,
    })
    .map_err(|failure| failure.at("/skin", "skin tone"))?;
    let plain = Plain {
        color: painted_tone.rgba[..3]
            .try_into()
            .expect("an image has a pixel"),
        maps: painted_tone
            .maps
            .iter()
            .map(|(kind, rgba)| (*kind, rgba[0]))
            .collect(),
    };
    let tone = plain.color;

    let common = [
        ("tone", PaintInput::Color([tone[0], tone[1], tone[2], 255])),
        ("age", PaintInput::Number(request.age as f32)),
    ];
    let no_inputs = BTreeMap::<String, FaceInput>::new();
    let mut tasks = Vec::new();
    for (index, layer) in layers.iter().enumerate() {
        let (layer_seed, layer_inputs) = if index == 0 {
            // The inputs of the base are the inputs of the skin, without the tone.
            let inputs: Vec<_> = skin_inputs
                .iter()
                .copied()
                .filter(|(name, _)| *name != "tone")
                .collect();
            (skin_seed, inputs)
        } else {
            let chosen = request.skin.layers.get(layer.name);
            if !layer.paints(chosen) {
                continue;
            }
            let inputs = typed_inputs(
                &format!("{}/inputs", pointer(layers, index)),
                layer.inputs,
                chosen.map_or(&no_inputs, |chosen| &chosen.inputs),
            )?;
            (
                chosen.and_then(|chosen| chosen.seed).unwrap_or(skin_seed),
                inputs,
            )
        };
        for program in layer.programs {
            let sides: &[Side] = if layer.each_side {
                &[Side::Right, Side::Left]
            } else {
                &[Side::Both]
            };
            for side in sides {
                let mut inputs = common.to_vec();
                let left = f32::from(u8::from(*side == Side::Left));
                inputs.push(("side", PaintInput::Number(left)));
                // An input of a region goes only to the programs of that region.
                inputs.extend(layer_inputs.iter().copied().filter(|(name, _)| {
                    index != 0
                        || program.region.inputs().contains(name)
                        || !Region::ALL
                            .iter()
                            .any(|region| region.inputs().contains(name))
                }));
                tasks.push(Task {
                    layer: index,
                    program,
                    side: *side,
                    seed: layer_seed,
                    inputs,
                });
            }
        }
    }
    let painted = run_all(&tasks, request.layout, request.threads, runner);
    // The images of each layer, each on its rectangle of the skin image.
    let mut runs: Vec<Vec<(&Paint, Painted)>> = layers.iter().map(|_| Vec::new()).collect();
    for (task, painted) in tasks.iter().zip(painted) {
        let place = pointer(layers, task.layer);
        let painted = painted.map_err(|failure| failure.at(&place, task.program.name))?;
        let paint = request
            .layout
            .paint(task.program.name, task.side)
            .filter(|paint| paint.size == (painted.width, painted.height))
            .ok_or_else(|| {
                failed(
                    &place,
                    format!(
                        "the program {} painted {} x {} pixels, which is not its rectangle of the skin image",
                        task.program.name, painted.width, painted.height
                    ),
                )
            })?;
        runs[task.layer].push((paint, painted));
    }
    Ok(compose(request.layout, layers, &plain, &runs))
}

/// Run each task. At most `threads` programs run at the same time; the results have
/// the order of the tasks.
fn run_all(
    tasks: &[Task<'_>],
    layout: &Layout,
    threads: usize,
    runner: Runner<'_>,
) -> Vec<Result<Painted, Failure>> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Result<Painted, Failure>>>> =
        Mutex::new(tasks.iter().map(|_| None).collect());
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(task) = tasks.get(index) else {
                break;
            };
            let name = format!("skin/{}", task.program.name);
            let paint = layout.paint(task.program.name, task.side);
            let result = runner(&PaintJob {
                name: &name,
                program: task.program.bytes,
                digest: ContentDigest::of(task.program.bytes),
                seed: task.seed,
                inputs: &task.inputs,
                mesh: paint.map(|paint| &paint.mesh),
                size: paint.map(|paint| paint.size),
            });
            results
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())[index] = Some(result);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads.min(tasks.len()) {
            // A platform without threads runs each task on this thread.
            let _ = std::thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .map(|result| result.expect("each task has run"))
        .collect()
}

/// Put the images into the skin image. A pixel without an owner has the plain skin and a
/// flat direction.
///
/// First the base: each program gives the pixels that it painted on its rectangle. A
/// pixel of an island or of the margin around it that no program painted gets the paint
/// of the nearest painted pixel. At a seam of the body the colours and the maps of both
/// sides go to their mean, and the relief goes to flat.
/// Then each other layer over it, which fades to nothing at the border of its island. After
/// a layer that goes on over the seams, both sides go to their mean once more. A layer
/// moves a map toward its own value: it multiplies a map whose neutral value is 255, and
/// keeps the larger value of a map whose neutral value is 0. Where it paints nothing, it
/// changes nothing.
fn compose(
    layout: &Layout,
    layers: &[Layer],
    plain: &Plain,
    runs: &[Vec<(&Paint, Painted)>],
) -> SkinImage {
    let tone = plain.color;
    let pixels = (SIZE * SIZE) as usize;
    let size = SIZE as usize;
    let mut color = [tone[0], tone[1], tone[2], 255].repeat(pixels);
    let mut direction = [FLAT[0], FLAT[1], FLAT[2], 255].repeat(pixels);
    // The kinds of the maps: each kind of the tone or of a program. The skin takes no
    // anisotropy.
    let mut kinds: BTreeSet<MapKind> = plain.maps.iter().map(|(kind, _)| *kind).collect();
    for (_, painted) in runs.iter().flatten() {
        kinds.extend(painted.maps.iter().map(|(kind, _)| *kind));
    }
    kinds.remove(&MapKind::Anisotropy);
    // The packed images, and for each kind its image, its channel and its value on the
    // plain skin.
    let mut packed: Vec<(Packed, Vec<u8>)> = Vec::new();
    let mut places: Vec<(MapKind, usize, usize)> = Vec::new();
    let mut plain_values: Vec<u8> = Vec::new();
    for kind in &kinds {
        let (image, channel) = kind.packed();
        let index = match packed.iter().position(|(place, _)| *place == image) {
            Some(index) => index,
            None => {
                packed.push((image, image.empty().repeat(pixels)));
                packed.len() - 1
            }
        };
        places.push((*kind, index, channel));
        plain_values.push(plain.value(*kind));
    }
    for ((_, image, channel), plain) in places.iter().zip(&plain_values) {
        for pixel in packed[*image].1.as_chunks_mut::<4>().0 {
            pixel[*channel] = *plain;
        }
    }
    // The maps of an image with their place in `places`.
    fn maps_of<'a>(
        maps: &'a [(MapKind, Vec<u8>)],
        places: &[(MapKind, usize, usize)],
    ) -> Vec<(usize, &'a [u8])> {
        places
            .iter()
            .enumerate()
            .filter_map(|(place, (kind, _, _))| {
                let (_, map) = maps.iter().find(|(known, _)| known == kind)?;
                Some((place, map.as_slice()))
            })
            .collect()
    }
    // The pixel of the skin image at a pixel of the rectangle of a program.
    let pixel_of = |paint: &Paint, index: usize| {
        let width = paint.size.0 as usize;
        (paint.origin.1 as usize + index / width) * size + paint.origin.0 as usize + index % width
    };
    // The base. A program paints each pixel of its triangles with full alpha. For each
    // pixel that has paint: the pixel that it has its paint from.
    const NONE: u32 = u32::MAX;
    let mut from = vec![NONE; pixels];
    for (paint, painted) in &runs[0] {
        let maps = maps_of(&painted.maps, &places);
        for (index, source) in painted.rgba.as_chunks::<4>().0.iter().enumerate() {
            if source[3] == 0 {
                continue;
            }
            let pixel = pixel_of(paint, index);
            let (at, target) = (index * 4, pixel * 4);
            from[pixel] = pixel as u32;
            color[target..target + 3].copy_from_slice(&source[..3]);
            if let Some(normal) = &painted.normal {
                direction[target..target + 3].copy_from_slice(&normal[at..at + 3]);
            }
            for (place, map) in &maps {
                let (_, image, channel) = places[*place];
                packed[image].1[target + channel] = map[at];
            }
        }
    }
    // The places on the head of the parts that have a larger island: the mean of the
    // pixels of that island at the same place of the body.
    let mut filled = Vec::new();
    for reduced in layout.reduced() {
        let zoom = reduced.zoom as usize;
        let first = |centre: f32| (centre - zoom as f32 * 0.5).round().max(0.0) as usize;
        let (left, top) = (first(reduced.from.x), first(reduced.from.y));
        let sources: Vec<usize> = (top..(top + zoom).min(size))
            .flat_map(|y| (left..(left + zoom).min(size)).map(move |x| (y * size + x) * 4))
            .filter(|at| from[at / 4] != NONE)
            .collect();
        if sources.is_empty() {
            continue;
        }
        filled.push(reduced.pixel as usize);
        let count = sources.len() as u32;
        let mean = |image: &[u8], channel: usize| {
            let sum: u32 = sources
                .iter()
                .map(|at| u32::from(image[at + channel]))
                .sum();
            ((sum + count / 2) / count) as u8
        };
        let target = reduced.pixel as usize * 4;
        for channel in 0..3 {
            color[target + channel] = mean(&color, channel);
        }
        // A direction that leans turns from the frame of the larger island to the frame
        // of the head.
        let [red, green, blue] = [0, 1, 2].map(|channel| mean(&direction, channel));
        let flat = |byte: u8| byte == 127 || byte == 128;
        let turned = if flat(red) && flat(green) {
            [FLAT[0], FLAT[1]]
        } else {
            let (own, head) = reduced.placements;
            PLACEMENTS[head as usize].turn(PLACEMENTS[own as usize].unturn([red, green]))
        };
        direction[target..target + 3].copy_from_slice(&[turned[0], turned[1], blue]);
        for (_, image) in &mut packed {
            for channel in 0..4 {
                image[target + channel] = mean(image, channel);
            }
        }
    }
    for pixel in filled {
        from[pixel] = pixel as u32;
    }
    // The pixels of an island that no triangle has at their centre, and the margin around
    // each island: step by step from the painted pixels.
    let owners = layout.owners();
    let mut margin = Vec::new();
    let mut border: Vec<usize> = (0..pixels).filter(|pixel| from[*pixel] != NONE).collect();
    while !border.is_empty() {
        let mut next = Vec::new();
        for pixel in border {
            let (x, y) = ((pixel % size) as i32, (pixel / size) as i32);
            for (dx, dy) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                    continue;
                }
                let neighbour = ny as usize * size + nx as usize;
                if from[neighbour] != NONE || owners[neighbour] == NO_OWNER {
                    continue;
                }
                from[neighbour] = from[pixel];
                let (source, target) = (pixel * 4, neighbour * 4);
                color.copy_within(source..source + 3, target);
                direction.copy_within(source..source + 3, target);
                for (_, image) in &mut packed {
                    image.copy_within(source..source + 4, target);
                }
                margin.push(neighbour);
                next.push(neighbour);
            }
        }
        border = next;
    }
    // The relief of the base goes to flat at the border of its island.
    let stitch = u32::from(STITCH);
    for (pixel, edge) in layout.edge().iter().enumerate() {
        let near = u32::from(*edge).min(stitch);
        if owners[pixel] == NO_OWNER || near == stitch {
            continue;
        }
        for channel in 0..3 {
            let value = &mut direction[pixel * 4 + channel];
            let mixed = u32::from(*value) * near + u32::from(FLAT[channel]) * (stitch - near);
            *value = ((mixed + stitch / 2) / stitch) as u8;
        }
    }
    stitch_seams(&mut color, layout.seams(), 3);
    for (_, image) in &mut packed {
        stitch_seams(image, layout.seams(), 4);
    }
    // Each layer over the base, in paint order. A layer fades to nothing at the border
    // of its island, where the other side of a seam has another image. A pixel that has
    // its paint from another pixel has the layer of that pixel.
    let fade = u32::from(FADE);
    let over = layers.iter().zip(runs).skip(1);
    for (layer, (paint, painted)) in over.flat_map(|(l, runs)| runs.iter().map(move |r| (l, r))) {
        // How much of the layer shows at a pixel.
        let near = |pixel: usize| match layer.over_seams {
            true => fade,
            false => u32::from(layout.fade()[pixel]),
        };
        let maps = maps_of(&painted.maps, &places);
        let (width, height) = (paint.size.0 as usize, paint.size.1 as usize);
        let own = (0..width * height).map(|index| (pixel_of(paint, index), index));
        let lent = margin.iter().filter_map(|pixel| {
            let source = from[*pixel] as usize;
            let column = (source % size).checked_sub(paint.origin.0 as usize)?;
            let row = (source / size).checked_sub(paint.origin.1 as usize)?;
            (column < width && row < height).then_some((*pixel, row * width + column))
        });
        for (pixel, index) in own.chain(lent) {
            let near = near(pixel);
            if near == 0 {
                continue;
            }
            let (at, target) = (index * 4, pixel * 4);
            let source = &painted.rgba[at..at + 4];
            let alpha = (u32::from(source[3]) * near + fade / 2) / fade;
            if alpha > 0 {
                for channel in 0..3 {
                    let mixed = u32::from(source[channel]) * alpha
                        + u32::from(color[target + channel]) * (255 - alpha);
                    color[target + channel] = ((mixed + 127) / 255) as u8;
                }
            }
            if let Some(normal) = painted.normal.as_ref().filter(|normal| normal[at + 3] != 0) {
                let own: [u8; 3] = normal[at..at + 3].try_into().expect("three bytes");
                if own != FLAT {
                    let faded: [u8; 3] = std::array::from_fn(|channel| {
                        let mixed = u32::from(own[channel]) * near
                            + u32::from(FLAT[channel]) * (fade - near);
                        ((mixed + fade / 2) / fade) as u8
                    });
                    let under: [u8; 3] = direction[target..target + 3]
                        .try_into()
                        .expect("three bytes");
                    direction[target..target + 3].copy_from_slice(&add_relief(under, faded));
                }
            }
            for (place, map) in maps.iter().filter(|(_, map)| map[at + 3] != 0) {
                let (kind, image, channel) = places[*place];
                let neutral = u32::from(kind.neutral()[0]);
                let value = (u32::from(map[at]) * near + neutral * (fade - near) + fade / 2) / fade;
                let out = &mut packed[image].1[target + channel];
                *out = if neutral == 255 {
                    ((u32::from(*out) * value + 127) / 255) as u8
                } else {
                    (*out).max(value as u8)
                };
            }
        }
    }
    // Both sides of a seam get the same paint of a layer that goes on over it, but each side
    // rounds the fine marks to its own pixels.
    let mut painted = layers.iter().zip(runs).filter(|(_, runs)| !runs.is_empty());
    if painted.any(|(layer, _)| layer.over_seams) {
        stitch_seams(&mut color, layout.seams(), 3);
        for (_, image) in &mut packed {
            stitch_seams(image, layout.seams(), 4);
        }
    }
    let mut maps = MaterialMaps {
        kinds,
        ..MaterialMaps::default()
    };
    for (image, pixels) in packed {
        maps.set(image, pixels);
    }
    SkinImage {
        color: Arc::new(color),
        normal: Arc::new(direction),
        maps,
    }
}

/// Move the first `channels` channels of each pixel near a seam to the mean of both
/// sides of the seam: the colour, or each packed map. Both sides read the image before
/// the change, so they get the same mean at the seam. The operations are the basic
/// operations of binary32.
fn stitch_seams(color: &mut [u8], seams: &[SeamPixel], channels: usize) {
    if seams.is_empty() {
        return;
    }
    let before = color.to_vec();
    let size = SIZE as i64;
    // The pixel at a point of the image, between the four nearest pixel centres.
    let sample = |point: human_core::Vec2| -> [f32; 4] {
        let (x, y) = (point.x - 0.5, point.y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let pixel = |dx: i64, dy: i64| {
            let column = (left as i64 + dx).clamp(0, size - 1);
            let row = (top as i64 + dy).clamp(0, size - 1);
            ((row * size + column) * 4) as usize
        };
        let corners = [pixel(0, 0), pixel(1, 0), pixel(0, 1), pixel(1, 1)];
        let weights = [
            (1.0 - fx) * (1.0 - fy),
            fx * (1.0 - fy),
            (1.0 - fx) * fy,
            fx * fy,
        ];
        std::array::from_fn(|channel| {
            corners
                .iter()
                .zip(weights)
                .map(|(at, weight)| f32::from(before[at + channel]) * weight)
                .sum()
        })
    };
    for seam in seams {
        let (own, twin) = (sample(seam.own), sample(seam.twin));
        let weight = f32::from(seam.weight) / 255.0;
        let at = seam.pixel as usize * 4;
        for channel in 0..channels {
            let mean = (own[channel] + twin[channel]) * 0.5;
            let value = f32::from(before[at + channel]) + (mean - own[channel]) * weight;
            color[at + channel] = value.round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Add the relief of a layer to a direction: the slopes add. A flat layer changes
/// nothing, and a flat base takes the direction of the layer. The operations are the
/// basic operations of binary32, which give the same result on each platform.
fn add_relief(base: [u8; 3], relief: [u8; 3]) -> [u8; 3] {
    if relief == FLAT {
        return base;
    }
    if base == FLAT {
        return relief;
    }
    let decode = |byte: u8| f32::from(byte) / 127.5 - 1.0;
    let (a, b) = (base.map(decode), relief.map(decode));
    let sum = [
        a[0] * b[2] + b[0] * a[2],
        a[1] * b[2] + b[1] * a[2],
        a[2] * b[2],
    ];
    let length = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
    if length <= 0.0 || sum[2] <= 0.0 {
        return base;
    }
    // The encoding of the Infinite Props normal images.
    let encode = |value: f32| {
        let byte = (128.0 + 127.5 * value.abs()).min(255.0).floor() as u8;
        if value < 0.0 { 255 - byte } else { byte }
    };
    sum.map(|value| encode(value / length))
}

/// Painted skins, kept by the identity of their request, up to a limit of bytes. A
/// human that is built again for new clothes or a new pose gets its skin from here.
#[derive(Debug)]
pub struct SkinCache {
    limit: usize,
    state: Mutex<CacheState>,
}

#[derive(Debug, Default)]
struct CacheState {
    // One in-progress result per effective skin, including requests too large
    // for the idle cache. Different skins can still paint concurrently.
    painting: BTreeMap<ContentDigest, std::sync::Weak<std::sync::OnceLock<HumanResult<SkinImage>>>>,
    images: BTreeMap<ContentDigest, SkinImage>,
    /// The keys from the oldest use to the newest use.
    order: VecDeque<ContentDigest>,
    bytes: usize,
}

impl SkinCache {
    /// A cache that keeps at most `limit` bytes of images. A limit that is less than
    /// one skin keeps nothing.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            state: Mutex::default(),
        }
    }

    /// The number of skins in the cache, and their bytes.
    pub fn usage(&self) -> (usize, usize) {
        let state = self.lock();
        (state.images.len(), state.bytes)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CacheState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The skin of a request: from the cache, or painted now and then kept.
    pub fn paint(&self, request: &SkinRequest<'_>) -> HumanResult<SkinImage> {
        self.get_or_paint(request, || paint(request))
    }

    fn get_or_paint(
        &self,
        request: &SkinRequest<'_>,
        paint: impl FnOnce() -> HumanResult<SkinImage>,
    ) -> HumanResult<SkinImage> {
        let key = request.key()?;
        let pending = {
            let mut state = self.lock();
            if let Some(image) = state.images.get(&key).cloned() {
                state.order.retain(|other| *other != key);
                state.order.push_back(key);
                return Ok(image);
            }
            state.painting.retain(|_, entry| entry.strong_count() > 0);
            let slot = state.painting.entry(key).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let pending = Arc::new(std::sync::OnceLock::new());
                *slot = Arc::downgrade(&pending);
                pending
            })
        };
        let image = pending.get_or_init(paint).clone()?;
        let mut state = self.lock();
        if image.bytes() <= self.limit && !state.images.contains_key(&key) {
            state.bytes += image.bytes();
            state.images.insert(key, image.clone());
            state.order.push_back(key);
            while state.bytes > self.limit {
                let Some(oldest) = state.order.pop_front() else {
                    break;
                };
                if let Some(removed) = state.images.remove(&oldest) {
                    state.bytes -= removed.bytes();
                }
            }
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests;
