//! The document body has exactly one representation owned by the working copy.
//! Typed bodies are immutable; bytes are a memoized read/publication projection.
use crate::ProjectDomainWorkingState;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

cell_id::define_id!(pub struct ProjectDocumentRootId("projectroot"));
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    fmt,
    ops::Deref,
    sync::{Arc, OnceLock, Weak},
};

#[derive(Clone)]
pub struct ProjectDocumentBytes(Arc<Body>);

/// A cache reference that does not keep the authoritative document body alive.
#[derive(Clone)]
pub struct WeakProjectDocumentBytes(Weak<Body>);

impl WeakProjectDocumentBytes {
    pub fn upgrade(&self) -> Option<ProjectDocumentBytes> {
        self.0.upgrade().map(ProjectDocumentBytes)
    }
}

struct Body {
    identity: ProjectDocumentRootId,
    state: Option<Arc<dyn ProjectDomainWorkingState>>,
    bytes: OnceLock<Vec<u8>>,
}

impl ProjectDocumentBytes {
    pub fn from_working_state(state: Arc<dyn ProjectDomainWorkingState>) -> Self {
        Self(Arc::new(Body {
            identity: SystemIdGenerator.generate(),
            state: Some(state),
            bytes: OnceLock::new(),
        }))
    }

    pub(crate) fn with_baseline(state: Arc<dyn ProjectDomainWorkingState>, bytes: Vec<u8>) -> Self {
        Self(Arc::new(Body {
            identity: SystemIdGenerator.generate(),
            state: Some(state),
            bytes: OnceLock::from(bytes),
        }))
    }

    pub fn working_state(&self) -> Option<&Arc<dyn ProjectDomainWorkingState>> {
        self.0.state.as_ref()
    }

    /// Opaque identity remains stable across clones and cannot alias after Undo.
    pub fn root_identity(&self) -> ProjectDocumentRootId {
        self.0.identity
    }

    pub fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        self.working_state()?.component(schema)
    }

    /// Explicit full-body projection. Reject before encoding when its verified
    /// conservative bound exceeds the caller's budget.
    pub fn materialize(&self, max_bytes: usize) -> Result<&[u8], crate::ProjectCommandError> {
        if self.size_upper_bound() > max_bytes {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::BudgetExceeded,
                "document materialization exceeds budget",
            ));
        }
        let bytes: &Vec<u8> = self;
        if bytes.len() > max_bytes {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::BudgetExceeded,
                "document encoder exceeded its declared byte bound",
            ));
        }
        Ok(bytes)
    }

    pub fn is_materialized(&self) -> bool {
        self.0.bytes.get().is_some()
    }
    pub fn size_upper_bound(&self) -> usize {
        self.0.bytes.get().map_or_else(
            || {
                self.0
                    .state
                    .as_ref()
                    .expect("typed document body")
                    .encoded_size_upper_bound()
            },
            Vec::len,
        )
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn downgrade(&self) -> WeakProjectDocumentBytes {
        WeakProjectDocumentBytes(Arc::downgrade(&self.0))
    }
}

impl From<Vec<u8>> for ProjectDocumentBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Arc::new(Body {
            identity: SystemIdGenerator.generate(),
            state: None,
            bytes: OnceLock::from(bytes),
        }))
    }
}

impl From<Arc<Vec<u8>>> for ProjectDocumentBytes {
    fn from(bytes: Arc<Vec<u8>>) -> Self {
        Arc::unwrap_or_clone(bytes).into()
    }
}

impl Default for ProjectDocumentBytes {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl Deref for ProjectDocumentBytes {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        let mut request = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::DocumentMaterializeRequest,
            None,
        );
        request.set_work(crate::diagnostics::ProjectPerformanceWork {
            items: 1,
            logical_bytes: self.size_upper_bound() as u64,
            physical_bytes: 0,
        });
        self.0.bytes.get_or_init(|| {
            let mut span = crate::diagnostics::ProjectPerformanceSpan::start(
                crate::diagnostics::ProjectPerformanceStage::DocumentMaterialize,
                None,
            );
            let bytes = self.0.state.as_ref().expect("typed document body").encode();
            span.set_work(crate::diagnostics::ProjectPerformanceWork {
                items: 1,
                logical_bytes: bytes.len() as u64,
                physical_bytes: 0,
            });
            bytes
        })
    }
}

impl AsRef<Vec<u8>> for ProjectDocumentBytes {
    fn as_ref(&self) -> &Vec<u8> {
        self
    }
}

impl PartialEq for ProjectDocumentBytes {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.as_ref() == other.as_ref()
    }
}
impl Eq for ProjectDocumentBytes {}

impl fmt::Debug for ProjectDocumentBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectDocumentBytes")
            .field("typed", &self.0.state.as_ref().map(|state| state.schema()))
            .field("materialized_len", &self.0.bytes.get().map(Vec::len))
            .finish()
    }
}

impl Serialize for ProjectDocumentBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_ref().serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for ProjectDocumentBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_reference_preserves_identity_without_keeping_the_body_alive() {
        let body = ProjectDocumentBytes::from(b"author document".to_vec());
        let weak = body.downgrade();
        let upgraded = weak.upgrade().expect("live document body");
        assert!(body.ptr_eq(&upgraded));
        drop(upgraded);
        drop(body);
        assert!(weak.upgrade().is_none());
    }
}
