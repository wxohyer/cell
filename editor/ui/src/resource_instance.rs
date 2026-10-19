//! Author-side specialization of the shared UI composition model.
pub(crate) use cell_ui::resource::unique_map;
pub use cell_ui::resource::{
    RESOURCE_INSTANCE_TAG, UiConstructorProperty, UiPublicSlot, UiSlotCardinality, UiSlotLayout,
};
pub type UiResourceInstance =
    cell_ui::UiResourceInstance<cell_project::ProjectDomainAssetReference>;
pub type UiResourceMountPlan =
    cell_ui::UiResourceMountPlan<cell_project::ProjectDomainAssetReference>;
