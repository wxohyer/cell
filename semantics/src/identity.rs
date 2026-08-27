use std::fmt;

use cell_id::CellId;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::SemanticName;

cell_id::define_id!(pub struct SemanticSessionId("semsession"));

/// Validated path used while a domain is migrating legacy local identifiers.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SemanticPath(String);

impl SemanticPath {
    pub fn new(value: impl Into<String>) -> Result<Self, SemanticPathError> {
        let value = value.into();
        let invalid = value.is_empty()
            || value.starts_with('/')
            || value.ends_with('/')
            || value.contains("//")
            || value.chars().any(char::is_control);
        if invalid {
            return Err(SemanticPathError(value));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SemanticPath {
    type Error = SemanticPathError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<SemanticPath> for String {
    fn from(value: SemanticPath) -> Self {
        value.0
    }
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
#[error("invalid semantic path '{0}'")]
pub struct SemanticPathError(String);

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "identity")]
pub enum SemanticIdentity {
    Persistent {
        id: CellId,
    },
    Runtime {
        session: SemanticSessionId,
        local: String,
    },
    DocumentPath {
        document: CellId,
        path: SemanticPath,
    },
}

/// Domain-neutral reference whose kind and identity remain explicit.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct SemanticRef {
    pub kind: SemanticName,
    pub identity: SemanticIdentity,
}

impl SemanticRef {
    pub fn persistent(kind: SemanticName, id: CellId) -> Self {
        Self {
            kind,
            identity: SemanticIdentity::Persistent { id },
        }
    }

    pub fn runtime(
        kind: SemanticName,
        session: SemanticSessionId,
        local: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            identity: SemanticIdentity::Runtime {
                session,
                local: local.into(),
            },
        }
    }

    pub fn document_path(kind: SemanticName, document: CellId, path: SemanticPath) -> Self {
        Self {
            kind,
            identity: SemanticIdentity::DocumentPath { document, path },
        }
    }
}

impl fmt::Display for SemanticRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.identity {
            SemanticIdentity::Persistent { id } => write!(formatter, "{}:{id}", self.kind),
            SemanticIdentity::Runtime { session, local } => {
                write!(formatter, "{}:{session}/{local}", self.kind)
            }
            SemanticIdentity::DocumentPath { document, path } => {
                write!(formatter, "{}:{document}/{}", self.kind, path.as_str())
            }
        }
    }
}
