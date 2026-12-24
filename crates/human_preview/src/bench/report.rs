//! The values of a run, as a table and as JSON.
use serde::{Deserialize, Serialize};
use std::{fmt, process::Command};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub host: Host,
    pub scenes: Vec<Scene>,
}

/// The machine and the build. It holds no name of a person or of a computer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Host {
    pub processor: String,
    pub system: String,
    pub threads: usize,
    pub release: bool,
    pub version: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub humans: usize,
    /// How many humans have each detail level, from L0 to L3.
    pub levels: [usize; 4],
    pub size: [u32; 2],
    pub samples: u32,
    pub adapter: String,
    pub start: Start,
    /// A second human with another body, face and skin, in a scene of one: what the process has
    /// already is not made again.
    pub another: Option<Start>,
    /// The whole scene and the scene without its humans.
    pub whole: Cost,
    pub empty: Cost,
    /// What each part adds.
    pub parts: Vec<Part>,
    pub memory: Memory,
    /// What a reader must know, such as cloth that did not move.
    pub notes: Vec<String>,
}

/// Times in milliseconds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Start {
    /// From the request until the first picture of one human and of all of them, with their
    /// shaders. They can have a simple form then.
    pub first: f64,
    pub all: f64,
    /// Until all humans are complete, and until the first picture of all of them with every shader
    /// compiled.
    pub ready: f64,
    pub picture: f64,
    /// The longest work of the CPU in one frame until then: that of the app and of the renderer.
    pub longest_app: f64,
    pub longest_renderer: f64,
    /// The steps of the build that took longest, on its worker: for the first form of its human,
    /// and for the complete one.
    pub first_steps: Vec<(String, f64)>,
    pub stages: Vec<(String, f64)>,
    /// The part of all builds that Infinite Props programs took: the time in which one or more
    /// of them ran, the time of all of them, and how many ran.
    pub programs: f64,
    pub programs_total: f64,
    pub program_runs: u32,
    /// The memory of the process with the first picture, and the most until then.
    pub memory: Option<Footprint>,
}

/// The middle value and the 95th percentile, in milliseconds.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Time {
    pub median: f64,
    pub p95: f64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Cost {
    /// The systems of the app and of the plugin.
    pub main: Time,
    /// The renderer on the CPU: extraction, preparation and the commands.
    pub render: Time,
    /// `None` on a device without timestamps.
    pub gpu: Option<Time>,
    /// What the camera sees, and what all shadow maps draw.
    pub camera: Counts,
    pub shadows: Counts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub surfaces: usize,
    /// The least number of draw calls in a pass.
    pub draws: usize,
    pub triangles: usize,
}

/// The cost of a part: the median over the rounds, each round against the whole scene next to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub cpu: f64,
    pub gpu: Option<f64>,
    pub draws: usize,
    pub triangles: usize,
}

/// Bytes.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Memory {
    /// The images and the vertex and index buffers that the humans added on the GPU.
    pub images: u64,
    pub meshes: u64,
}

/// The memory of this process in bytes, now and at most. On macOS it holds the memory of the GPU
/// too.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Footprint {
    pub now: u64,
    pub peak: u64,
}

impl Host {
    pub fn new() -> Self {
        let ask = |program: &str, arguments: &[&str]| {
            let output = Command::new(program).args(arguments).output().ok()?;
            let text = String::from_utf8(output.stdout).ok()?;
            let text = text.trim();
            (output.status.success() && !text.is_empty()).then(|| text.to_owned())
        };
        let from_file = || {
            let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
            let line = text.lines().find(|line| line.starts_with("model name"))?;
            Some(line.split_once(':')?.1.trim().to_owned())
        };
        Self {
            processor: ask("sysctl", &["-n", "machdep.cpu.brand_string"])
                .or_else(from_file)
                .unwrap_or_else(|| std::env::consts::ARCH.into()),
            system: ask("sw_vers", &["-productVersion"]).map_or_else(
                || std::env::consts::OS.into(),
                |version| format!("macOS {version}"),
            ),
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            release: !cfg!(debug_assertions),
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

impl Footprint {
    /// `None` where the system does not tell.
    pub fn of_this_process() -> Option<Self> {
        let (text, now, peak, unit) = if cfg!(target_os = "macos") {
            let process = std::process::id().to_string();
            let output = Command::new("footprint")
                .args(["-f", "bytes", "-p", &process])
                .output()
                .ok()?;
            let text = String::from_utf8(output.stdout).ok()?;
            (text, "phys_footprint:", "phys_footprint_peak:", 1)
        } else {
            let text = std::fs::read_to_string("/proc/self/status").ok()?;
            (text, "VmRSS:", "VmHWM:", 1024)
        };
        let value = |name: &str| {
            let (_, rest) = text.split_once(name)?;
            let value: u64 = rest.split_whitespace().next()?.parse().ok()?;
            Some(value * unit)
        };
        Some(Self {
            now: value(now)?,
            peak: value(peak)?,
        })
    }
}

impl Time {
    pub fn of(mut values: Vec<f64>) -> Self {
        values.sort_by(f64::total_cmp);
        let rank = |share: f64| {
            let last = values.len().saturating_sub(1);
            let at = (share * last as f64).round() as usize;
            values.get(at).copied().unwrap_or(0.0)
        };
        Self {
            median: rank(0.5),
            p95: rank(0.95),
        }
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2} / {:.2}", self.median, self.p95)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = &self.host;
        writeln!(
            f,
            "{}, {} threads, {}, bevy-human {}, {} build",
            host.processor,
            host.threads,
            host.system,
            host.version,
            if host.release { "release" } else { "debug" }
        )?;
        for scene in &self.scenes {
            write!(f, "\n{scene}")?;
        }
        Ok(())
    }
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}

impl fmt::Display for Start {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the first human after {:.0} ms, all after {:.0} ms, complete after {:.0} ms and drawn \
             after {:.0} ms, longest frame {:.1} ms in the app and {:.1} ms in the renderer",
            self.first, self.all, self.ready, self.picture, self.longest_app, self.longest_renderer
        )?;
        if let Some(memory) = self.memory {
            let [now, peak] = [memory.now, memory.peak].map(megabytes);
            write!(f, ", process {now:.0} MB, at most {peak:.0} MB")?;
        }
        for (name, steps) in [("first", &self.first_steps), ("build", &self.stages)] {
            let steps = steps.iter();
            let steps = steps.map(|(name, time)| format!("{name} {time:.0}"));
            let steps = steps.collect::<Vec<_>>().join(", ");
            write!(f, "\n    {name:<8} {steps} ms")?;
        }
        writeln!(f)?;
        writeln!(
            f,
            "    programs {} runs in {:.0} ms, {:.0} ms over all threads",
            self.program_runs, self.programs, self.programs_total
        )
    }
}

impl fmt::Display for Scene {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [wide, high] = self.size;
        let levels = self.levels.iter().enumerate().filter(|(_, n)| **n > 0);
        let levels = levels.map(|(level, count)| format!("{count} at L{level}"));
        writeln!(
            f,
            "{}: {} humans ({}), {wide} x {high}, {} samples, {}",
            self.name,
            self.humans,
            levels.collect::<Vec<_>>().join(", "),
            self.samples,
            self.adapter
        )?;
        let starts = std::iter::once(("start", &self.start));
        for (name, start) in starts.chain(self.another.iter().map(|start| ("another", start))) {
            write!(f, "  {name:<8} {start}")?;
        }
        if self.adapter.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "  memory   images {:.1} MB, meshes {:.1} MB",
            megabytes(self.memory.images),
            megabytes(self.memory.meshes)
        )?;
        writeln!(
            f,
            "  {:<16}{:>16}{:>16}{:>16}{:>12}{:>10}{:>12}{:>10}",
            "median / p95 ms",
            "app",
            "renderer",
            "GPU",
            "triangles",
            "draws",
            "in shadows",
            "draws"
        )?;
        for (name, cost) in [("whole", &self.whole), ("no humans", &self.empty)] {
            writeln!(
                f,
                "  {name:<16}{:>16}{:>16}{:>16}{:>12}{:>10}{:>12}{:>10}",
                cost.main.to_string(),
                cost.render.to_string(),
                cost.gpu.map_or("-".into(), |time| time.to_string()),
                cost.camera.triangles,
                cost.camera.draws,
                cost.shadows.triangles,
                cost.shadows.draws
            )?;
        }
        writeln!(
            f,
            "  {:<16}{:>16}{:>16}{:>16}{:>12}{:>10}",
            "added by, ms", "CPU", "", "GPU", "triangles", "draws"
        )?;
        for part in &self.parts {
            writeln!(
                f,
                "  {:<16}{:>16}{:>16}{:>16}{:>12}{:>10}",
                part.name,
                format!("{:.2}", part.cpu),
                "",
                part.gpu.map_or("-".into(), |time| format!("{time:.2}")),
                part.triangles,
                part.draws
            )?;
        }
        for note in &self.notes {
            writeln!(f, "  note: {note}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_median_and_the_percentile_come_from_the_sorted_values() {
        let time = Time::of((0..=100).rev().map(f64::from).collect());
        assert_eq!((time.median, time.p95), (50.0, 95.0));
        let nothing = Time::of(Vec::new());
        assert_eq!((nothing.median, nothing.p95), (0.0, 0.0));
    }

    #[test]
    fn this_process_has_memory() {
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            let memory = Footprint::of_this_process().unwrap();
            assert!(
                memory.now > 1 << 20 && memory.peak >= memory.now / 2,
                "{memory:?}"
            );
        }
    }
}
