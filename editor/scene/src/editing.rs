//! 场景编辑器编辑命令门面：定义 SceneEditTarget 与 SceneEditRequest，并拆分标量规划、异步准备与校验辅助子模块。

//! Platform-neutral Scene edits prepared through the caller's existing project session.
//!
//! Author reads never create a working copy. A returned plan is opaque and fixes the project
//! revision, candidate change and allocated identities; callers submit it with `apply_prepared`.
//! Keeping the revision in the plan also prevents an earlier Save from saving later edits.

use std::collections::{BTreeMap, BTreeSet};

use cell_3d::{
    document::{
        PrefabDocument, SceneCamera, SceneComponentId, SceneComponentKind, SceneDocument,
        SceneEntityId, SceneTransform,
    },
    import_record::{IMPORT_RECORD_KIND, ImportRecord},
};
use cell_id::{IdGenerator, IdGeneratorExt};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectChange, ProjectCommand,
    ProjectCommandError, ProjectCommandResult, ProjectCommandStatus, ProjectPreparedCommand,
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionPort,
    ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName, SemanticRef,
    SemanticRequestId, SemanticValue,
};
use cell_storage::{OperationContext, StorageError};
use db::{AssetId, ProjectId};

use crate::{
    PrefabProjectAdapter, SceneMaterialTarget, SceneMaterialValue, SceneProjectAdapter,
    component_ref, entity_ref, scene_root_ref,
};

const OPERATION: &str = "prepare Scene edit";
const MAX_AUTHOR_BYTES: u64 = 16 * 1024 * 1024;

/// An explicit document identity at one project revision, independent of UI selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneEditTarget {
    pub project: ProjectId,
    pub scene: AssetId,
    pub expected_project_revision: ProjectRevision,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SceneEditRequest {
    CreateAudioSource {
        parent: Option<SceneEntityId>,
        name: String,
        source: cell_3d::audio::AudioSource,
        transform: SceneTransform,
    },
    AddAudioSource {
        entity: SceneEntityId,
        source: cell_3d::audio::AudioSource,
    },
    SetAudioSource {
        component: SceneComponentId,
        source: cell_3d::audio::AudioSource,
    },
    AddAudioListener {
        entity: SceneEntityId,
        listener: cell_3d::audio::AudioListener,
    },
    SetAudioListener {
        component: SceneComponentId,
        listener: cell_3d::audio::AudioListener,
    },
    SetMainAudioListener {
        listener: Option<SceneComponentId>,
    },
    InstantiateEffect {
        parent: Option<SceneEntityId>,
        effect: AssetId,
        name: String,
    },
    InstantiateGaussian {
        parent: Option<SceneEntityId>,
        source: AssetId,
        name: String,
    },
    AddEffect {
        entity: SceneEntityId,
        effect: cell_3d::document::EffectComponent,
    },
    SetEffect {
        component: cell_3d::document::SceneComponentId,
        effect: cell_3d::document::EffectComponent,
    },
    CreateParametricMesh {
        parent: Option<SceneEntityId>,
        name: String,
        mesh: cell_3d::parametric::ParametricMesh,
        transform: SceneTransform,
    },
    SetParametricMesh {
        component: SceneComponentId,
        mesh: cell_3d::parametric::ParametricMesh,
    },
    CreateCurve {
        parent: Option<SceneEntityId>,
        name: String,
        curve: cell_3d::parametric::ParametricCurve,
        transform: SceneTransform,
    },
    SetCurve {
        component: SceneComponentId,
        curve: cell_3d::parametric::ParametricCurve,
    },
    CreateLight {
        parent: Option<SceneEntityId>,
        name: String,
        light: cell_3d::light::PunctualLight,
    },
    CreateLightAt {
        parent: Option<SceneEntityId>,
        name: String,
        light: cell_3d::light::PunctualLight,
        transform: SceneTransform,
    },
    CreateAreaLight {
        parent: Option<SceneEntityId>,
        name: String,
        light: cell_3d::light::AreaLight,
        transform: SceneTransform,
    },
    CreateCamera {
        parent: Option<SceneEntityId>,
        name: String,
        camera: SceneCamera,
        transform: SceneTransform,
    },
    CreateControlledCamera {
        parent: Option<SceneEntityId>,
        name: String,
        camera: SceneCamera,
        controller: cell_3d::camera_controller::CameraControllerConfig,
        transform: SceneTransform,
    },
    AddAnimator {
        entity: SceneEntityId,
        clips: Vec<AssetId>,
    },
    AddSkinnedMeshRenderer {
        entity: SceneEntityId,
        model: AssetId,
    },
    SetLight {
        component: SceneComponentId,
        light: cell_3d::light::PunctualLight,
    },
    SetAreaLight {
        component: SceneComponentId,
        light: cell_3d::light::AreaLight,
    },
    SetCamera {
        component: SceneComponentId,
        camera: SceneCamera,
    },
    AddCamera {
        entity: SceneEntityId,
        camera: SceneCamera,
    },
    AddUiSurface {
        entity: SceneEntityId,
        surface: cell_3d::ui_surface::UiSurface,
    },
    SetUiSurface {
        component: SceneComponentId,
        surface: cell_3d::ui_surface::UiSurface,
    },
    AddCameraController {
        entity: SceneEntityId,
        config: cell_3d::camera_controller::CameraControllerConfig,
    },
    SetCameraController {
        component: SceneComponentId,
        config: cell_3d::camera_controller::CameraControllerConfig,
    },
    ReplaceCameraController {
        component: SceneComponentId,
        config: cell_3d::camera_controller::CameraControllerConfig,
    },
    RemoveCameraController {
        component: SceneComponentId,
    },
    RemoveComponent {
        component: SceneComponentId,
    },
    SetMainCamera {
        camera: Option<SceneComponentId>,
    },
    SetSectionPlane {
        entity: SceneEntityId,
        plane: Option<cell_3d::document::SceneSectionPlane>,
    },
    SetEntityActive {
        entity: SceneEntityId,
        active: bool,
    },
    SetEntitiesActive {
        entities: Vec<SceneEntityId>,
        active: bool,
    },
    CreateEntity {
        parent: Option<SceneEntityId>,
        name: String,
    },
    DeleteEntity {
        entity: SceneEntityId,
    },
    DeleteEntities {
        entities: Vec<SceneEntityId>,
    },
    CloneEntities {
        entities: Vec<SceneEntityId>,
    },
    PasteFragment {
        payload: String,
        parent: Option<SceneEntityId>,
    },
    RenameEntity {
        entity: SceneEntityId,
        name: String,
    },
    CloneEntity {
        entity: SceneEntityId,
    },
    /// Preserve local Transform and move to a new parent's children, or the Scene roots.
    /// Index is measured after removing the entity; the existing domain clamps it to the end.
    ReparentEntity {
        entity: SceneEntityId,
        parent: Option<SceneEntityId>,
        index: usize,
    },
    /// Atomically move multiple outermost selected subtrees to a parent or root in one transaction.
    /// `index` is the pre-removal insertion slot in the destination sibling list.
    ReparentEntities {
        entities: Vec<SceneEntityId>,
        parent: Option<SceneEntityId>,
        index: usize,
    },
    /// Move within the current siblings, using the same post-removal index as reparent.
    ReorderEntity {
        entity: SceneEntityId,
        index: usize,
    },
    /// Preserve both other translation axes, the complete rotation and the complete scale.
    SetTranslationAxis {
        entity: SceneEntityId,
        axis: usize,
        value: f64,
    },
    /// Commit the three displayed coordinates atomically while retaining rotation and scale.
    SetTranslation {
        entity: SceneEntityId,
        translation: [f64; 3],
    },
    /// Commit complete local TRS atomically through the existing transform_set operation.
    SetTransform {
        entity: SceneEntityId,
        transform: SceneTransform,
    },
    /// Commit local TRS for multiple entities atomically in a single history step.
    SetTransforms {
        transforms: Vec<(SceneEntityId, SceneTransform)>,
    },
    InstantiatePrefab {
        parent: Option<SceneEntityId>,
        prefab: AssetId,
        name: String,
    },
    Save {
        message: String,
    },
    SetMaterialBinding {
        target: SceneMaterialTarget,
        value: SceneMaterialValue,
    },
}


mod prepare;
mod scalar_and_results;
mod validation;

pub use prepare::{prepare_scene_edit, prepare_scene_session_edit};
use prepare::{ScenePlan, ScenePreparationMode};
pub use scalar_and_results::{created_scene_entities, created_scene_entities_from_changes, created_scene_entity, plan_scene_scalar_edit};
use validation::*;
