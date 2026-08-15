use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::PermissionError;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopePath(Vec<String>);

impl ScopePath {
    pub fn root() -> Self {
        Self(Vec::new())
    }

    pub fn parse(value: impl AsRef<str>) -> Result<Self, PermissionError> {
        value.as_ref().parse()
    }

    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    pub fn depth(&self) -> usize {
        self.0.len()
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn is_ancestor_of(&self, other: &Self) -> bool {
        self.depth() <= other.depth() && other.0.starts_with(&self.0)
    }

    pub fn child(&self, segment: impl Into<String>) -> Result<Self, PermissionError> {
        let segment = segment.into();
        if !is_valid_segment(&segment) {
            return Err(PermissionError::InvalidScope(segment));
        }
        let mut segments = self.0.clone();
        segments.push(segment);
        Ok(Self(segments))
    }
}

impl fmt::Display for ScopePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_root() {
            formatter.write_str("/")
        } else {
            formatter.write_str(&self.0.join("/"))
        }
    }
}

impl FromStr for ScopePath {
    type Err = PermissionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value == "/" {
            return Ok(Self::root());
        }
        if value.is_empty() || value.starts_with('/') || value.ends_with('/') {
            return Err(PermissionError::InvalidScope(value.to_owned()));
        }
        let segments = value.split('/').map(str::to_owned).collect::<Vec<_>>();
        if segments.iter().all(|segment| is_valid_segment(segment)) {
            Ok(Self(segments))
        } else {
            Err(PermissionError::InvalidScope(value.to_owned()))
        }
    }
}

impl Serialize for ScopePath {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ScopePath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}

fn is_valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
}
