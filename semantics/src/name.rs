use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// Stable, lower-case, dot-separated semantic name.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SemanticName(String);

impl SemanticName {
    pub fn new(value: impl Into<String>) -> Result<Self, SemanticNameError> {
        let value = value.into();
        validate_name(&value)?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SemanticName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for SemanticName {
    type Err = SemanticNameError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl Serialize for SemanticName {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SemanticName {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum SemanticNameError {
    #[error("semantic name cannot be empty")]
    Empty,
    #[error("semantic name '{0}' must contain at least one namespace separator")]
    MissingNamespace(String),
    #[error("semantic name '{name}' contains invalid segment '{segment}'")]
    InvalidSegment { name: String, segment: String },
}

fn validate_name(value: &str) -> Result<(), SemanticNameError> {
    if value.is_empty() {
        return Err(SemanticNameError::Empty);
    }
    if !value.contains('.') {
        return Err(SemanticNameError::MissingNamespace(value.to_owned()));
    }
    for segment in value.split('.') {
        let mut chars = segment.chars();
        let valid_start = chars.next().is_some_and(|ch| ch.is_ascii_lowercase());
        let valid_rest =
            chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_');
        if !valid_start || !valid_rest {
            return Err(SemanticNameError::InvalidSegment {
                name: value.to_owned(),
                segment: segment.to_owned(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_namespaced_stable_names() {
        let name = SemanticName::new("blueprint.node_create").unwrap();
        assert_eq!(name.as_str(), "blueprint.node_create");
    }

    #[test]
    fn rejects_display_labels_and_unqualified_names() {
        assert!(matches!(
            SemanticName::new("button"),
            Err(SemanticNameError::MissingNamespace(_))
        ));
        assert!(matches!(
            SemanticName::new("ui.保存"),
            Err(SemanticNameError::InvalidSegment { .. })
        ));
    }
}
