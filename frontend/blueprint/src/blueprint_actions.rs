//! Identity-bound author intents shared by the Blueprint palette, canvas and project controller.
use blueprint_editor::{BlueprintPinId, NodeId, NodeTemplate};
use cell_project::ProjectRevision;
use cell_semantics::SemanticValue;
use db::{AssetId, ProjectId};
use math::Vec2;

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

#[derive(Clone, Debug, PartialEq)]
pub enum BlueprintEditKind {
    Create {
        template: NodeTemplate,
        position: Vec2,
    },
    Move {
        node: NodeId,
        position: Vec2,
    },
    /// Absolute author positions, committed atomically for the frozen selection.
    MoveMany {
        positions: Vec<(NodeId, Vec2)>,
    },
    #[allow(dead_code)]
    Clone {
        node: NodeId,
        position: Vec2,
    },
    Delete {
        node: NodeId,
    },
    DeleteMany {
        nodes: Vec<NodeId>,
    },
    DuplicateMany {
        nodes: Vec<NodeId>,
        offset: Vec2,
    },
    Paste {
        payload: String,
        offset: Vec2,
    },
    Connect {
        from_node: NodeId,
        from_pin: BlueprintPinId,
        to_node: NodeId,
        to_pin: BlueprintPinId,
    },
    Disconnect {
        node: NodeId,
        pin: BlueprintPinId,
    },
    SetProperty {
        node: NodeId,
        name: String,
        value: SemanticValue,
    },
    Save,
}
