use crate::{AssetError, AssetResult};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub fn relative_path(path: &str) -> AssetResult<&Path> {
    let value = Path::new(path);
    if path.is_empty()
        || path.contains('\\')
        || path.contains(':')
        || path.contains('\0')
        || value
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(AssetError::new(
            "HUMAN_ASSET_PATH",
            path,
            "expected a relative path without traversal",
        ));
    }
    Ok(value)
}

/// Existing files can resolve symlinks only inside the explicit source/package root.
pub fn inside(root: &Path, relative: &str) -> AssetResult<PathBuf> {
    let root = root
        .canonicalize()
        .map_err(|error| AssetError::new("HUMAN_ASSET_IO", root.display(), error))?;
    let path = root
        .join(relative_path(relative)?)
        .canonicalize()
        .map_err(|error| AssetError::new("HUMAN_ASSET_IO", relative, error))?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err(AssetError::new(
            "HUMAN_ASSET_PATH",
            relative,
            "path leaves the allowed root or is not a regular file",
        ));
    }
    Ok(path)
}

/// Legacy asset dependencies can use `../` within the allowed source root.
pub fn source_dependency(root: &Path, parent: &str, dependency: &str) -> AssetResult<String> {
    if dependency.contains('\\') || dependency.contains(':') || Path::new(dependency).is_absolute()
    {
        return Err(AssetError::new(
            "HUMAN_ASSET_PATH",
            dependency,
            "invalid source dependency path",
        ));
    }
    let canonical_root = root.canonicalize()?;
    let path = canonical_root
        .join(Path::new(parent).parent().unwrap_or(Path::new("")))
        .join(dependency)
        .canonicalize()
        .map_err(|error| {
            AssetError::new("HUMAN_ASSET_IO", format!("{parent} -> {dependency}"), error)
        })?;
    let relative = path.strip_prefix(&canonical_root).map_err(|_| {
        AssetError::new(
            "HUMAN_ASSET_PATH",
            dependency,
            "source dependency leaves its root",
        )
    })?;
    Ok(relative.to_string_lossy().replace('\\', "/"))
}

pub fn read_bounded(path: &Path, limit: u64) -> AssetResult<Vec<u8>> {
    let file =
        fs::File::open(path).map_err(|e| AssetError::new("HUMAN_ASSET_IO", path.display(), e))?;
    if file.metadata()?.len() > limit {
        return Err(AssetError::limit(path.display()));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(AssetError::limit(path.display()));
    }
    Ok(bytes)
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> AssetResult<T> {
    serde_json::from_slice(&read_bounded(path, limit)?)
        .map_err(|e| AssetError::data(path.display(), e))
}

/// A package tree. The callback receives a checked, slash-separated path relative
/// to the host root and the maximum byte count. Bound streaming reads at the source.
#[derive(Clone)]
pub struct PackageSource(Source);

type Reader = dyn Fn(&str, u64) -> AssetResult<Vec<u8>> + Send + Sync;

#[derive(Clone)]
enum Source {
    Disk(PathBuf),
    Host(std::sync::Arc<Reader>),
}

impl std::fmt::Debug for PackageSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Source::Disk(root) => f.debug_tuple("Disk").field(root).finish(),
            Source::Host(_) => f.write_str("Host"),
        }
    }
}

impl PackageSource {
    /// Resolve a relative disk root once. Later reads never use the working directory.
    pub fn disk(root: impl AsRef<Path>) -> AssetResult<Self> {
        let root = root.as_ref().canonicalize()?;
        if !root.is_dir() {
            return Err(AssetError::data(
                root.display(),
                "expected a package folder",
            ));
        }
        Ok(Self(Source::Disk(root)))
    }

    pub fn from_reader(
        read: impl Fn(&str, u64) -> AssetResult<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        Self(Source::Host(std::sync::Arc::new(read)))
    }

    pub fn read(&self, path: &str, limit: u64) -> AssetResult<Vec<u8>> {
        relative_path(path)?;
        match &self.0 {
            Source::Disk(root) => read_bounded(&inside(root, path)?, limit),
            Source::Host(read) => {
                let bytes = read(path, limit)?;
                if bytes.len() as u64 > limit {
                    return Err(AssetError::limit(path));
                }
                Ok(bytes)
            }
        }
    }

    /// Keep a disk package confined to its own directory, including symlinks.
    pub(crate) fn at_manifest(&self, path: &str) -> AssetResult<(Self, PathBuf, String)> {
        relative_path(path)?;
        let (prefix, name) = path.rsplit_once('/').unwrap_or(("", path));
        match &self.0 {
            Source::Disk(root) => {
                let dir = root.join(prefix).canonicalize()?;
                if !dir.starts_with(root) {
                    return Err(AssetError::new(
                        "HUMAN_ASSET_PATH",
                        path,
                        "package leaves its root",
                    ));
                }
                Ok((Self(Source::Disk(dir.clone())), dir, name.into()))
            }
            Source::Host(_) if prefix.is_empty() => Ok((self.clone(), PathBuf::new(), name.into())),
            Source::Host(_) => {
                let source = self.clone();
                let prefix = prefix.to_owned();
                let root = PathBuf::from(&prefix);
                Ok((
                    Self::from_reader(move |file, limit| {
                        source.read(&format!("{prefix}/{file}"), limit)
                    }),
                    root,
                    name.into(),
                ))
            }
        }
    }
}
