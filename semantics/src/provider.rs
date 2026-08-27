use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    SemanticActionRequest, SemanticActionResult, SemanticName, SemanticRef, SemanticSnapshot,
};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SemanticQuery {
    pub scope: Option<SemanticRef>,
    pub kinds: BTreeSet<SemanticName>,
    pub include_descendants: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

pub trait SemanticProvider {
    fn domain(&self) -> SemanticName;

    fn snapshot(&self, query: &SemanticQuery) -> Result<SemanticSnapshot, SemanticProviderError>;

    fn validate_action(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError>;

    fn apply_action(
        &mut self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError>;
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum SemanticProviderError {
    #[error("semantic query is invalid: {0}")]
    InvalidQuery(String),
    #[error("semantic target was not found: {0}")]
    TargetNotFound(String),
    #[error("semantic action is unsupported: {0}")]
    UnsupportedAction(String),
    #[error("semantic provider failed: {0}")]
    Provider(String),
}
