pub mod author_codec;
pub mod author_commands;
pub mod behavior;
pub mod blueprint_incremental;
mod discovery;
pub mod layout_delta;
pub mod layout_document;
pub mod owning_working;
#[doc(hidden)]
pub mod paged_author;
pub mod plot_authoring;
mod project_adapter;
pub mod property_discovery;
mod property_effect;
pub mod resource_instance;
pub mod slot_inspector;
pub use cell_ui::{NodeId, UiInstanceId, UiNodeId, UiPublicSlotId};
pub use layout_delta::{LayoutProperty, LayoutPropertyDelta, LayoutPropertyValue};
pub use project_adapter::{FontEditStats, LabelFontPatch, UiProjectAdapter, widget_ref};

#[cfg(all(test, feature = "memory-first-authoring"))]
mod p1_real_mixed_qa_tests;

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
mod reference_current_recovery_tests;
