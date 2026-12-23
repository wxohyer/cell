use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{SemanticName, SemanticRef};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticValueKind {
    Null,
    #[serde(rename = "boolean")]
    Bool,
    Integer,
    Number,
    Text,
    List,
    Object,
    Reference,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum SemanticValue {
    Null,
    #[serde(rename = "boolean")]
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(String),
    List(Vec<SemanticValue>),
    Object(BTreeMap<SemanticName, SemanticValue>),
    Reference(Box<SemanticRef>),
}

impl SemanticValue {
    pub const fn kind(&self) -> SemanticValueKind {
        match self {
            Self::Null => SemanticValueKind::Null,
            Self::Bool(_) => SemanticValueKind::Bool,
            Self::Integer(_) => SemanticValueKind::Integer,
            Self::Number(_) => SemanticValueKind::Number,
            Self::Text(_) => SemanticValueKind::Text,
            Self::List(_) => SemanticValueKind::List,
            Self::Object(_) => SemanticValueKind::Object,
            Self::Reference(_) => SemanticValueKind::Reference,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SemanticValueSchema {
    pub kind: Option<SemanticValueKind>,
    pub required: bool,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub allowed: Vec<SemanticValue>,
    pub item: Option<Box<SemanticValueSchema>>,
}

impl SemanticValueSchema {
    pub fn of_kind(kind: SemanticValueKind) -> Self {
        Self {
            kind: Some(kind),
            ..Self::default()
        }
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}
