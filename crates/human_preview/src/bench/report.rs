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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub humans: usize,
    /// How many humans have each detail level, from L0 to L3.
    pub levels: [usize; 4],
    pub size: [u32; 2],
    pub samples: u32,
    pub adapter: String,
    pub start: Start,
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
    /// From the request until all humans are ready, and until the first picture of all of them
    /// with every shader compiled.
    pub ready: f64,
    pub picture: f64,
    /// The longest work of the CPU in one frame until then.
    pub longest_frame: f64,
    /// The stages of the first build that was ready, on its worker.
    pub stages: Vec<(String, f64)>,
    /// The part of all builds that Infinite Props programs took: the time in which one or more
    /// of them ran, the time of all of them, and how many ran.
    pub programs: f64,
    pub programs_total: f64,
    pub program_runs: u32,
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
    /// The whole process at the end, and at most.
    pub process: Option<u64>,
    pub peak_process: Option<u64>,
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

/// The memory of a process in bytes. On macOS it is the footprint, which holds the memory of the
/// GPU too.
pub fn process_memory(process: u32) -> Option<u64> {
    if cfg!(target_os = "macos") {
        let output = Command::new("footprint")
            .args(["-f", "bytes", "-p", &process.to_string()])
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let (_, rest) = text.split_once("Footprint: ")?;
        return rest.split_whitespace().next()?.parse().ok();
    }
    let status = std::fs::read_to_string(format!("/proc/{process}/status")).ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes * 1024)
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
        let start = &self.start;
        writeln!(
            f,
            "  start    ready {:.0} ms, first picture {:.0} ms, longest frame {:.1} ms",
            start.ready, start.picture, start.longest_frame
        )?;
        let stages = start.stages.iter();
        let stages = stages.map(|(name, time)| format!("{name} {time:.0}"));
        writeln!(f, "  build    {} ms", stages.collect::<Vec<_>>().join(", "))?;
        writeln!(
            f,
            "  programs {} runs in {:.0} ms, {:.0} ms over all threads",
            start.program_runs, start.programs, start.programs_total
        )?;
        let megabytes = |bytes: u64| bytes as f64 / 1e6;
        write!(
            f,
            "  memory   images {:.1} MB, meshes {:.1} MB",
            megabytes(self.memory.images),
            megabytes(self.memory.meshes)
        )?;
        for (name, bytes) in [
            ("process", self.memory.process),
            ("at most", self.memory.peak_process),
        ] {
            if let Some(bytes) = bytes {
                write!(f, ", {name} {:.0} MB", megabytes(bytes))?;
            }
        }
        writeln!(f)?;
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
            let bytes = process_memory(std::process::id()).unwrap();
            assert!(bytes > 1 << 20, "{bytes}");
        }
    }
}
