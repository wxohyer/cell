//! Identity-bound author intents shared by the Blueprint palette, canvas and project controller.
pub use blueprint_editor::organization::{Alignment, OrganizationAxis, OrganizationOperation};
pub use blueprint_editor::{BlueprintEditKind, GraphTarget};
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintEditContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub graph: GraphTarget,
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

/// Per-graph navigation key. Revisions do not create new view preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlueprintGraphViewKey {
    pub project: ProjectId,
    pub asset: AssetId,
    pub graph: GraphTarget,
}
impl BlueprintEditContext {
    pub fn view_key(self) -> BlueprintGraphViewKey {
        BlueprintGraphViewKey {
            project: self.project,
            asset: self.asset,
            graph: self.graph,
        }
    }
    pub fn same_graph(self, other: Self) -> bool {
        self.view_key() == other.view_key()
    }
}
