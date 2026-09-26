//! Identity-bound author intents shared by the Blueprint palette, canvas and project controller.
pub use blueprint_editor::BlueprintEditKind;
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintEditContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
}

/// Exact predecessor receipt, issued only after an Applied write and a
/// verified local projection or full author delivery.
/// A queued pointer intent may use this to establish a new, revalidated Draft;
/// it is never a replacement revision for an already constructed Command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintAppliedReceipt {
    pub before: BlueprintEditContext,
    pub after: BlueprintEditContext,
}

#[derive(Clone, Debug)]
pub struct BlueprintEditAction {
    pub context: BlueprintEditContext,
    pub kind: BlueprintEditKind,
}
