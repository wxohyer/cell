//! UI-owned identities and data without Project, editor, EUI or device state.
pub mod binding;
pub mod model;
/// Stable curve links and authorized signature projections; see ui/docs/plot-bindings.md.
pub mod plot;
pub mod resource;
pub mod runtime;
pub mod runtime_codec;
pub mod slot;
pub mod validation;
pub use model::{ChildLink, LayoutBudget, UiBehaviorTarget, UiLayoutNode};
pub use resource::{
    RESOURCE_INSTANCE_TAG, UiConstructorProperty, UiPublicSlot, UiResourceInstance,
    UiResourceMountPlan, UiSlotCardinality, UiSlotLayout,
};
pub use slot::{
    StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout,
    StoredLength, StoredSlot,
};
cell_id::define_id!(pub struct UiNodeId("uinode"));
cell_id::define_id!(pub struct UiInstanceId("uiinst"));
cell_id::define_id!(pub struct UiPublicSlotId("uislot"));
pub type NodeId = UiNodeId;

/// Preserve links to a node when its owning UI resource is copied to a new scope.
pub fn copied_node_id(destination: cell_id::CellId, source: UiNodeId) -> UiNodeId {
    cell_id::NamespacedIdGenerator::new(destination).derive(format!("ui/copy/{source}"))
}
