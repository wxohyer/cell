//! Bounded, session-local evidence of actual prepared apply attempts. Never author state.
use super::*;
use cell_permission::PrincipalId;
use std::sync::Weak;

const MAX_RECEIPTS: usize = 32;
const MAX_METADATA_BYTES: usize = 64 * 1024;
const MAX_NOOP_RECEIPTS: usize = 256;

struct NoopReceipt {
    request: ProjectCommandRequest,
    result: ProjectCommandResult,
    cursor: ProjectEditCursor,
}

#[derive(Debug)]
struct PreparationIdentity {
    owner: Weak<()>,
    project: db::ProjectId,
    principal: PrincipalId,
    command: crate::ProjectCommandId,
}

/// Opaque observation ticket from one preparation in its original session.
/// Clone before consuming the plan. It is not a persistent ID or a replay capability.
#[derive(Clone, Debug)]
pub struct ProjectPreparedOutcomeTicket(Arc<PreparationIdentity>);
impl ProjectPreparedOutcomeTicket {
    pub fn command_id(&self) -> crate::ProjectCommandId {
        self.0.command
    }
    pub(super) fn same_preparation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProjectPreparedOutcomeUnknownReason {
    /// Includes an unconsumed plan, an evicted receipt, or evidence not retained by this session.
    NotObservedOrExpired,
    ForeignSession,
    /// The actual apply began, but did not produce an observable terminal return.
    Interrupted,
    /// A publication error may have installed state; explicit writer recovery is required.
    PublicationUncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectPreparedCommandOutcome {
    Applied {
        revision: ProjectRevision,
    },
    /// A completed Core attempt did not apply changes. This is not permission to replay it.
    NotApplied {
        revision: ProjectRevision,
        code: Option<ProjectErrorCode>,
    },
    Unknown {
        reason: ProjectPreparedOutcomeUnknownReason,
    },
}

