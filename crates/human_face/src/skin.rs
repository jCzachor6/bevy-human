//! The painted skin of the body.
//!
//! One program rolls the skin tone. Then each program of each layer paints one region
//! for the right side of the human, and the images are put into the skin image through
//! the layout of the base model: a pixel copy for the right side, the mirror image for
//! the left side. A layer that is painted for each side has a second run for the left
//! side. The result has two images: the colour and the normal directions.

use crate::{Failure, PaintInput, PaintJob, Painted, run, typed_inputs};
use human_core::{
    ContentDigest, ErrorCode, HumanError, HumanResult,
    recipe::{FaceInput, Skin},
    skin::{
        BAND_OVERLAP, FADE, INPUTS, LAYERS, Layer, Layout, NO_OWNER, PLACEMENTS, Program, Region,
        SIZE, STITCH, SeamPixel, TONE, image_key, seed,
    },
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// The limit of native work steps for one skin program. The largest program uses less
/// than a tenth of it.
const WORK_LIMIT: u64 = 1_000_000_000;
/// A flat direction of a normal image.
const FLAT: [u8; 3] = [128, 128, 255];

/// The two images of a painted skin. Each has `human_core::skin::SIZE` pixels at each
/// side, as tight RGBA8 rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinImage {
    /// The colour: sRGB, opaque.
    pub color: Arc<Vec<u8>>,
    /// The normal directions: red is x to the right, green is y up, blue is z to the
    /// viewer, and `(128, 128, 255)` is flat. The values are linear data.
    pub normal: Arc<Vec<u8>>,
}

impl SkinImage {
    /// The memory of the two images, in bytes.
    pub fn bytes(&self) -> usize {
        self.color.len() + self.normal.len()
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
    /// The run for the left side of a layer that is painted for each side.
    left: bool,
    seed: u32,
    inputs: Vec<(&'a str, PaintInput)>,
}

/// The image of one layer for one region and one side: the canvas of the region.
struct Canvas {
    width: usize,
    color: Vec<u8>,
    normal: Option<Vec<u8>>,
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
    let tone = runner(&PaintJob {
        name: "skin/tone",
        program: table.tone,
        digest: ContentDigest::of(table.tone),
        seed: skin_seed,
        inputs: &tone_inputs,
        work_limit: None,
    })
    .map_err(|failure| failure.at("/skin", "skin tone"))?;
    let tone: [u8; 3] = tone.rgba[..3].try_into().expect("an image has a pixel");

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
            if chosen.is_some_and(|chosen| !chosen.enabled) {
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
            for left in [false, true] {
                if left && !layer.each_side {
                    continue;
                }
                let mut inputs = common.to_vec();
                inputs.push(("side", PaintInput::Number(f32::from(u8::from(left)))));
                inputs.extend(layer_inputs.iter().copied());
                tasks.push(Task {
                    layer: index,
                    program,
                    left,
                    seed: layer_seed,
                    inputs,
                });
            }
        }
    }
    let painted = run_all(&tasks, request.threads, runner);
    // The canvases of each layer: `[layer][side][region]`.
    let mut canvases: Vec<[BTreeMap<Region, Canvas>; 2]> =
        layers.iter().map(|_| Default::default()).collect();
    for (task, painted) in tasks.iter().zip(painted) {
        let place = pointer(layers, task.layer);
        let painted = painted.map_err(|failure| failure.at(&place, task.program.name))?;
        put(
            &mut canvases[task.layer][usize::from(task.left)],
            &layers[task.layer],
            task.program,
            painted,
            // Only the base has no gap: it starts as the plain tone.
            (task.layer == 0).then_some(tone),
        )
        .map_err(|message| failed(&place, message))?;
    }
    Ok(compose(request.layout, layers, tone, &canvases))
}

/// Put the image of one program on the canvas of its region. A program that paints its
/// full canvas gives its image to the canvas. A band of rows is copied onto a canvas
/// that is the plain tone for the base and transparent for each other layer.
fn put(
    canvases: &mut BTreeMap<Region, Canvas>,
    layer: &Layer,
    program: &Program,
    painted: Painted,
    tone: Option<[u8; 3]>,
) -> Result<(), String> {
    let (width, height) = program.region.size();
    if painted.width != width || program.top + painted.height > height {
        return Err(format!(
            "the program {} painted {} x {} pixels for a canvas of {width} x {height} from the row {}",
            program.name, painted.width, painted.height, program.top
        ));
    }
    if painted.height == height {
        canvases.insert(
            program.region,
            Canvas {
                width: width as usize,
                color: painted.rgba,
                normal: painted.normal,
            },
        );
        return Ok(());
    }
    // A band owns the rows from the middle of the rows that it shares with the band
    // before it to the middle of the rows that it shares with the band after it.
    let bands: Vec<&Program> = layer
        .programs
        .iter()
        .filter(|other| other.region == program.region)
        .collect();
    let own = bands
        .iter()
        .position(|other| std::ptr::eq(*other, program))
        .expect("a program of its layer");
    let first = program.top + if own == 0 { 0 } else { BAND_OVERLAP / 2 };
    let last = bands
        .get(own + 1)
        .map_or(program.top + painted.height, |next| {
            next.top + BAND_OVERLAP / 2
        });
    if last > program.top + painted.height || first >= last {
        return Err(format!(
            "the program {} does not paint its rows {first} to {last}",
            program.name
        ));
    }
    let pixels = (width * height) as usize;
    let canvas = canvases.entry(program.region).or_insert_with(|| Canvas {
        width: width as usize,
        color: match tone {
            Some(tone) => [tone[0], tone[1], tone[2], 255].repeat(pixels),
            None => vec![0; pixels * 4],
        },
        normal: None,
    });
    let row = width as usize * 4;
    let rows = |first: u32, last: u32| first as usize * row..last as usize * row;
    let local = rows(first - program.top, last - program.top);
    canvas.color[rows(first, last)].copy_from_slice(&painted.rgba[local.clone()]);
    if let Some(normal) = painted.normal {
        let target = canvas
            .normal
            .get_or_insert_with(|| [FLAT[0], FLAT[1], FLAT[2], 255].repeat(pixels));
        target[rows(first, last)].copy_from_slice(&normal[local]);
    }
    Ok(())
}

/// Run each task. At most `threads` programs run at the same time; the results have
/// the order of the tasks.
fn run_all(
    tasks: &[Task<'_>],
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
            let result = runner(&PaintJob {
                name: &name,
                program: task.program.bytes,
                digest: ContentDigest::of(task.program.bytes),
                seed: task.seed,
                inputs: &task.inputs,
                work_limit: Some(WORK_LIMIT),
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

/// Put the canvases into the skin image. A pixel without an owner has the plain tone
/// and a flat direction.
///
/// First the base: a pixel copy of the canvas of its placement. At a seam of the body
/// the colours of both sides go to their mean, and the relief goes to flat. Then each
/// other layer over it, which fades to nothing at the border of its island.
fn compose(
    layout: &Layout,
    layers: &[Layer],
    tone: [u8; 3],
    canvases: &[[BTreeMap<Region, Canvas>; 2]],
) -> SkinImage {
    let pixels = (SIZE * SIZE) as usize;
    let mut color = [tone[0], tone[1], tone[2], 255].repeat(pixels);
    // The directions before the turn of the placement.
    let mut direction = [FLAT[0], FLAT[1], FLAT[2], 255].repeat(pixels);
    // For each placement: the canvas of the base, and the canvas of each other layer in
    // paint order. A layer that is painted one time has its canvas at the right side.
    let sources: Vec<(Option<&Canvas>, Vec<&Canvas>)> = PLACEMENTS
        .iter()
        .map(|placement| {
            let canvas = |layer: usize| {
                let side = usize::from(placement.left && layers[layer].each_side);
                canvases[layer][side].get(&placement.region)
            };
            (canvas(0), (1..layers.len()).filter_map(canvas).collect())
        })
        .collect();
    // The place of a pixel on the canvases of its placement.
    let place = |index: usize, owner: u8| {
        let (x, y) = (index as u32 % SIZE, index as u32 / SIZE);
        PLACEMENTS[owner as usize].canvas_clamped(x, y)
    };
    let stitch = u32::from(STITCH);
    for (index, (owner, edge)) in layout.owners().iter().zip(layout.edge()).enumerate() {
        if *owner == NO_OWNER {
            continue;
        }
        let Some(base) = sources[*owner as usize].0 else {
            continue;
        };
        let (column, row) = place(index, *owner);
        let at = (row as usize * base.width + column as usize) * 4;
        let target = index * 4;
        color[target..target + 3].copy_from_slice(&base.color[at..at + 3]);
        if let Some(normal) = &base.normal {
            // The relief of the base goes to flat at the border of its island.
            let near = u32::from(*edge).min(stitch);
            for channel in 0..3 {
                let mixed = u32::from(normal[at + channel]) * near
                    + u32::from(FLAT[channel]) * (stitch - near);
                direction[target + channel] = ((mixed + stitch / 2) / stitch) as u8;
            }
        }
    }
    stitch_seams(&mut color, layout.seams());
    let fade = u32::from(FADE);
    for (index, (owner, edge)) in layout.owners().iter().zip(layout.edge()).enumerate() {
        if *owner == NO_OWNER {
            continue;
        }
        let target = index * 4;
        let mut out: [u8; 3] = color[target..target + 3].try_into().expect("three bytes");
        let mut turned: [u8; 3] = direction[target..target + 3]
            .try_into()
            .expect("three bytes");
        // A layer over the base fades to nothing at the border of its island, where
        // the other side of a seam has another image.
        let near = u32::from(*edge).min(fade);
        let over = &sources[*owner as usize].1;
        if near > 0 && !over.is_empty() {
            let (column, row) = place(index, *owner);
            for layer in over {
                let at = (row as usize * layer.width + column as usize) * 4;
                let source = &layer.color[at..at + 4];
                let alpha = (u32::from(source[3]) * near + fade / 2) / fade;
                if alpha > 0 {
                    for channel in 0..3 {
                        let mixed = u32::from(source[channel]) * alpha
                            + u32::from(out[channel]) * (255 - alpha);
                        out[channel] = ((mixed + 127) / 255) as u8;
                    }
                }
                if let Some(relief) = &layer.normal {
                    let relief: [u8; 3] = relief[at..at + 3].try_into().expect("three bytes");
                    if relief != FLAT {
                        let faded = std::array::from_fn(|channel| {
                            let mixed = u32::from(relief[channel]) * near
                                + u32::from(FLAT[channel]) * (fade - near);
                            ((mixed + fade / 2) / fade) as u8
                        });
                        turned = add_relief(turned, faded);
                    }
                }
            }
        }
        let [red, green] = PLACEMENTS[*owner as usize].turn([turned[0], turned[1]]);
        color[target..target + 3].copy_from_slice(&out);
        direction[target..target + 3].copy_from_slice(&[red, green, turned[2]]);
    }
    SkinImage {
        color: Arc::new(color),
        normal: Arc::new(direction),
    }
}

/// Move the colour of each pixel near a seam to the mean of the colours of both sides
/// of the seam. Both sides read the image before the change, so they get the same mean
/// at the seam. The operations are the basic operations of binary32.
fn stitch_seams(color: &mut [u8], seams: &[SeamPixel]) {
    if seams.is_empty() {
        return;
    }
    let before = color.to_vec();
    let size = SIZE as i64;
    // The colour at a point of the image, between the four nearest pixel centres.
    let sample = |point: human_core::Vec2| -> [f32; 3] {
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
        for channel in 0..3 {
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
        {
            let mut state = self.lock();
            if let Some(image) = state.images.get(&key).cloned() {
                state.order.retain(|other| *other != key);
                state.order.push_back(key);
                return Ok(image);
            }
        }
        // The cache is not locked while the programs run: other humans paint at the
        // same time.
        let image = paint()?;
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
