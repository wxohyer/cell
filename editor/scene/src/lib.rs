//! Project adapters and semantic editing for Cell 3D documents.

mod attachment;
pub use attachment::library_binding_context;
mod audio_editing;
mod behavior;
pub mod blueprint_incremental;
mod camera_controller_editing;
mod discovery;
pub use discovery::referenced_assets;
mod document_pages;
pub use document_pages::{project_working_references, project_working_scene};
mod embedded_blueprint_pages;
mod material_bindings;
mod material_editing;
mod package_remap;
mod ui_surface_editing;
pub use material_editing::{SceneMaterialTarget, SceneMaterialValue};
mod material_slots;
pub use material_slots::SceneMaterialSlot;
mod prefab;
mod project_adapter;

pub use prefab::{PrefabProjectAdapter, prefab_component_ref, prefab_entity_ref};
pub use project_adapter::{SceneProjectAdapter, component_ref, entity_ref, scene_root_ref};

mod render_recipe_adapter;
pub use render_recipe_adapter::{
    RenderRecipeProjectAdapter, render_recipe_asset_kind, render_recipe_root_ref,
};

mod resource_adapter;
pub use resource_adapter::ThreeDResourceAdapter;
pub use resource_adapter::{MaterialDefinitionEdit, MaterialTextureBindingEdit};
mod import_record_adapter;
pub use import_record_adapter::ImportRecordAdapter;
mod hdr_import;
mod import_sink;
pub use hdr_import::{HdrImportError, HdrImportTarget, ProjectHdrTextureImport};
mod static_import;
pub use static_import::StaticGltfImport;

mod asset_resource_snapshot;
pub use asset_resource_snapshot::{AssetResourceSnapshot, TextureSnapshotDemand};
mod author_material_resource_snapshot;
pub use author_material_resource_snapshot::{
    AuthorMaterialResourceSnapshot, AuthorMaterialSourceKey,
};
mod author_material_anchor;
mod material_source_proof;
pub use author_material_anchor::{AuthorMaterialAnchor, AuthorMaterialRootKey};
mod material_draft_resources;
pub use editor_resources::{PreparedResources, resource_cache};
pub use material_draft_resources::{
    MaterialDraftDependencies, MaterialDraftDependencyStats, MaterialDraftTextureReaders,
    MaterialDraftTextureSource,
};
mod resource_snapshot;
mod scene_read_port;
pub use resource_snapshot::{
    SceneLoadPlan, SceneLoadProgress, SceneLoadStepBudget, SceneResourceReadiness,
    SceneResourceSnapshot, SceneRootKind, SceneRuntimeSnapshot, SceneSnapshotLimits,
    SceneSnapshotRequest, SceneSnapshotStats,
};
pub use scene_read_port::{
    ProjectSceneReadPort, SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob,
    SceneSnapshotProvenance, SceneSnapshotReadPort, SceneSourceProvenance,
};
mod picking;
pub use picking::SnapshotPickGeometry;

mod editing;
pub use editing::{
    SceneEditRequest, SceneEditTarget, created_scene_entities, created_scene_entities_from_changes,
    created_scene_entity, plan_scene_scalar_edit, prepare_scene_edit, prepare_scene_session_edit,
};
mod fragment;
pub use fragment::{
    MAX_SCENE_FRAGMENT_BYTES, MAX_SCENE_FRAGMENT_ENTITIES, copy_scene_fragment,
    scene_selection_roots,
};

mod document_gltf_import;
mod glb_import;
pub use document_gltf_import::{
    DocumentGltfImportTarget, ImportedGltfAsset, PreparedDocumentGltfImport,
    prepare_document_glb_import, prepare_document_gltf_import,
};
pub use glb_import::{
    GltfImportCleanup, GltfImportError, GltfImportPreparationFailure, GltfImportProfile,
    ImportedScenePrefab, MAX_GLTF_INPUT_BYTES, MAX_SELF_CONTAINED_GLB_BYTES, PreparedGltfImport,
    import_animated_gltf_source, import_gltf_source, import_gltf_source_auto_into,
    import_gltf_source_into, import_self_contained_glb, prepare_gltf_source_auto_into,
    prepare_gltf_source_auto_into_retained,
};

mod effect_adapter;
pub use effect_adapter::{
    EffectAdapter, asset_kinds_compatible, effect_asset_kind, effect_import_candidate,
    effect_root_ref, is_effect_asset_kind,
};
mod effect_behavior;
pub use effect_behavior::{
    effect_anchor_ref, effect_emitter_ref, effect_fire_emitter_ref, effect_fire_simulation_ref,
    effect_library_binding_context, effect_particle_system_ref, effect_sound_ref,
};
pub type EffectResourceSnapshot = AssetResourceSnapshot;

mod effect_bindings;

mod effect_snapshot;
pub use effect_snapshot::{SceneEffectAnchor, SceneEffectInstance};

use editor_resources::effect_resources;

#[cfg(test)]
mod behavior_copy_tests;

#[cfg(test)]
mod behavior_binding_tests;

mod parametric_editing;
