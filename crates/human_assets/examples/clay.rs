//! Sews garments on their forms and draws them as clay, without a GPU. For authors of patterns.
//!
//! `clay OUT.png [--body RECIPE] [--programs DIR] [--keep DIR] [--wire] [--view YAW,PITCH,CX,CY,CZ,HEIGHT]... GARMENT...`
//!
//! A garment is sewn over the same garments as in the wardrobe, but only the named ones are
//! drawn. `--programs` takes changed programs from another folder. `--keep` stores the garments,
//! so that the next run sews only those that changed.
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets, export::encode_png, package::merge_catalogs,
    source::dress_form,
};
use human_clothes::{
    tailor::{Form, Pattern, Under, finish, program, settle},
    wardrobe::{FormKind, GARMENTS, Garment},
};
use human_core::{AssetId, ContentDigest, HumanRecipe, Vec2, Vec3, deform::deform_recipe};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

type Failure = Box<dyn std::error::Error + Send + Sync>;
/// The triangles of a garment that stay visible, its points and its color.
type Layer<'a> = (Vec<[u32; 3]>, &'a [Vec3], Vec3);

struct Model<'a> {
    points: &'a [Vec3],
    triangles: &'a [[u32; 3]],
    color: Vec3,
}

#[derive(Clone, Copy)]
struct View {
    yaw: f32,
    pitch: f32,
    center: Vec3,
    height: f32,
}

const SIZE: (usize, usize) = (560, 860);
const SS: usize = 3;

fn draw(models: &[Model<'_>], view: View, wire: bool) -> Vec<[f32; 3]> {
    let (w, h) = (SIZE.0 * SS, SIZE.1 * SS);
    let (sy, cy) = view.yaw.to_radians().sin_cos();
    let (sp, cp) = view.pitch.to_radians().sin_cos();
    let away = Vec3::new(sy * cp, sp, cy * cp);
    let right = Vec3::new(cy, 0., -sy);
    let up = away.cross(right);
    let scale = h as f32 / view.height;
    let light = (right * -0.5 + up * 0.62 + away * 0.6).normalize();
    let fill = (right * 0.8 + up * 0.1 + away * 0.5).normalize();
    let mut depth = vec![f32::NEG_INFINITY; w * h];
    let mut image = vec![[0.90f32, 0.90, 0.90]; w * h];
    for model in models {
        let mut normals = vec![Vec3::ZERO; model.points.len()];
        for t in model.triangles {
            let [a, b, c] = t.map(|i| model.points[i as usize]);
            let n = (b - a).cross(c - a);
            for i in t {
                normals[*i as usize] += n;
            }
        }
        for t in model.triangles {
            let p = t.map(|i| {
                let q = model.points[i as usize] - view.center;
                Vec3::new(
                    w as f32 / 2. + q.dot(right) * scale,
                    h as f32 / 2. - q.dot(up) * scale,
                    q.dot(away),
                )
            });
            let n = t.map(|i| normals[i as usize].normalize_or_zero());
            let area = (p[1] - p[0]).truncate().perp_dot((p[2] - p[0]).truncate());
            if area.abs() < 1e-6 {
                continue;
            }
            let low = p[0].min(p[1]).min(p[2]).max(Vec3::ZERO);
            let high = p[0].max(p[1]).max(p[2]);
            for y in low.y as usize..=(high.y.max(0.) as usize).min(h - 1) {
                for x in low.x as usize..=(high.x.max(0.) as usize).min(w - 1) {
                    let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let a = (p[1].truncate() - q).perp_dot(p[2].truncate() - q) / area;
                    let b = (p[2].truncate() - q).perp_dot(p[0].truncate() - q) / area;
                    let c = 1. - a - b;
                    if a < 0. || b < 0. || c < 0. {
                        continue;
                    }
                    let z = p[0].z * a + p[1].z * b + p[2].z * c;
                    let i = y * w + x;
                    if z <= depth[i] {
                        continue;
                    }
                    depth[i] = z;
                    let mut normal = (n[0] * a + n[1] * b + n[2] * c).normalize_or_zero();
                    let mut color = model.color;
                    if wire {
                        let edge = a.min(b).min(c) * area.abs().sqrt();
                        if edge < 0.7 {
                            color *= 0.45;
                        }
                    }
                    if normal.dot(away) < 0. {
                        normal = -normal;
                        color *= 0.55;
                    }
                    let shade = 0.75 * normal.dot(light).max(0.)
                        + 0.2 * normal.dot(fill).max(0.)
                        + 0.16 * (0.6 + 0.4 * normal.y);
                    image[i] = (color * shade).to_array();
                }
            }
        }
    }
    let mut out = vec![[0f32; 3]; SIZE.0 * SIZE.1];
    for (i, pixel) in out.iter_mut().enumerate() {
        let (x, y) = (i % SIZE.0, i / SIZE.0);
        for dy in 0..SS {
            for dx in 0..SS {
                let from = image[(y * SS + dy) * w + x * SS + dx];
                for (p, f) in pixel.iter_mut().zip(from) {
                    *p += f / (SS * SS) as f32;
                }
            }
        }
    }
    out
}

/// A sewn garment: the cloth for the garments over it, and the finished mesh.
#[derive(Default)]
struct Made {
    digest: String,
    cloth: Vec<Vec3>,
    whole: Vec<[u32; 3]>,
    hanging: Vec<[u32; 3]>,
    points: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    /// The three vertices of the model that each point follows.
    bound: Vec<[u32; 3]>,
    hidden: Vec<u32>,
}

impl Made {
    fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut words: Vec<u32> = Vec::new();
        for list in [&self.cloth, &self.points] {
            words.push(list.len() as u32);
            words.extend(list.iter().flat_map(|p| p.to_array().map(f32::to_bits)));
        }
        for list in [&self.whole, &self.hanging, &self.triangles, &self.bound] {
            words.push(list.len() as u32);
            words.extend(list.iter().flatten());
        }
        words.push(self.hidden.len() as u32);
        words.extend(&self.hidden);
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        std::fs::write(path, bytes)
    }

    fn load(path: &Path, digest: String) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let mut words = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b));
        let mut list = |width: usize| -> Option<Vec<u32>> {
            let count = words.next()? as usize * width;
            Some(words.by_ref().take(count).collect())
        };
        let points = |list: Vec<u32>| -> Vec<Vec3> {
            let point = |p: &[u32; 3]| Vec3::from_array(p.map(f32::from_bits));
            list.as_chunks::<3>().0.iter().map(point).collect()
        };
        let triples = |list: Vec<u32>| list.as_chunks::<3>().0.to_vec();
        Some(Self {
            digest,
            cloth: points(list(3)?),
            points: points(list(3)?),
            whole: triples(list(3)?),
            hanging: triples(list(3)?),
            triangles: triples(list(3)?),
            bound: triples(list(3)?),
            hidden: list(1)?,
        })
    }
}

struct Room {
    model: human_assets::data::ImportedModel,
    core: ValidatedPackage,
    /// One body for all garments, in place of their forms.
    body: Option<Vec<Vec3>>,
    forms: [OnceLock<Result<Form, String>>; 2],
    garments: Vec<(&'static Garment, Vec<u8>)>,
    made: Vec<OnceLock<Result<Made, String>>>,
    keep: Option<PathBuf>,
    /// Part of each digest: the tailor itself and the body.
    base: Vec<u8>,
}

impl Room {
    fn form(&self, kind: FormKind) -> Result<&Form, String> {
        self.forms[kind as usize]
            .get_or_init(|| match &self.body {
                Some(body) => Form::new(&self.model.base, body).map_err(|e| e.to_string()),
                None => dress_form(&self.core, &self.model, kind).map_err(|e| e.to_string()),
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The garments under this one, by their place in the list.
    fn under(&self, k: usize) -> Vec<usize> {
        let garment = self.garments[k].0;
        (0..self.garments.len())
            .filter(|&i| garment.over.contains(&self.garments[i].0.name))
            .collect()
    }

    fn made(&self, k: usize) -> Result<&Made, String> {
        self.made[k]
            .get_or_init(|| {
                self.sew(k)
                    .map_err(|e| format!("{}: {e}", self.garments[k].0.name))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn sew(&self, k: usize) -> Result<Made, Failure> {
        let start = std::time::Instant::now();
        let (garment, bytes) = &self.garments[k];
        let name = garment.name;
        let below = self
            .under(k)
            .into_iter()
            .map(|i| self.made(i))
            .collect::<Result<Vec<_>, _>>()?;
        let mut all = self.base.clone();
        all.push(garment.form as u8);
        all.extend(bytes);
        for (input, value) in garment.inputs {
            all.extend(input.as_bytes());
            all.extend(value.to_le_bytes());
        }
        for other in &below {
            all.extend(other.digest.as_bytes());
        }
        let digest = ContentDigest::of(&all).to_string();
        let path = self
            .keep
            .as_ref()
            .map(|dir| dir.join(format!("{digest}.cloth")));
        if let Some(made) = path.as_ref().and_then(|p| Made::load(p, digest.clone())) {
            return Ok(made);
        }
        let generated = program::run(bytes, garment.inputs)?;
        let pattern = Pattern::from_lists(&program::lists(&generated)?)?;
        let form = self.form(garment.form)?;
        let under: Vec<Under<'_>> = below
            .iter()
            .map(|m| Under {
                points: &m.cloth,
                triangles: &m.whole,
                hanging: &m.hanging,
            })
            .collect();
        let settled = settle(&pattern, form, &under)?;
        let shell = finish(&pattern, &settled, form);
        eprintln!(
            "{name}: {} triangles from {}, strain {:.0}% mean {:.2}%, {:.1} s",
            shell.triangles.len(),
            settled.triangles.len(),
            settled.strain.0 * 100.,
            settled.strain.1 * 100.,
            start.elapsed().as_secs_f32()
        );
        let triangles = shell.triangles.iter().map(|t| t.map(|c| c[0])).collect();
        let (mesh, fitted) = shell.fit(name, "Torso", &pattern, form)?;
        let made = Made {
            digest,
            hanging: settled.hanging(),
            whole: settled.triangles,
            cloth: settled.points,
            points: mesh.positions,
            triangles,
            bound: fitted.bindings.iter().map(|b| b.vertices).collect(),
            hidden: fitted.delete_vertices,
        };
        if let Some(path) = path {
            made.save(&path)?;
        }
        Ok(made)
    }
}

fn main() -> Result<(), Failure> {
    let mut args = std::env::args().skip(1);
    let output = args.next().ok_or("no output")?;
    let mut names = Vec::new();
    let mut folder = PathBuf::from("crates/human_clothes/programs");
    let mut views = Vec::new();
    let mut body = None;
    let mut keep = None;
    let mut wire = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--view" => {
                let v: Vec<f32> = args
                    .next()
                    .ok_or("no view")?
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()?;
                views.push(View {
                    yaw: v[0],
                    pitch: v[1],
                    center: Vec3::new(v[2], v[3], v[4]),
                    height: v[5],
                });
            }
            "--body" => body = args.next(),
            "--keep" => {
                let dir = PathBuf::from(args.next().ok_or("no folder")?);
                std::fs::create_dir_all(&dir)?;
                keep = Some(dir);
            }
            "--programs" => folder = args.next().ok_or("no folder")?.into(),
            "--wire" => wire = true,
            name => names.push(name.to_string()),
        }
    }
    if let Some(name) = names.iter().find(|n| GARMENTS.iter().all(|g| g.name != *n)) {
        return Err(format!("the wardrobe has no garment {name}").into());
    }
    let drawn = |g: &Garment| names.iter().any(|name| name == g.name);
    // A garment is sewn over the same garments as in the wardrobe, whether they are drawn or not.
    let mut needed: Vec<&str> = names.iter().map(String::as_str).collect();
    for garment in GARMENTS.iter().rev() {
        if needed.contains(&garment.name) {
            needed.extend(garment.over);
        }
    }
    let garments = GARMENTS
        .iter()
        .filter(|g| needed.contains(&g.name))
        .map(|g| {
            let path = folder.join("patterns").join(format!("{}.iprop", g.file));
            Ok((g, std::fs::read(path)?))
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    if views.is_empty() {
        for yaw in [0., 90., 180.] {
            views.push(View {
                yaw,
                pitch: 0.,
                center: Vec3::new(0., 0.0, 0.03),
                height: 1.75,
            });
        }
    }
    let root = Path::new("assets/packs");
    let core = ValidatedPackage::open(
        &root.join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )?;
    let id: AssetId = "human.core/models/hm08".parse()?;
    let model = core.load_model(&id)?;
    let body = match body {
        None => None,
        Some(path) => {
            let recipe = HumanRecipe::from_json(&std::fs::read_to_string(path)?)?;
            let catalog = merge_catalogs(std::slice::from_ref(&core))?;
            let assets = body_assets(&model, &core.load_targets(&id)?)?;
            let mut recipe = recipe.into_recipe();
            recipe.geometry.origin = human_core::recipe::Origin::Source;
            let body = deform_recipe(
                &recipe,
                &catalog.models[&id],
                &model.base.logical_positions,
                &model.base.visible_body_vertices,
                &assets,
                ContentDigest([0; 32]),
            )?;
            Some(body.logical_positions)
        }
    };
    let mut base = std::fs::read(std::env::current_exe()?)?;
    for p in body.iter().flatten() {
        base.extend(p.to_array().iter().flat_map(|v| v.to_le_bytes()));
    }
    let room = Room {
        made: garments.iter().map(|_| OnceLock::new()).collect(),
        base: ContentDigest::of(&base).0.to_vec(),
        forms: Default::default(),
        garments,
        model,
        core,
        body,
        keep,
    };
    std::thread::scope(|scope| {
        for k in 0..room.garments.len() {
            let room = &room;
            scope.spawn(move || room.made(k).map(|_| ()));
        }
    });
    // A garment hides the parts of the body and of the garments that it covers.
    let kind = room.garments.first().ok_or("name a garment")?.0.form;
    let positions = room.form(kind)?.positions().to_vec();
    let mut masked = vec![false; positions.len()];
    let colors = [
        Vec3::new(0.93, 0.90, 0.82),
        Vec3::new(0.62, 0.47, 0.40),
        Vec3::new(0.50, 0.56, 0.62),
        Vec3::new(0.70, 0.66, 0.50),
        Vec3::new(0.46, 0.38, 0.36),
        Vec3::new(0.72, 0.55, 0.42),
    ];
    let mut visible: Vec<Layer<'_>> = Vec::new();
    let mut layers: Vec<usize> = (0..room.garments.len())
        .filter(|k| drawn(room.garments[*k].0))
        .collect();
    layers.sort_by_key(|k| std::cmp::Reverse(room.garments[*k].0.z_depth));
    for k in layers {
        let made = room.made(k)?;
        let covered: Vec<bool> = made
            .bound
            .iter()
            .map(|b| b.iter().all(|v| masked[*v as usize]))
            .collect();
        let kept = made.triangles.iter().copied();
        let kept = kept.filter(|t| !t.iter().all(|i| covered[*i as usize]));
        visible.push((kept.collect(), &made.points, colors[k % colors.len()]));
        for v in &made.hidden {
            masked[*v as usize] = true;
        }
    }
    let skin = room
        .model
        .base
        .polygons
        .iter()
        .filter(|p| p.group == "body");
    let skin: Vec<[u32; 3]> = skin
        .flat_map(|p| {
            let ids: Vec<u32> = p.corners.iter().map(|c| c.logical_vertex).collect();
            (1..ids.len() - 1)
                .map(|k| [ids[0], ids[k], ids[k + 1]])
                .collect::<Vec<_>>()
        })
        .filter(|t| !t.iter().all(|i| masked[*i as usize]))
        .collect();
    visible.push((skin, &positions, Vec3::new(0.86, 0.70, 0.60)));
    let models: Vec<Model<'_>> = visible
        .iter()
        .map(|(triangles, points, color)| Model {
            points,
            triangles,
            color: *color,
        })
        .collect();
    let images: Vec<Vec<[f32; 3]>> = std::thread::scope(|scope| {
        let threads: Vec<_> = views
            .iter()
            .map(|view| scope.spawn(|| draw(&models, *view, wire)))
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap_or_default())
            .collect()
    });
    let (w, h) = (SIZE.0 * views.len(), SIZE.1);
    let mut rgba = vec![255u8; w * h * 4];
    for (k, image) in images.into_iter().enumerate() {
        for (i, pixel) in image.into_iter().enumerate() {
            let (x, y) = (i % SIZE.0 + k * SIZE.0, i / SIZE.0);
            for c in 0..3 {
                let v = pixel[c].clamp(0., 1.).powf(1. / 1.6);
                rgba[(y * w + x) * 4 + c] = (v * 255.) as u8;
            }
        }
    }
    std::fs::write(&output, encode_png(w as u32, h as u32, &rgba)?)?;
    Ok(())
}
