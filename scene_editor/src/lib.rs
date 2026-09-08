//! Project adapters and semantic editing for Cell 3D documents.

mod discovery;
mod prefab;
mod project_adapter;

pub use prefab::PrefabProjectAdapter;
pub use project_adapter::{SceneProjectAdapter, component_ref, entity_ref, scene_root_ref};

mod resource_adapter;
pub use resource_adapter::ThreeDResourceAdapter;
