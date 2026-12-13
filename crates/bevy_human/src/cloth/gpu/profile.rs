//! Opt-in GPU timing of one solver's compute passes (`BEVY_HUMAN_TINYNEDO_PROFILE=1`).
//!
//! Timestamps are written at pass boundaries, the form that every timestamp-capable device
//! supports. The values reach the CPU a few frames later through a small ring of mapped buffers.
//! When every buffer of the ring is still in flight, the frame is not timed. Nothing waits.
use super::*;
use std::sync::{Mutex, atomic::AtomicBool};

/// The environment variable that enables the profiler.
pub const PROFILE_VARIABLE: &str = "BEVY_HUMAN_TINYNEDO_PROFILE";
const RING: usize = 16;

pub(in crate::cloth) fn enabled() -> bool {
    static VALUE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VALUE.get_or_init(|| std::env::var(PROFILE_VARIABLE).is_ok_and(|v| v != "0"))
}

/// One timed frame of a solver.
#[derive(Clone, Copy, Debug)]
pub(in crate::cloth) struct Sample {
    /// Sum of the pass durations in milliseconds.
    pub gpu_ms: f64,
    pub steps: u32,
    /// The frame number that the host set with `Profile::frame`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub frame: u64,
}

pub(in crate::cloth) struct Profile {
    set: w::QuerySet,
    capacity: u32,
    resolve: Buffer,
    ring: Vec<(Buffer, Arc<AtomicBool>)>,
    next: usize,
    passes: u32,
    period_ns: f64,
    pub frame: u64,
    pub samples: Arc<Mutex<Vec<Sample>>>,
}

impl Profile {
    /// `None` if the device has no timestamp queries.
    pub fn new(d: &w::Device, q: &w::Queue, capacity: u32) -> Option<Self> {
        if !d.features().contains(w::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let count = 2 * capacity;
        let set = d.create_query_set(&w::QuerySetDescriptor {
            label: Some("tinyNeDO pass timestamps"),
            ty: w::QueryType::Timestamp,
            count,
        });
        let bytes = count as u64 * 8;
        let resolve = d.create_buffer(&w::BufferDescriptor {
            label: Some("tinyNeDO timestamp resolve"),
            size: bytes,
            usage: Usage::QUERY_RESOLVE | Usage::COPY_SRC,
            mapped_at_creation: false,
        });
        let ring = (0..RING)
            .map(|_| {
                let buffer = d.create_buffer(&w::BufferDescriptor {
                    label: Some("tinyNeDO timestamp readback"),
                    size: bytes,
                    usage: Usage::COPY_DST | Usage::MAP_READ,
                    mapped_at_creation: false,
                });
                (buffer, Arc::new(AtomicBool::new(false)))
            })
            .collect();
        Some(Self {
            set,
            capacity,
            resolve,
            ring,
            next: 0,
            passes: 0,
            period_ns: q.get_timestamp_period() as f64,
            frame: 0,
            samples: Arc::default(),
        })
    }

    /// The timestamp writes for the next pass of this frame, if the set has room.
    pub fn pass(&mut self) -> Option<w::ComputePassTimestampWrites<'_>> {
        if self.passes >= self.capacity {
            return None;
        }
        let index = 2 * self.passes;
        self.passes += 1;
        Some(w::ComputePassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(index),
            end_of_pass_write_index: Some(index + 1),
        })
    }

    /// Resolve this frame's timestamps into a free ring buffer. The sample arrives after the submit.
    pub fn finish(&mut self, encoder: &mut w::CommandEncoder, steps: u32) {
        let passes = std::mem::take(&mut self.passes);
        if passes == 0 {
            return;
        }
        let (buffer, busy) = &self.ring[self.next];
        if busy.swap(true, Ordering::AcqRel) {
            return;
        }
        self.next = (self.next + 1) % self.ring.len();
        let bytes = passes as u64 * 16;
        encoder.resolve_query_set(&self.set, 0..2 * passes, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, buffer, 0, bytes);
        let (buffer, busy, samples, period, frame) = (
            buffer.clone(),
            busy.clone(),
            self.samples.clone(),
            self.period_ns,
            self.frame,
        );
        encoder.map_buffer_on_submit(&buffer.clone(), w::MapMode::Read, 0..bytes, move |status| {
            if status.is_ok() {
                if let Ok(view) = buffer.get_mapped_range(0..bytes) {
                    let ticks: &[u64] = cast_slice(&view);
                    let total: u64 = ticks
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|[begin, end]| end.saturating_sub(*begin))
                        .sum();
                    let mut samples = samples.lock().unwrap();
                    if samples.len() < 1 << 20 {
                        samples.push(Sample {
                            gpu_ms: total as f64 * period * 1e-6,
                            steps,
                            frame,
                        });
                    }
                }
                buffer.unmap();
            }
            busy.store(false, Ordering::Release);
        });
    }
}

/// Log the median and 95th percentile of each further block of 600 timed frames.
pub(in crate::cloth) fn report(samples: &Mutex<Vec<Sample>>, reported: &mut usize, what: &str) {
    const BLOCK: usize = 600;
    let samples = samples.lock().unwrap();
    while samples.len() >= *reported + BLOCK {
        let mut block: Vec<f64> = samples[*reported..*reported + BLOCK]
            .iter()
            .map(|s| s.gpu_ms)
            .collect();
        block.sort_by(f64::total_cmp);
        let steps: u32 = samples[*reported..*reported + BLOCK]
            .iter()
            .map(|s| s.steps)
            .sum();
        info!(
            "tinyNeDO GPU time {what}: median {:.3} ms, p95 {:.3} ms per frame over {BLOCK} frames, {steps} steps",
            block[BLOCK / 2],
            block[BLOCK * 95 / 100]
        );
        *reported += BLOCK;
    }
}
