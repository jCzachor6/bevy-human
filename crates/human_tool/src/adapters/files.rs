use crate::{ToolError, ToolResult};
use human_assets::PackageLimits;
use std::{io::Write, path::Path};

pub fn read_limits(path: Option<&Path>) -> ToolResult<PackageLimits> {
    match path {
        Some(path) => Ok(human_assets::path::read_json(path, 64 * 1024)?),
        None => Ok(PackageLimits::default()),
    }
}

/// Check before reading a canonical recipe. Existing symlink aliases are rejected too.
pub fn ensure_distinct_output(input: &Path, output: Option<&Path>) -> ToolResult<()> {
    if let Some(output) = output
        && output.exists()
        && std::fs::canonicalize(output)? == std::fs::canonicalize(input)?
    {
        return Err(ToolError::CanonicalInputOverwrite);
    }
    Ok(())
}

pub fn write_text(text: &str, path: Option<&Path>, stdout: &mut impl Write) -> ToolResult<()> {
    match path {
        Some(path) => std::fs::write(path, format!("{text}\n"))?,
        None => writeln!(stdout, "{text}")?,
    }
    Ok(())
}

/// Refuse an output that exists, before any expensive work starts.
pub fn ensure_new_output(output: &Path) -> ToolResult<()> {
    if output.symlink_metadata().is_ok() {
        return Err(ToolError::OutputExists(output.to_path_buf()));
    }
    Ok(())
}

/// Write a complete build output. An existing file is never replaced.
pub fn write_artifact(bytes: &[u8], output: &Path) -> ToolResult<()> {
    Ok(human_assets::export::write_new_file(output, bytes)?)
}
