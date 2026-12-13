//! Selection of the tinyNeDO network kernels on the render device.
//!
//! The generated pipelines are created on the render thread, one per frame. Until they all exist and a forward of the
//! upstream cloth_hang input matches the FP32 golden on this device, every solver uses the existing
//! kernels. A solver switches between two frames. Both kernel sets read and write the same history
//! and scale buffers, so the simulation continues without a reset.
use super::gpu::{self, Active, Builder, Compiled, Kind};
use bevy::prelude::*;
use bytemuck::cast_slice;
use std::sync::{Arc, Mutex};
use wgpu as w;

/// The environment variable that overrides [`HumanTinyNedoBackend`] for debugging.
pub const BACKEND_VARIABLE: &str = "BEVY_HUMAN_TINYNEDO_BACKEND";

const CHECKPOINT: &str = "tinyNeDO v3 w32 at f75915d6 (FP32 SHA-256 72b518e2)";

/// Selects the GPU kernels of the tinyNeDO network for every shirt, Jelly and hair solver.
///
/// Insert the resource to override the default. The environment variable
/// `BEVY_HUMAN_TINYNEDO_BACKEND` (`auto`, `existing`, `specialized`, `fallback8` or `dense`) takes
/// precedence, for debugging. All choices run the same trained model. Changes apply between two
/// frames without a reset. The log names the kernels in use and the reason once per change.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HumanTinyNedoBackend {
    /// The validated choice for the device. At present this is [`Self::Existing`] on every device,
    /// see the integration report.
    #[default]
    Auto,
    /// The original bevy-human kernels. FP16 weights when the device enables `SHADER_F16`,
    /// otherwise FP32 weights. Needs 8 storage buffers per shader stage.
    Existing,
    /// The generated C-SPECIALIZED Strict V3 kernels with FP32 literal weights, 10 dispatches.
    /// Needs 10 storage buffers per shader stage; with 8 or 9 it uses [`Self::Fallback8`].
    Specialized,
    /// The generated split schedule of the specialized kernels, 12 dispatches, at most 7 storage
    /// buffers per entry point. Needs 8 storage buffers per shader stage.
    Fallback8,
    /// The generated dense strict kernels that read FP32 weights from a buffer. For diagnostics.
    /// Needs 10 storage buffers per shader stage.
    StrictDense,
}

impl HumanTinyNedoBackend {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "auto" => Self::Auto,
            "existing" => Self::Existing,
            "specialized" => Self::Specialized,
            "fallback8" => Self::Fallback8,
            "dense" | "strict_dense" | "strictdense" => Self::StrictDense,
            _ => return None,
        })
    }
}

/// The resolved target for a device: generated kernels or none, and the reason.
pub(super) fn resolve(
    request: HumanTinyNedoBackend,
    storage_limit: u32,
    failed: &dyn Fn(Kind) -> Option<String>,
) -> (Option<Kind>, String) {
    use HumanTinyNedoBackend as B;
    let ladder: &[Kind] = match request {
        B::Existing => return (None, "requested".into()),
        B::Auto => {
            return (
                None,
                "automatic choice: the generated kernels are opt-in on every device".into(),
            );
        }
        B::Specialized => &[Kind::Specialized, Kind::Fallback8],
        B::Fallback8 => &[Kind::Fallback8],
        B::StrictDense => &[Kind::Dense],
    };
    let mut notes = Vec::new();
    for &kind in ladder {
        if storage_limit < kind.storage_buffers() {
            notes.push(format!(
                "{} needs {} storage buffers per shader stage, the device allows {storage_limit}",
                kind.name(),
                kind.storage_buffers()
            ));
        } else if let Some(reason) = failed(kind) {
            notes.push(format!("{} failed: {reason}", kind.name()));
        } else {
            notes.insert(0, format!("requested {request:?}"));
            return (Some(kind), notes.join("; "));
        }
    }
    (None, notes.join("; "))
}

/// The debug override, read once.
fn environment() -> Option<HumanTinyNedoBackend> {
    static VALUE: std::sync::OnceLock<Option<HumanTinyNedoBackend>> = std::sync::OnceLock::new();
    *VALUE.get_or_init(|| {
        let text = std::env::var(BACKEND_VARIABLE).ok()?;
        let parsed = HumanTinyNedoBackend::parse(&text);
        if parsed.is_none() {
            warn!("ignoring {BACKEND_VARIABLE}={text}: use auto, existing, specialized, fallback8 or dense");
        }
        parsed
    })
}

type Readback = Arc<Mutex<Option<Result<Vec<f32>, String>>>>;

enum Stage {
    Compiling(Builder),
    Checking(Arc<Compiled>, Readback, w::Buffer),
    Ready(Arc<Compiled>),
}

/// Render-world state for one render device.
#[derive(Default)]
pub(super) struct Generated {
    stage: Option<Stage>,
    target: Option<Kind>,
    /// The first choice for the request and device, before any failure.
    #[cfg(test)]
    wanted: Option<Kind>,
    /// Make the self-test fail, to test the failure path.
    #[cfg(test)]
    pub reject_self_test: bool,
    failed: Vec<(Kind, String)>,
    logged: Option<(HumanTinyNedoBackend, Option<Kind>, bool)>,
}

impl Generated {
    /// Advance compilation and the self-test. Return the kernels that solvers should use now.
    pub fn update(
        &mut self,
        requested: HumanTinyNedoBackend,
        d: &w::Device,
        encoder: &mut w::CommandEncoder,
    ) -> Option<Arc<Compiled>> {
        let request = environment().unwrap_or(requested);
        let limit = d.limits().max_storage_buffers_per_shader_stage;
        let failed = |kind: Kind| {
            self.failed
                .iter()
                .find(|(k, _)| *k == kind)
                .map(|(_, reason)| reason.clone())
        };
        let (target, reason) = resolve(request, limit, &failed);
        self.target = target;
        #[cfg(test)]
        {
            self.wanted = resolve(request, limit, &|_| None).0;
        }
        let ready = match (&self.stage, target) {
            (Some(Stage::Ready(c)), Some(kind)) if c.kind == kind => Some(c.clone()),
            _ => None,
        };
        let state = (request, target, ready.is_some());
        if self.logged != Some(state) {
            let kernels = match (target, &ready) {
                (Some(kind), Some(_)) => format!("generated {} kernels", kind.name()),
                (Some(kind), None) => {
                    format!("existing kernels while the {} kernels compile", kind.name())
                }
                (None, _) => "existing kernels".into(),
            };
            info!(
                "tinyNeDO network: {kernels} ({reason}). Device storage buffers per shader stage: {limit}. Checkpoint {CHECKPOINT}."
            );
            self.logged = Some(state);
        }
        if let Some(c) = ready {
            return Some(c);
        }
        let kind = target?;
        match self.stage.take() {
            Some(Stage::Compiling(mut builder)) if builder.kind() == kind => {
                match builder.step(d) {
                    Ok(None) => self.stage = Some(Stage::Compiling(builder)),
                    result => self.compiled(kind, result.map(Option::unwrap), d, encoder),
                }
            }
            Some(Stage::Checking(c, readback, buffer)) if c.kind == kind => {
                let result = readback.lock().unwrap().take();
                match result {
                    None => self.stage = Some(Stage::Checking(c, readback, buffer)),
                    Some(Ok(values)) => match self.judge(values) {
                        Ok(summary) => {
                            info!("tinyNeDO {} self-test passed: {summary}", kind.name());
                            self.stage = Some(Stage::Ready(c.clone()));
                            return Some(c);
                        }
                        Err(e) => self.fail(kind, e),
                    },
                    Some(Err(e)) => self.fail(kind, e),
                }
            }
            _ => self.stage = Some(Stage::Compiling(Builder::new(kind))),
        }
        None
    }

    fn judge(&self, values: Vec<f32>) -> Result<String, String> {
        #[cfg(test)]
        if self.reject_self_test {
            let mut values = values;
            values[0] += 1.0;
            return judge(&values);
        }
        judge(&values)
    }

    fn compiled(
        &mut self,
        kind: Kind,
        result: Result<Compiled, String>,
        d: &w::Device,
        encoder: &mut w::CommandEncoder,
    ) {
        match result.and_then(|compiled| {
            info!(
                "tinyNeDO {} pipelines created in {:.3} s; checking one forward against the upstream golden",
                kind.name(),
                compiled.build_seconds
            );
            let (readback, buffer) = self_test(d, encoder, &compiled)?;
            Ok(Stage::Checking(Arc::new(compiled), readback, buffer))
        }) {
            Ok(stage) => self.stage = Some(stage),
            Err(e) => self.fail(kind, e),
        }
    }

    /// No compilation or self-test is in flight.
    #[cfg(test)]
    pub fn settled(&self) -> bool {
        matches!(self.stage, None | Some(Stage::Ready(_)))
    }

    /// The generated kernels that the last update aimed for.
    #[cfg(test)]
    pub fn target(&self) -> Option<Kind> {
        self.target
    }

    /// The generated kernels that the request selects on this device when nothing fails.
    #[cfg(test)]
    pub fn wanted(&self) -> Option<Kind> {
        self.wanted
    }

    #[cfg(test)]
    pub fn failures(&self) -> Vec<(Kind, String)> {
        self.failed.clone()
    }

    #[cfg(test)]
    /// The generated kernels that the solvers receive: compiled, checked and still requested.
    pub fn ready(&self) -> Option<Kind> {
        match &self.stage {
            Some(Stage::Ready(c)) if self.target == Some(c.kind) => Some(c.kind),
            _ => None,
        }
    }

    fn fail(&mut self, kind: Kind, reason: String) {
        warn!(
            "tinyNeDO {} kernels unavailable, using the existing kernels: {reason}",
            kind.name()
        );
        self.failed.push((kind, reason));
        self.stage = None;
    }
}

/// Upstream cloth_hang conformance input and its FP32 golden (Apache-2.0, see `upstream/`).
const INPUT: &[u8] = include_bytes!("upstream/cloth-hang-input.bin");
const GOLDEN: &[u8] = include_bytes!("upstream/cloth-hang-f32.bin");

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect()
}

/// Encode both upstream kernel inputs into the frame's encoder. The values arrive a few frames later.
fn self_test(
    d: &w::Device,
    encoder: &mut w::CommandEncoder,
    compiled: &Compiled,
) -> Result<(Readback, w::Buffer), String> {
    let words = words(INPUT);
    let (n, cols) = (words[0] as usize, words[1] as usize);
    let fine = super::topology::Rows {
        offsets: words[2..n + 3].to_vec(),
        indices: words[n + 3..n + 3 + cols].to_vec(),
    };
    let inputs: &[f32] = cast_slice(&words[n + 3 + cols..]);
    let tables = gpu::hierarchy(&fine);
    let size = 12 * n + 3;
    let out_words = 2 * (4 * n + 3);
    let readback = d.create_buffer(&w::BufferDescriptor {
        label: Some("tinyNeDO self-test readback"),
        size: (out_words * 4) as u64,
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut offset = 0;
    for case in inputs.chunks_exact(size) {
        let (update, scale) = gpu::forward_once(d, encoder, compiled, &tables, case, n)?;
        encoder.copy_buffer_to_buffer(&update, 0, &readback, offset, (n * 16) as u64);
        encoder.copy_buffer_to_buffer(&scale, 16, &readback, offset + (n * 16) as u64, 12);
        offset += ((4 * n + 3) * 4) as u64;
    }
    let result: Readback = Arc::default();
    let sink = result.clone();
    let buffer = readback.clone();
    encoder.map_buffer_on_submit(&readback, w::MapMode::Read, .., move |status| {
        let value = status.map_err(|e| e.to_string()).and_then(|()| {
            let view = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
            let values = cast_slice::<u8, f32>(&view).to_vec();
            drop(view);
            buffer.unmap();
            Ok(values)
        });
        *sink.lock().unwrap() = Some(value);
    });
    Ok((result, readback))
}

/// The upstream limits of `trained_v3_forward_matches_upstream_goldens`.
fn judge(values: &[f32]) -> Result<String, String> {
    let golden: Vec<f32> = GOLDEN
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    if golden.len() != values.len() {
        return Err("self-test readback size".into());
    }
    let n = (golden.len() / 2 - 3) / 4;
    let mut summary = Vec::new();
    for (case, limit) in [(0, 3e-5f32), (1, 1.5e-4)] {
        let range = case * (4 * n + 3)..(case + 1) * (4 * n + 3);
        let (got, want) = (&values[range.clone()], &golden[range]);
        let (mut diff, mut peak, mut scale) = (0f32, 0f32, 0f32);
        for i in 0..4 * n {
            if !got[i].is_finite() {
                return Err("non-finite self-test output".into());
            }
            if i % 4 == 3 {
                if got[i] != want[i] {
                    return Err("self-test free mask differs".into());
                }
            } else {
                diff = diff.max((got[i] - want[i]).abs());
                peak = peak.max(want[i].abs());
            }
        }
        for i in 4 * n..4 * n + 3 {
            scale = scale.max((got[i] - want[i]).abs());
        }
        let relative = diff / peak;
        if relative.is_nan() || relative > limit || scale.is_nan() || scale > 1e-4 {
            return Err(format!(
                "self-test case {case}: relative error {relative:e} (limit {limit:e}), log scale error {scale:e}"
            ));
        }
        summary.push(format!(
            "case {case} relLinf {relative:e} log scale {scale:e}"
        ));
    }
    Ok(summary.join(", "))
}

/// Switch one solver's network if needed. Return a message to log once if it keeps the existing kernels.
pub(super) fn apply(
    generated: Option<&Compiled>,
    current: Active,
    rejected: &mut Option<Kind>,
    select: impl FnOnce(Option<&Compiled>) -> Result<Active, String>,
) -> Option<String> {
    let wanted = generated.map(|c| c.kind);
    match (wanted, current) {
        (None, Active::Existing) => None,
        (Some(kind), Active::Generated(k)) if kind == k => None,
        (Some(kind), _) if *rejected == Some(kind) => None,
        _ => match select(generated) {
            Ok(_) => None,
            Err(reason) => {
                *rejected = wanted;
                Some(reason)
            }
        },
    }
}

#[test]
fn resolution_follows_the_device_limit_and_failures() {
    use HumanTinyNedoBackend as B;
    let none = |_| None;
    assert_eq!(resolve(B::Existing, 31, &none).0, None);
    assert_eq!(resolve(B::Auto, 31, &none).0, None);
    assert_eq!(
        resolve(B::Specialized, 31, &none).0,
        Some(Kind::Specialized)
    );
    assert_eq!(
        resolve(B::Specialized, 10, &none).0,
        Some(Kind::Specialized)
    );
    assert_eq!(resolve(B::Specialized, 9, &none).0, Some(Kind::Fallback8));
    assert_eq!(resolve(B::Specialized, 8, &none).0, Some(Kind::Fallback8));
    assert_eq!(resolve(B::Specialized, 7, &none).0, None);
    assert_eq!(resolve(B::Fallback8, 8, &none).0, Some(Kind::Fallback8));
    assert_eq!(resolve(B::StrictDense, 9, &none).0, None);
    assert_eq!(resolve(B::StrictDense, 10, &none).0, Some(Kind::Dense));
    let broken = |k| (k == Kind::Specialized).then(|| "pipeline".to_string());
    let (kind, reason) = resolve(B::Specialized, 31, &broken);
    assert_eq!(kind, Some(Kind::Fallback8));
    assert!(reason.contains("specialized failed: pipeline"), "{reason}");
    assert_eq!(
        HumanTinyNedoBackend::parse(" Fallback8 "),
        Some(B::Fallback8)
    );
    assert_eq!(HumanTinyNedoBackend::parse("dense"), Some(B::StrictDense));
    assert_eq!(HumanTinyNedoBackend::parse("fast"), None);
}

#[test]
fn the_embedded_self_test_golden_passes_its_own_check() {
    let golden: Vec<f32> = GOLDEN
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert!(judge(&golden).is_ok());
    let mut wrong = golden.clone();
    wrong[0] += 1.0;
    assert!(judge(&wrong).is_err());
}
