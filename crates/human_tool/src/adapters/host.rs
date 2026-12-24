//! Facts about the machine that made a measurement.
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct HostReport {
    pub os: String,
    pub architecture: &'static str,
    pub cpu: String,
    pub logical_cores: usize,
    pub tool_version: &'static str,
}

fn command(program: &str, arguments: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(arguments)
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}

/// The most memory that this process had so far, in bytes. A system can keep it to itself.
pub fn peak_memory() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let process = std::process::id().to_string();
        let text = command("footprint", &["-f", "bytes", "-p", &process])?;
        let (_, rest) = text.split_once("phys_footprint_peak:")?;
        return rest.split_whitespace().next()?.parse().ok();
    }
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = text.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes * 1024)
}

/// Read the host facts. A fact that the system does not supply is `unknown`.
pub fn host() -> HostReport {
    let unknown = || "unknown".to_owned();
    let (os, cpu) = match std::env::consts::OS {
        "macos" => (
            command("sw_vers", &["-productVersion"]).map(|version| format!("macOS {version}")),
            command("sysctl", &["-n", "machdep.cpu.brand_string"]),
        ),
        "linux" => (
            std::fs::read_to_string("/etc/os-release")
                .ok()
                .and_then(|text| {
                    text.lines()
                        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
                        .map(|name| name.trim_matches('"').to_owned())
                }),
            std::fs::read_to_string("/proc/cpuinfo")
                .ok()
                .and_then(|text| {
                    text.lines()
                        .find(|line| line.starts_with("model name"))
                        .and_then(|line| line.split_once(':'))
                        .map(|(_, name)| name.trim().to_owned())
                }),
        ),
        _ => (None, None),
    };
    HostReport {
        os: os.unwrap_or_else(|| std::env::consts::OS.to_owned()),
        architecture: std::env::consts::ARCH,
        cpu: cpu.unwrap_or_else(unknown),
        logical_cores: std::thread::available_parallelism().map_or(0, usize::from),
        tool_version: env!("CARGO_PKG_VERSION"),
    }
}
