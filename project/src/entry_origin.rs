//! Process-local historical producer association. Not a payload hash/seal,
//! accepted receipt, permission grant, semantic image or persistent entry ID.
//! No serialization and no inference from a logical ChangeSetId.
use crate::history_objects::AuthorCursor;
use crate::{ProjectCommandId, ProjectCommandRequest, ProjectRevision};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProducerKind {
    SessionCommand,
    DurableCommand,
    ExplicitSaveCheckpoint,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UnprovenReason {
    Constructed,
    RecoveryRecord,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum EntryOrigin {
    Unproven(UnprovenReason),
    Single(Arc<EntryProducer>),
    /// More than one contributing acceptance. Not a complete contributor log;
    /// cannot become old wire KnownCommand or a fabricated legacy locator.
    MergedUnproven,
}
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct EntryProducer {
    project: db::ProjectId,
    command_id: ProjectCommandId,
    kind: ProducerKind,
    principal: cell_permission::PrincipalId,
    original_expected_revision: ProjectRevision,
    original_expected_cursor: Option<AuthorCursor>,
}
impl EntryProducer {
    /// Call only from an existing validated fresh-command path. The ORIGINAL
    /// request is required, before any save-alias effective revision rewrite.
    /// This captures only fixed metadata, never clones/encodes command bodies.
    pub(crate) fn from_validated_request(
        project: db::ProjectId,
        request: &ProjectCommandRequest,
        kind: ProducerKind,
        cursor: Option<AuthorCursor>,
    ) -> Arc<Self> {
        Arc::new(Self {
            project,
            command_id: request.command_id,
            kind,
            principal: request.principal.principal(),
            original_expected_revision: request.expected_revision,
            original_expected_cursor: cursor,
        })
    }
    pub(crate) fn project(&self) -> db::ProjectId {
        self.project
    }
    pub(crate) fn command_id(&self) -> ProjectCommandId {
        self.command_id
    }
    pub(crate) fn kind(&self) -> ProducerKind {
        self.kind
    }
    pub(crate) fn principal(&self) -> cell_permission::PrincipalId {
        self.principal
    }
    pub(crate) fn original_expected_revision(&self) -> ProjectRevision {
        self.original_expected_revision
    }
    pub(crate) fn original_expected_cursor(&self) -> Option<AuthorCursor> {
        self.original_expected_cursor
    }
}
impl EntryOrigin {
    pub(crate) fn single(&self) -> Option<&EntryProducer> {
        match self {
            Self::Single(p) => Some(p),
            _ => None,
        }
    }
    /// Fixed conservative charge for every state; apply/revert/rebase never
    /// changes it, and merged scratch admission remains the existing db rule.
    pub(crate) const fn charge() -> usize {
        std::mem::size_of::<Self>()
            + std::mem::size_of::<EntryProducer>()
            + 2 * std::mem::size_of::<usize>()
    }
}
