//! Bounded, session-local evidence of actual prepared apply attempts. Never author state.
#![allow(dead_code)]
use super::*;
use cell_permission::PrincipalId;
use std::sync::Weak;



#[derive(Debug)]
#[allow(dead_code)]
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


impl ProjectPreparedOutcomeTicket {
    pub fn command_id(&self) -> crate::ProjectCommandId {
        self.0.command
    }
}
