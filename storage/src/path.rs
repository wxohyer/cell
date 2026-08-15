use std::fmt;
use std::str::FromStr;

use crate::StorageError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StorageScheme {
    Project,
    User,
    Cache,
    Temp,
    Package,
}

impl StorageScheme {
    pub const ALL: [Self; 5] = [
        Self::Project,
        Self::User,
        Self::Cache,
        Self::Temp,
        Self::Package,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
            Self::Cache => "cache",
            Self::Temp => "temp",
            Self::Package => "package",
        }
    }
}

impl fmt::Display for StorageScheme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for StorageScheme {
    type Err = StorageError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "project" => Ok(Self::Project),
            "user" => Ok(Self::User),
            "cache" => Ok(Self::Cache),
            "temp" => Ok(Self::Temp),
            "package" => Ok(Self::Package),
            _ => Err(StorageError::InvalidPath(format!(
                "unknown storage scheme `{value}`"
            ))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VirtualPath {
    scheme: StorageScheme,
    path: String,
}

impl VirtualPath {
    pub fn new(scheme: StorageScheme, path: impl AsRef<str>) -> Result<Self, StorageError> {
        let path = normalize_path(path.as_ref())?;
        Ok(Self { scheme, path })
    }

    pub fn root(scheme: StorageScheme) -> Self {
        Self {
            scheme,
            path: String::new(),
        }
    }

    pub const fn scheme(&self) -> StorageScheme {
        self.scheme
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn is_root(&self) -> bool {
        self.path.is_empty()
    }

    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.path.split('/').filter(|segment| !segment.is_empty())
    }

    pub fn join(&self, child: impl AsRef<str>) -> Result<Self, StorageError> {
        let child = normalize_path(child.as_ref())?;
        if child.is_empty() {
            return Ok(self.clone());
        }
        let path = if self.path.is_empty() {
            child
        } else {
            format!("{}/{}", self.path, child)
        };
        Self::new(self.scheme, path)
    }

    pub fn parent(&self) -> Option<Self> {
        let (parent, _) = self.path.rsplit_once('/').unwrap_or(("", &self.path));
        (!self.path.is_empty()).then(|| Self {
            scheme: self.scheme,
            path: parent.to_owned(),
        })
    }

    pub fn starts_with(&self, parent: &Self) -> bool {
        self.scheme == parent.scheme
            && (parent.path.is_empty()
                || self.path == parent.path
                || self
                    .path
                    .strip_prefix(&parent.path)
                    .is_some_and(|suffix| suffix.starts_with('/')))
    }
}

impl fmt::Display for VirtualPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}://{}", self.scheme, self.path)
    }
}

impl FromStr for VirtualPath {
    type Err = StorageError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (scheme, path) = value.split_once("://").ok_or_else(|| {
            StorageError::InvalidPath("virtual paths require a scheme and `://`".to_owned())
        })?;
        Self::new(scheme.parse()?, path)
    }
}

fn normalize_path(path: &str) -> Result<String, StorageError> {
    if path.len() > 4_096 || path.contains(['\\', '\0']) || path.starts_with('/') {
        return Err(StorageError::InvalidPath(path.to_owned()));
    }
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        return Ok(String::new());
    }
    for segment in path.split('/') {
        if segment.is_empty() || matches!(segment, "." | "..") || segment.contains(':') {
            return Err(StorageError::InvalidPath(path.to_owned()));
        }
    }
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip_and_join_without_platform_separators() {
        let root: VirtualPath = "project://".parse().unwrap();
        let path = root.join("assets/scene.cell").unwrap();

        assert_eq!(path.to_string(), "project://assets/scene.cell");
        assert_eq!(path.parent().unwrap().to_string(), "project://assets");
        assert!(path.starts_with(&root));
        assert_eq!(path.to_string().parse::<VirtualPath>().unwrap(), path);
    }

    #[test]
    fn traversal_absolute_and_ambiguous_paths_are_rejected() {
        for path in [
            "project://../secret",
            "project:///absolute",
            "project://a//b",
            "project://a/./b",
            "project://a\\b",
            "file://tmp/a",
        ] {
            assert!(path.parse::<VirtualPath>().is_err(), "accepted {path}");
        }
    }
}
