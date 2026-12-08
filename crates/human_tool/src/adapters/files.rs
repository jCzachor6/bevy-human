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
