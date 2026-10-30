//! The deliberately restricted reviewed reducer. No project downcast or value mirror.
use super::*;
use crate::{ProjectDomainDeltaResult, ProjectDomainWorkingState};
use cell_semantics::{SemanticChange, SemanticDiff, SemanticRef, SemanticValue};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(super) const SCHEMA: &str = "cell.normalized-memory.scalar.v1";
pub(super) const VALUE: &str = "scalar.value";
pub(super) const TARGET: &str = "scalar.target";
pub(super) const ROLE: &str = "scalar.role";
pub(super) const REVISION: &str = "scalar.revision";
#[derive(Default)]
pub(super) struct Factory {
    pub encodes: AtomicUsize,
    pub trap: AtomicBool,
}
struct Body {
    owner: AssetId,
    value: i64,
    factory: Arc<Factory>,
}
#[derive(Clone)]
pub(super) struct Seed {
    owner: AssetId,
    body: ProjectDocumentBytes,
    factory: Arc<Factory>,
}
// Only Factory::seed constructs this evidence. Parent modules can read but
// cannot replace its authoritative body or pair an arbitrary reducer with it.
impl Seed {
    pub(super) fn owner(&self) -> AssetId {
        self.owner
    }
    pub(super) fn body(&self) -> &ProjectDocumentBytes {
        &self.body
    }
    pub(super) fn factory(&self) -> &Arc<Factory> {
        &self.factory
    }
    pub(super) fn matches_body(&self, body: &ProjectDocumentBytes) -> bool {
        self.body.root_identity() == body.root_identity()
            && body
                .working_state()
                .zip(self.body.working_state())
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }
}
impl Factory {
    pub fn seed(self: &Arc<Self>, owner: AssetId, value: i64) -> Seed {
        Seed {
            owner,
            body: ProjectDocumentBytes::from_working_state(Arc::new(Body {
                owner,
                value,
                factory: self.clone(),
            })),
            factory: self.clone(),
        }
    }
}
pub(super) fn semantic_ref(owner: AssetId) -> SemanticRef {
    SemanticRef::persistent("normalized.scalar".parse().unwrap(), *owner.as_raw())
}
fn diff(owner: AssetId, before: i64, after: i64) -> SemanticDiff {
    SemanticDiff {
        changes: if before == after {
            vec![]
        } else {
            vec![SemanticChange::PropertyChanged {
                target: semantic_ref(owner),
                property: VALUE.parse().unwrap(),
                before: Some(SemanticValue::Integer(before)),
                after: Some(SemanticValue::Integer(after)),
            }]
        },
    }
}
impl ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn encoded_size_upper_bound(&self) -> usize {
        24
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>> {
        if asset != self.owner
            || request.target != semantic_ref(asset)
            || request.expected_revision != Some(revision)
            || request.operation.as_str() != "scalar.set"
            || request.arguments.len() != 1
            || request.dry_run
        {
            return Err(error("scalar request identity/schema"));
        }
        let Some(SemanticValue::Integer(after)) = request
            .arguments
            .get(&VALUE.parse::<cell_semantics::SemanticName>().unwrap())
        else {
            return Err(error("scalar value"));
        };
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"owner":self.owner,"before":self.value,"after":after}),
            diff: diff(asset, self.value, *after),
            reverse_diff: diff(asset, *after, self.value),
        }))
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool> {
        let fresh = self
            .prepare_action_with_context(asset, revision, request, None)?
            .ok_or_else(|| error("scalar preparation"))?;
        Ok(fresh.delta == prepared.delta && prepared.delta["before"] == prepared.delta["after"])
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        let object = delta
            .as_object()
            .ok_or_else(|| error("scalar delta object"))?;
        let owner: AssetId = delta["owner"]
            .as_str()
            .ok_or_else(|| error("scalar delta owner"))?
            .parse()
            .map_err(|_| error("scalar delta owner"))?;
        let (old, new) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        if object.len() != 3 || owner != self.owner || delta[old].as_i64() != Some(self.value) {
            return Err(error("scalar exact endpoint"));
        }
        let value = delta[new]
            .as_i64()
            .ok_or_else(|| error("scalar endpoint type"))?;
        Ok(Arc::new(Self {
            owner,
            value,
            factory: self.factory.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        assert!(
            !self.factory.trap.load(Ordering::SeqCst),
            "ordinary replay must not encode"
        );
        self.factory.encodes.fetch_add(1, Ordering::SeqCst);
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
