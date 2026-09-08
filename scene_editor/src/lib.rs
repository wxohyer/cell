//! Project adapters and semantic editing for Cell 3D documents.

mod discovery;
mod material_bindings;
mod prefab;
mod project_adapter;

pub use prefab::PrefabProjectAdapter;
pub use project_adapter::{SceneProjectAdapter, component_ref, entity_ref, scene_root_ref};

mod resource_adapter;
pub use resource_adapter::ThreeDResourceAdapter;
mod import_record_adapter;
pub use import_record_adapter::ImportRecordAdapter;
mod static_import;
pub use static_import::StaticGltfImport;

mod resource_snapshot;
pub use resource_snapshot::{SceneResourceSnapshot, SceneSnapshotLimits, SceneSnapshotStats};

mod editing;
pub use editing::{SceneEditRequest, SceneEditTarget, created_scene_entity, prepare_scene_edit};

mod glb_import;
pub use glb_import::{
    GlbImportError, ImportedScenePrefab, MAX_SELF_CONTAINED_GLB_BYTES, import_self_contained_glb,
};
