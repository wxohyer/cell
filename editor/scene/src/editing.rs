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
    MakeCurveEditable {
        component: SceneComponentId,
    },
    SetCurveClosed {
        component: SceneComponentId,
        closed: bool,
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

/// Pure planning for common local Scene fields. The GUI and a session-local
/// author edit both call this function after obtaining the same authorized
/// author document. It never reads a Widget or publishes a Project revision.
pub fn plan_scene_scalar_edit<G: IdGenerator>(
    asset: AssetId,
    scene: &SceneDocument,
    author_revision: u64,
    request: &SceneEditRequest,
    ids: &mut G,
) -> Result<Option<ProjectCommand>, Error> {
    let (reference, operation, arguments) = match request {
        SceneEditRequest::RenameEntity { entity, name } => {
            require_entity(scene, *entity)?;
            let name = name.trim();
            if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                return Err(error(Code::InvalidRequest, "scene entity name is invalid"));
            }
            if scene.entities[entity].name == name {
                return Ok(None);
            }
            (
                entity_ref(asset, *entity),
                "scene.entity_rename",
                BTreeMap::from([(
                    semantic_name("scene.name"),
                    SemanticValue::Text(name.into()),
                )]),
            )
        }
        SceneEditRequest::SetTranslationAxis {
            entity,
            axis,
            value,
        } => {
            if *axis >= 3 || !value.is_finite() {
                return Err(error(
                    Code::InvalidRequest,
                    "translation axis or value is invalid",
                ));
            }
            require_entity(scene, *entity)?;
            let mut transform = scene
                .transform(*entity)
                .cloned()
                .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
            if transform.translation[*axis] == *value {
                return Ok(None);
            }
            transform.translation[*axis] = *value;
            (
                entity_ref(asset, *entity),
                "scene.transform_set",
                transform_arguments(transform),
            )
        }
        SceneEditRequest::SetTranslation {
            entity,
            translation,
        } => {
            require_entity(scene, *entity)?;
            if translation.iter().any(|value| !value.is_finite()) {
                return Err(error(
                    Code::InvalidRequest,
                    "translation values must be finite",
                ));
            }
            let mut transform = scene
                .transform(*entity)
                .cloned()
                .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
            if transform.translation == *translation {
                return Ok(None);
            }
            transform.translation = *translation;
            (
                entity_ref(asset, *entity),
                "scene.transform_set",
                transform_arguments(transform),
            )
        }
        SceneEditRequest::SetTransform { entity, transform } => {
            require_entity(scene, *entity)?;
            transform
                .validate()
                .map_err(|failure| error(Code::InvalidRequest, failure.to_string()))?;
            let current = scene
                .transform(*entity)
                .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
            if current == transform {
                return Ok(None);
            }
            (
                entity_ref(asset, *entity),
                "scene.transform_set",
                transform_arguments(*transform),
            )
        }
        _ => return Err(error(Code::Unsupported, "not a scalar Scene edit")),
    };
    Ok(Some(ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: ids.generate::<SemanticRequestId>(),
            target: reference,
            operation: semantic_name(operation),
            arguments,
            expected_revision: Some(author_revision),
            dry_run: false,
        },
    }))
}

/// Read authorized current author input and prepare the existing Scene/Project operation.
///
/// `None` means the requested author state already matches, or the Scene is already clean.
/// It does not create an Undo entry or allocate an entity. Each author document is bounded to
/// 16 MiB; the optional context byte budget additionally bounds their cumulative input bytes.
/// Prefab instantiation reads the explicitly requested Prefab at the same project revision.
///
/// This function neither executes commands nor owns a session, working copy, selection or
/// history. Preparation and later application retain the project's existing authorization and
/// stale-plan checks. Cancellation can discard a prepared plan; it cannot undo a later apply.
pub async fn prepare_scene_edit<G: IdGenerator>(
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    request: SceneEditRequest,
    label: &str,
    ids: &mut G,
    context: OperationContext,
) -> Result<Option<ProjectPreparedCommand>, Error> {
    match prepare_scene_edit_impl(
        port,
        target,
        request,
        label,
        ids,
        context,
        ScenePreparationMode::Published,
    )
    .await?
    {
        Some(ScenePlan::Published(prepared)) => Ok(Some(prepared)),
        None => Ok(None),
        Some(ScenePlan::Accepted(_)) => Err(error(
            Code::InvalidRequest,
            "published Scene planner returned an author command",
        )),
    }
}

/// Prepare the same domain operation against the exact current Accepted Root.
/// This does not publish, save or alter history. The caller must submit the
/// returned command with the unchanged published revision and edit cursor.
/// Structural edits may materialize their host; they never discard pending edits.
pub async fn prepare_scene_session_edit<G: IdGenerator>(
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    request: SceneEditRequest,
    label: &str,
    ids: &mut G,
    context: OperationContext,
    expected_cursor: cell_project::ProjectEditCursor,
) -> Result<Option<ProjectCommand>, Error> {
    if matches!(&request, SceneEditRequest::Save { .. }) {
        return Err(error(
            Code::Unsupported,
            "Scene session planning cannot publish; use the explicit session SaveAll lane",
        ));
    }
    let mode = ScenePreparationMode::Accepted(expected_cursor);
    check_scene_baseline(port, target, mode)?;
    match prepare_scene_edit_impl(port, target, request, label, ids, context, mode).await? {
        Some(ScenePlan::Accepted(command)) => {
            check_scene_baseline(port, target, mode)?;
            Ok(Some(command))
        }
        None => {
            check_scene_baseline(port, target, mode)?;
            Ok(None)
        }
        Some(ScenePlan::Published(_)) => Err(error(
            Code::InvalidRequest,
            "Scene session planner returned a publication",
        )),
    }
}

#[derive(Clone, Copy)]
enum ScenePreparationMode {
    Published,
    Accepted(cell_project::ProjectEditCursor),
}
enum ScenePlan {
    Published(ProjectPreparedCommand),
    Accepted(ProjectCommand),
}

async fn prepare_scene_edit_impl<G: IdGenerator>(
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    request: SceneEditRequest,
    label: &str,
    ids: &mut G,
    context: OperationContext,
    mode: ScenePreparationMode,
) -> Result<Option<ScenePlan>, Error> {
    check_context(&context, 0)?;
    if let SceneEditRequest::SetTranslationAxis { axis, value, .. } = &request
        && (*axis >= 3 || !value.is_finite())
    {
        return Err(error(
            Code::InvalidRequest,
            "translation axis or value is invalid",
        ));
    }
    check_scene_baseline(port, target, mode)?;
    if port.access_mode()? != cell_project::ProjectAccessMode::Writable {
        return Err(error(
            Code::ReadOnly,
            "Scene edits require a writable project session",
        ));
    }
    let catalog = port.current_catalog()?;
    let is_prefab = match catalog.assets.get(&target.scene).map(|asset| &asset.kind) {
        Some(db::AssetKind::Scene) => false,
        Some(db::AssetKind::Prefab) => true,
        _ => {
            return Err(error(
                Code::InvalidTarget,
                "author target is not Scene or Prefab",
            ));
        }
    };
    if is_prefab
        && matches!(
            &request,
            SceneEditRequest::SetMainCamera { .. } | SceneEditRequest::SetMainAudioListener { .. }
        )
    {
        return Err(error(
            Code::InvalidRequest,
            "Prefab definitions do not own a Scene main Camera",
        ));
    }
    let mut read_bytes = 0;
    let author = read_author_for_mode(
        mode,
        port,
        target,
        target.scene,
        if is_prefab {
            "cell.prefab"
        } else {
            "cell.scene"
        },
        &context,
        &mut read_bytes,
    )
    .await?;
    let scene = if is_prefab {
        PrefabProjectAdapter::new()
            .decode(&author.document.bytes)
            .map_err(adapter_error)?
            .scene
    } else {
        SceneProjectAdapter::new()
            .decode(&author.document.bytes)
            .map_err(adapter_error)?
    };
    check_scene_baseline(port, target, mode)?;
    check_context(&context, read_bytes)?;

    if matches!(
        &request,
        SceneEditRequest::RenameEntity { .. }
            | SceneEditRequest::SetTranslationAxis { .. }
            | SceneEditRequest::SetTranslation { .. }
            | SceneEditRequest::SetTransform { .. }
    ) {
        return match plan_scene_scalar_edit(
            target.scene,
            &scene,
            author.document.revision,
            &request,
            ids,
        )? {
            Some(mut command) => {
                if is_prefab
                    && let ProjectCommand::ApplySemanticAction { request, .. } = &mut command
                {
                    crate::prefab::scene_request_to_prefab(request).map_err(adapter_error)?;
                }
                finish_scene_command(mode, port, target, command, label, &context, read_bytes)
                    .await
                    .map(Some)
            }
            None => Ok(None),
        };
    }

    let create_controller = match &request {
        SceneEditRequest::CreateControlledCamera { controller, .. } => Some(controller.clone()),
        _ => None,
    };
    let clone_entities = matches!(&request, SceneEditRequest::CloneEntities { .. });
    let replacing_controller = matches!(&request, SceneEditRequest::ReplaceCameraController { .. });
    let (reference, operation, arguments) = match request {
        SceneEditRequest::CreateAudioSource {
            parent,
            name,
            source,
            transform,
        } => {
            source
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            transform
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let reference = match parent {
                Some(parent) => {
                    require_entity(&scene, parent)?;
                    entity_ref(target.scene, parent)
                }
                None => scene_root_ref(target.scene),
            };
            let mut args = crate::audio_editing::arguments("scene.audio_source", &source)
                .map_err(adapter_error)?;
            args.insert(semantic_name("scene.name"), SemanticValue::Text(name));
            args.extend(
                crate::audio_editing::arguments("scene.initial_transform", &transform)
                    .map_err(adapter_error)?,
            );
            (reference, "scene.audio_source_create", args)
        }
        SceneEditRequest::AddUiSurface { entity, surface } => (
            {
                require_entity(&scene, entity)?;
                entity_ref(target.scene, entity)
            },
            "scene.ui_surface_add",
            crate::ui_surface_editing::arguments(&surface).map_err(adapter_error)?,
        ),
        SceneEditRequest::SetUiSurface { component, surface } => {
            let stored = scene
                .components
                .get(&component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing UI surface component"))?;
            if !matches!(stored.kind, SceneComponentKind::UiSurface(_)) {
                return Err(error(
                    Code::InvalidTarget,
                    "target is not a UI surface component",
                ));
            }
            (
                component_ref(target.scene, stored.entity, component),
                "scene.ui_surface_set",
                crate::ui_surface_editing::arguments(&surface).map_err(adapter_error)?,
            )
        }
        SceneEditRequest::AddAudioSource { entity, source } => {
            require_entity(&scene, entity)?;
            source
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                entity_ref(target.scene, entity),
                "scene.audio_source_add",
                crate::audio_editing::arguments("scene.audio_source", &source)
                    .map_err(adapter_error)?,
            )
        }
        SceneEditRequest::SetAudioSource { component, source } => {
            source
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing AudioSource"))?;
            if !matches!(stored.kind, SceneComponentKind::AudioSource(_)) {
                return Err(error(Code::InvalidTarget, "target is not an AudioSource"));
            }
            if stored.kind == SceneComponentKind::AudioSource(source.clone()) {
                return Ok(None);
            }
            (
                component_ref(target.scene, stored.entity, component),
                "scene.audio_source_set",
                crate::audio_editing::arguments("scene.audio_source", &source)
                    .map_err(adapter_error)?,
            )
        }
        SceneEditRequest::AddAudioListener { entity, listener } => {
            require_entity(&scene, entity)?;
            (
                entity_ref(target.scene, entity),
                "scene.audio_listener_add",
                crate::audio_editing::arguments("scene.audio_listener", &listener)
                    .map_err(adapter_error)?,
            )
        }
        SceneEditRequest::SetAudioListener {
            component,
            listener,
        } => {
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing AudioListener"))?;
            if !matches!(stored.kind, SceneComponentKind::AudioListener(_)) {
                return Err(error(Code::InvalidTarget, "target is not an AudioListener"));
            }
            if stored.kind == SceneComponentKind::AudioListener(listener) {
                return Ok(None);
            }
            (
                component_ref(target.scene, stored.entity, component),
                "scene.audio_listener_set",
                crate::audio_editing::arguments("scene.audio_listener", &listener)
                    .map_err(adapter_error)?,
            )
        }
        SceneEditRequest::SetMainAudioListener { listener } => {
            if scene.main_audio_listener == listener {
                return Ok(None);
            }
            let mut candidate = scene.clone();
            candidate
                .set_main_audio_listener(listener)
                .map_err(|e| error(Code::InvalidTarget, e.to_string()))?;
            (
                scene_root_ref(target.scene),
                "scene.audio_listener_main_set",
                BTreeMap::from([(
                    semantic_name("scene.main_audio_listener"),
                    listener.map_or(SemanticValue::Null, |id| {
                        SemanticValue::Text(id.to_string())
                    }),
                )]),
            )
        }
        SceneEditRequest::InstantiateEffect {
            parent,
            effect,
            name,
        } => {
            let reference = parent_reference(target.scene, &scene, parent)?;
            let definition = read_author_for_mode(
                mode,
                port,
                target,
                effect,
                "cell.effect",
                &context,
                &mut read_bytes,
            )
            .await?;
            let document = crate::EffectAdapter::new()
                .decode(&definition.document.bytes)
                .map_err(adapter_error)?;
            let cell_3d::asset::AssetData::Effect(asset) = document.data else {
                unreachable!("EffectAdapter guarantees Effect data")
            };
            (
                reference,
                "scene.effect_instantiate",
                BTreeMap::from([
                    (
                        semantic_name("scene.effect_asset"),
                        SemanticValue::Text(effect.to_string()),
                    ),
                    (
                        semantic_name("scene.effect_anchors"),
                        SemanticValue::List(
                            asset
                                .anchors
                                .iter()
                                .map(|anchor| SemanticValue::Text(anchor.id.as_str().to_owned()))
                                .collect(),
                        ),
                    ),
                    (semantic_name("scene.name"), SemanticValue::Text(name)),
                ]),
            )
        }
        SceneEditRequest::InstantiateGaussian {
            parent,
            source,
            name,
        } => (
            parent_reference(target.scene, &scene, parent)?,
            "scene.gaussian_instantiate",
            BTreeMap::from([
                (
                    semantic_name("scene.gaussian"),
                    SemanticValue::Text(source.to_string()),
                ),
                (semantic_name("scene.name"), SemanticValue::Text(name)),
            ]),
        ),
        SceneEditRequest::AddEffect { entity, effect } => (
            crate::entity_ref(target.scene, entity),
            "scene.effect_add",
            BTreeMap::from([(
                "scene.effect".parse().unwrap(),
                SemanticValue::Text(
                    serde_json::to_string(&effect)
                        .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                ),
            )]),
        ),
        SceneEditRequest::SetEffect { component, effect } => {
            let owner = scene
                .components
                .get(&component)
                .ok_or_else(|| error(Code::InvalidTarget, "Effect component absent"))?;
            if owner.kind == cell_3d::document::SceneComponentKind::Effect(effect.clone()) {
                return Ok(None);
            }
            (
                crate::component_ref(target.scene, owner.entity, component),
                "scene.effect_set",
                BTreeMap::from([(
                    "scene.effect".parse().unwrap(),
                    SemanticValue::Text(
                        serde_json::to_string(&effect)
                            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                    ),
                )]),
            )
        }
        SceneEditRequest::CreateParametricMesh {
            parent,
            name,
            mesh,
            transform,
        } => {
            mesh.validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            transform
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                parent_reference(target.scene, &scene, parent)?,
                "scene.parametric_mesh_create",
                BTreeMap::from([
                    (semantic_name("scene.name"), SemanticValue::Text(name)),
                    (
                        semantic_name("scene.parametric_mesh"),
                        SemanticValue::Text(
                            serde_json::to_string(&mesh)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                    (
                        semantic_name("scene.initial_transform"),
                        SemanticValue::Text(
                            serde_json::to_string(&transform)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                ]),
            )
        }
        SceneEditRequest::CreateCurve {
            parent,
            name,
            curve,
            transform,
        } => {
            curve
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            transform
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                parent_reference(target.scene, &scene, parent)?,
                "scene.curve_create",
                BTreeMap::from([
                    (semantic_name("scene.name"), SemanticValue::Text(name)),
                    (
                        semantic_name("scene.curve"),
                        SemanticValue::Text(
                            serde_json::to_string(&curve)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                    (
                        semantic_name("scene.initial_transform"),
                        SemanticValue::Text(
                            serde_json::to_string(&transform)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                ]),
            )
        }
        SceneEditRequest::SetParametricMesh { component, mesh } => {
            mesh.validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let owner = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Mesh component"))?;
            let current = cell_3d::parametric::ParametricMesh::from_component(&owner.kind)
                .ok_or_else(|| error(Code::InvalidTarget, "target is not a parametric Mesh"))?;
            if current.kind() != mesh.kind() {
                return Err(error(
                    Code::InvalidTarget,
                    "Mesh type must match its component",
                ));
            }
            if current == mesh {
                return Ok(None);
            }
            (
                component_ref(target.scene, owner.entity, component),
                "scene.parametric_mesh_set",
                BTreeMap::from([(
                    semantic_name("scene.parametric_mesh"),
                    SemanticValue::Text(
                        serde_json::to_string(&mesh)
                            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                    ),
                )]),
            )
        }
        SceneEditRequest::SetCurve { component, curve } => {
            curve
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let owner = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Curve component"))?;
            let current = cell_3d::parametric::ParametricCurve::from_component(&owner.kind)
                .ok_or_else(|| error(Code::InvalidTarget, "target is not a Curve"))?;
            crate::parametric_editing::validate_curve_replacement(&current, &curve)
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            if current == curve {
                return Ok(None);
            }
            (
                component_ref(target.scene, owner.entity, component),
                "scene.curve_set",
                BTreeMap::from([(
                    semantic_name("scene.curve"),
                    SemanticValue::Text(
                        serde_json::to_string(&curve)
                            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                    ),
                )]),
            )
        }
        SceneEditRequest::SetCurveClosed { component, closed } => {
            let owner = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Curve component"))?;
            let current = cell_3d::parametric::ParametricCurve::from_component(&owner.kind)
                .ok_or_else(|| error(Code::InvalidTarget, "target is not a Curve"))?;
            if current.is_closed() == closed {
                return Ok(None);
            }
            (
                component_ref(target.scene, owner.entity, component),
                "scene.curve_closed_set",
                BTreeMap::from([(semantic_name("scene.closed"), SemanticValue::Bool(closed))]),
            )
        }
        SceneEditRequest::MakeCurveEditable { component } => {
            let owner = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Curve component"))?;
            let current = cell_3d::parametric::ParametricCurve::from_component(&owner.kind)
                .ok_or_else(|| error(Code::InvalidTarget, "target is not a Curve"))?;
            if !crate::parametric_editing::is_circle(&current) {
                return Ok(None);
            }
            (
                component_ref(target.scene, owner.entity, component),
                "scene.curve_make_editable",
                BTreeMap::new(),
            )
        }
        SceneEditRequest::AddCamera { entity, camera } => {
            require_entity(&scene, entity)?;
            camera
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                entity_ref(target.scene, entity),
                "scene.camera_add",
                BTreeMap::from([(
                    semantic_name("scene.camera"),
                    SemanticValue::Text(
                        serde_json::to_string(&camera)
                            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                    ),
                )]),
            )
        }
        SceneEditRequest::AddCameraController { entity, config } => {
            require_entity(&scene, entity)?;
            (
                entity_ref(target.scene, entity),
                "scene.camera_controller_add",
                crate::camera_controller_editing::arguments(&config).map_err(adapter_error)?,
            )
        }
        SceneEditRequest::SetCameraController { component, config }
        | SceneEditRequest::ReplaceCameraController { component, config } => {
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Camera controller"))?;
            let old =
                cell_3d::camera_controller::CameraControllerConfig::from_component(&stored.kind)
                    .ok_or_else(|| {
                        error(Code::InvalidTarget, "target is not a Camera controller")
                    })?;
            if replacing_controller == (old.kind() == config.kind()) {
                return Err(error(
                    Code::InvalidRequest,
                    "same-kind controller edits use Set; a different kind requires Replace",
                ));
            }
            if old == config {
                return Ok(None);
            }
            let operation = if !replacing_controller {
                "scene.camera_controller_set"
            } else {
                "scene.camera_controller_replace"
            };
            (
                component_ref(target.scene, stored.entity, component),
                operation,
                crate::camera_controller_editing::arguments(&config).map_err(adapter_error)?,
            )
        }
        SceneEditRequest::RemoveCameraController { component } => {
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Camera controller"))?;
            if cell_3d::camera_controller::CameraControllerConfig::from_component(&stored.kind)
                .is_none()
            {
                return Err(error(
                    Code::InvalidTarget,
                    "target is not a Camera controller",
                ));
            }
            (
                component_ref(target.scene, stored.entity, component),
                "scene.camera_controller_remove",
                BTreeMap::new(),
            )
        }
        SceneEditRequest::RemoveComponent { component } => {
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing author component"))?;
            (
                component_ref(target.scene, stored.entity, component),
                "scene.component_remove",
                BTreeMap::new(),
            )
        }
        SceneEditRequest::CreateLight {
            parent,
            name,
            light,
        } => {
            light
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let mut args = crate::project_adapter::light_arguments(&light);
            args.insert(semantic_name("scene.name"), SemanticValue::Text(name));
            (
                parent_reference(target.scene, &scene, parent)?,
                "scene.light_create",
                args,
            )
        }
        SceneEditRequest::CreateLightAt {
            parent,
            name,
            light,
            transform,
        } => {
            light
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            transform
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let mut args = crate::project_adapter::light_arguments(&light);
            args.insert(semantic_name("scene.name"), SemanticValue::Text(name));
            args.insert(
                semantic_name("scene.initial_transform"),
                SemanticValue::Text(
                    serde_json::to_string(&transform)
                        .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                ),
            );
            (
                parent_reference(target.scene, &scene, parent)?,
                "scene.light_create",
                args,
            )
        }
        SceneEditRequest::CreateAreaLight {
            parent,
            name,
            light,
            transform,
        } => {
            light
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            transform
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                parent_reference(target.scene, &scene, parent)?,
                "scene.area_light_create",
                BTreeMap::from([
                    (semantic_name("scene.name"), SemanticValue::Text(name)),
                    (
                        semantic_name("scene.area_light"),
                        SemanticValue::Text(
                            serde_json::to_string(&light)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                    (
                        semantic_name("scene.initial_transform"),
                        SemanticValue::Text(
                            serde_json::to_string(&transform)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                ]),
            )
        }
        SceneEditRequest::CreateCamera {
            parent,
            name,
            camera,
            transform,
        }
        | SceneEditRequest::CreateControlledCamera {
            parent,
            name,
            camera,
            transform,
            ..
        } => {
            camera
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            transform
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                parent_reference(target.scene, &scene, parent)?,
                if create_controller.is_some() {
                    "scene.controlled_camera_create"
                } else {
                    "scene.camera_create"
                },
                BTreeMap::from([
                    (semantic_name("scene.name"), SemanticValue::Text(name)),
                    (
                        semantic_name("scene.camera"),
                        SemanticValue::Text(
                            serde_json::to_string(&camera)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                    (
                        semantic_name("scene.initial_transform"),
                        SemanticValue::Text(
                            serde_json::to_string(&transform)
                                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                        ),
                    ),
                ])
                .into_iter()
                .chain(
                    create_controller
                        .as_ref()
                        .map(crate::camera_controller_editing::arguments)
                        .transpose()
                        .map_err(adapter_error)?
                        .unwrap_or_default(),
                )
                .collect(),
            )
        }
        SceneEditRequest::SetLight { component, light } => {
            light
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing light component"))?;
            let correct_type = matches!(
                (&stored.kind, &light),
                (
                    SceneComponentKind::PointLight(_),
                    cell_3d::light::PunctualLight::Point { .. }
                ) | (
                    SceneComponentKind::DirectionalLight(_),
                    cell_3d::light::PunctualLight::Directional { .. }
                ) | (
                    SceneComponentKind::SpotLight(_),
                    cell_3d::light::PunctualLight::Spot { .. }
                )
            );
            if !correct_type {
                return Err(error(
                    Code::InvalidTarget,
                    "light type must match its component",
                ));
            }
            let unchanged = match &stored.kind {
                SceneComponentKind::PointLight(current) => {
                    cell_3d::light::PunctualLight::from(current) == light
                }
                SceneComponentKind::DirectionalLight(current) => {
                    cell_3d::light::PunctualLight::from(current) == light
                }
                SceneComponentKind::SpotLight(current) => {
                    cell_3d::light::PunctualLight::from(current) == light
                }
                _ => false,
            };
            if unchanged {
                return Ok(None);
            }
            let operation = "scene.light_set";
            (
                component_ref(target.scene, stored.entity, component),
                operation,
                crate::project_adapter::light_arguments(&light),
            )
        }
        SceneEditRequest::SetAreaLight { component, light } => {
            light
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing AreaLight component"))?;
            if !matches!(&stored.kind, SceneComponentKind::AreaLight(_)) {
                return Err(error(Code::InvalidTarget, "target is not an AreaLight"));
            }
            if stored.kind == SceneComponentKind::AreaLight(light.clone()) {
                return Ok(None);
            }
            (
                component_ref(target.scene, stored.entity, component),
                "scene.area_light_set",
                BTreeMap::from([(
                    semantic_name("scene.area_light"),
                    SemanticValue::Text(
                        serde_json::to_string(&light)
                            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                    ),
                )]),
            )
        }
        SceneEditRequest::SetCamera { component, camera } => {
            camera
                .validate()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            let stored = scene
                .component(component)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Camera component"))?;
            if !matches!(&stored.kind, SceneComponentKind::Camera { .. }) {
                return Err(error(Code::InvalidTarget, "target is not a Camera"));
            }
            if stored.kind == camera.clone().into_component() {
                return Ok(None);
            }
            (
                component_ref(target.scene, stored.entity, component),
                "scene.camera_set",
                BTreeMap::from([(
                    semantic_name("scene.camera"),
                    SemanticValue::Text(
                        serde_json::to_string(&camera)
                            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?,
                    ),
                )]),
            )
        }
        SceneEditRequest::SetMainCamera { camera } => {
            if scene.main_camera == camera {
                return Ok(None);
            }
            let mut candidate = scene.clone();
            candidate
                .set_main_camera(camera)
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            (
                scene_root_ref(target.scene),
                "scene.camera_main_set",
                BTreeMap::from([(
                    semantic_name("scene.main_camera"),
                    camera.map_or(SemanticValue::Null, |id| {
                        SemanticValue::Text(id.to_string())
                    }),
                )]),
            )
        }
        SceneEditRequest::SetSectionPlane { entity, plane } => {
            let stored = scene
                .entity(entity)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Scene entity"))?;
            if let Some(plane) = plane {
                plane
                    .validate()
                    .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
            }
            if stored.section_plane == plane {
                return Ok(None);
            }
            let value = plane
                .map(|plane| serde_json::to_string(&plane).map(SemanticValue::Text))
                .transpose()
                .map_err(|e| error(Code::InvalidRequest, e.to_string()))?
                .unwrap_or(SemanticValue::Null);
            (
                entity_ref(target.scene, entity),
                "scene.section_plane_set",
                BTreeMap::from([(semantic_name("scene.section_plane"), value)]),
            )
        }
        SceneEditRequest::SetEntityActive { entity, active } => {
            let stored = scene
                .entity(entity)
                .ok_or_else(|| error(Code::InvalidTarget, "missing Scene entity"))?;
            if stored.active == active {
                return Ok(None);
            }
            (
                entity_ref(target.scene, entity),
                "scene.entity_active_set",
                BTreeMap::from([(semantic_name("scene.active"), SemanticValue::Bool(active))]),
            )
        }
        SceneEditRequest::CreateEntity { parent, name } => (
            parent_reference(target.scene, &scene, parent)?,
            "scene.entity_create",
            BTreeMap::from([(semantic_name("scene.name"), SemanticValue::Text(name))]),
        ),
        SceneEditRequest::AddAnimator { entity, clips } => {
            require_entity(&scene, entity)?;
            let values = clips
                .into_iter()
                .map(|asset| SemanticValue::Text(asset.to_string()))
                .collect();
            (
                entity_ref(target.scene, entity),
                "scene.component_add",
                BTreeMap::from([
                    (
                        semantic_name("scene.component_kind"),
                        SemanticValue::Text("animator".into()),
                    ),
                    (semantic_name("scene.clips"), SemanticValue::List(values)),
                ]),
            )
        }
        SceneEditRequest::AddSkinnedMeshRenderer { entity, model } => {
            require_entity(&scene, entity)?;
            (
                entity_ref(target.scene, entity),
                "scene.component_add",
                BTreeMap::from([
                    (
                        semantic_name("scene.component_kind"),
                        SemanticValue::Text("skinned_mesh_renderer".into()),
                    ),
                    (
                        semantic_name("scene.model"),
                        SemanticValue::Text(model.to_string()),
                    ),
                ]),
            )
        }
        SceneEditRequest::DeleteEntity { entity } => {
            require_entity(&scene, entity)?;
            (
                entity_ref(target.scene, entity),
                "scene.entity_delete",
                BTreeMap::new(),
            )
        }
        SceneEditRequest::DeleteEntities { entities }
        | SceneEditRequest::CloneEntities { entities } => {
            let entities =
                crate::scene_selection_roots(&scene, &entities).map_err(adapter_error)?;
            (
                scene_root_ref(target.scene),
                if clone_entities {
                    "scene.entities_clone"
                } else {
                    "scene.entities_delete"
                },
                BTreeMap::from([(
                    semantic_name("scene.entities"),
                    SemanticValue::List(
                        entities
                            .into_iter()
                            .map(|id| {
                                SemanticValue::Reference(Box::new(entity_ref(target.scene, id)))
                            })
                            .collect(),
                    ),
                )]),
            )
        }
        SceneEditRequest::PasteFragment { payload, parent } => {
            let fragment =
                crate::fragment::decode_scene_fragment(&payload).map_err(adapter_error)?;
            if fragment.source_project != target.project {
                return Err(error(
                    Code::InvalidTarget,
                    "Scene fragments can only be pasted inside their source project",
                ));
            }
            if let Some(parent) = parent {
                require_entity(&scene, parent)?;
            }
            (
                parent.map_or_else(
                    || scene_root_ref(target.scene),
                    |id| entity_ref(target.scene, id),
                ),
                "scene.fragment_paste",
                BTreeMap::from([(
                    semantic_name("scene.fragment"),
                    SemanticValue::Text(payload),
                )]),
            )
        }
        SceneEditRequest::RenameEntity { .. } => unreachable!("scalar edit planned above"),
        SceneEditRequest::CloneEntity { entity } => {
            require_entity(&scene, entity)?;
            (
                entity_ref(target.scene, entity),
                "scene.entity_clone",
                BTreeMap::new(),
            )
        }
        SceneEditRequest::ReparentEntity {
            entity,
            parent,
            index,
        } => {
            require_entity(&scene, entity)?;
            let parent = match parent {
                Some(parent) => {
                    require_entity(&scene, parent)?;
                    Some(parent)
                }
                None => None,
            };
            let semantic_index = hierarchy_index(index)?;
            let mut candidate = scene.clone();
            candidate
                .reparent(entity, parent, index)
                .map_err(|failure| error(Code::InvalidRequest, failure.to_string()))?;
            if candidate == scene {
                return Ok(None);
            }
            (
                entity_ref(target.scene, entity),
                "scene.entity_reparent",
                BTreeMap::from([
                    (
                        semantic_name("scene.parent"),
                        parent.map_or(SemanticValue::Null, |parent| {
                            SemanticValue::Reference(Box::new(entity_ref(target.scene, parent)))
                        }),
                    ),
                    (semantic_name("scene.index"), semantic_index),
                ]),
            )
        }
        SceneEditRequest::ReorderEntity { entity, index } => {
            require_entity(&scene, entity)?;
            let semantic_index = hierarchy_index(index)?;
            let mut candidate = scene.clone();
            candidate
                .reorder(entity, index)
                .map_err(|failure| error(Code::InvalidRequest, failure.to_string()))?;
            if candidate == scene {
                return Ok(None);
            }
            (
                entity_ref(target.scene, entity),
                "scene.entity_reorder",
                BTreeMap::from([(semantic_name("scene.index"), semantic_index)]),
            )
        }
        SceneEditRequest::SetTranslationAxis { .. }
        | SceneEditRequest::SetTranslation { .. }
        | SceneEditRequest::SetTransform { .. } => unreachable!("scalar edit planned above"),
        SceneEditRequest::InstantiatePrefab {
            parent,
            prefab,
            name,
        } => {
            let reference = parent_reference(target.scene, &scene, parent)?;
            let definition = read_author_for_mode(
                mode,
                port,
                target,
                prefab,
                "cell.prefab",
                &context,
                &mut read_bytes,
            )
            .await?;
            let definition: PrefabDocument = PrefabProjectAdapter::new()
                .decode(&definition.document.bytes)
                .map_err(adapter_error)?;
            let clips = imported_animation_clips(
                mode,
                port,
                target,
                &definition,
                &context,
                &mut read_bytes,
            )
            .await?;
            let mut arguments = BTreeMap::from([
                (
                    semantic_name("scene.prefab"),
                    SemanticValue::Text(prefab.to_string()),
                ),
                (semantic_name("scene.name"), SemanticValue::Text(name)),
            ]);
            if !clips.is_empty() {
                arguments.insert(
                    semantic_name("scene.clips"),
                    SemanticValue::List(
                        clips
                            .into_iter()
                            .map(|clip| SemanticValue::Text(clip.to_string()))
                            .collect(),
                    ),
                );
            }
            (reference, "scene.prefab_instantiate", arguments)
        }
        SceneEditRequest::SetMaterialBinding {
            target: binding,
            value,
        } => {
            // A no-op is checked on an isolated image; target ownership and the current Scene contract remain required.
            let mut candidate = scene.clone();
            if !crate::material_editing::apply(&mut candidate, &binding, value)
                .map_err(adapter_error)?
            {
                return Ok(None);
            }
            (
                component_ref(target.scene, binding.entity(), binding.component()),
                "scene.material_binding_set",
                binding.arguments(value),
            )
        }
        SceneEditRequest::Save { message } => {
            if !author.document.dirty {
                return Ok(None);
            }
            return finish_scene_command(
                mode,
                port,
                target,
                ProjectCommand::CommitWorkingCopy {
                    asset: target.scene,
                    message,
                },
                label,
                &context,
                read_bytes,
            )
            .await
            .map(Some);
        }
    };
    let mut command = ProjectCommand::ApplySemanticAction {
        asset: target.scene,
        request: SemanticActionRequest {
            request_id: ids.generate::<SemanticRequestId>(),
            target: reference,
            operation: semantic_name(operation),
            arguments,
            expected_revision: Some(author.document.revision),
            dry_run: false,
        },
    };
    if is_prefab && let ProjectCommand::ApplySemanticAction { request, .. } = &mut command {
        crate::prefab::scene_request_to_prefab(request).map_err(adapter_error)?;
    }
    finish_scene_command(mode, port, target, command, label, &context, read_bytes)
        .await
        .map(Some)
}

/// Recover one newly created root, including a complete subtree, from an applied Scene Diff.
/// Multiple newly created roots never silently choose an arbitrary primary selection.
pub fn created_scene_entity(
    result: &ProjectCommandResult,
    scene: AssetId,
) -> Option<SceneEntityId> {
    let roots = created_scene_entities(result, scene);
    (roots.len() == 1).then(|| roots[0])
}

/// Added author entities whose parent was not added by this command are the pasted roots.
/// Complete identities and containment relationships are checked before changing view state.
pub fn created_scene_entities(result: &ProjectCommandResult, scene: AssetId) -> Vec<SceneEntityId> {
    if !matches!(
        result.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
    ) {
        return Vec::new();
    }
    created_scene_entities_from_changes(&result.diff.changes, scene)
}

/// Extract created roots from either Applied or Accepted changes. The caller
/// checks its receipt status; complete domain identities are validated here.
pub fn created_scene_entities_from_changes(
    changes: &[ProjectChange],
    scene: AssetId,
) -> Vec<SceneEntityId> {
    let nodes = changes
        .iter()
        .filter_map(|change| match change {
            ProjectChange::Semantic { asset, diff, .. } if *asset == scene => {
                Some(diff.changes.iter())
            }
            _ => None,
        })
        .flatten()
        .filter_map(|change| {
            let SemanticChange::NodeAdded { node } = change else {
                return None;
            };
            if !matches!(node.kind.as_str(), "scene.entity" | "prefab.entity") {
                return None;
            }
            let node = if node.kind.as_str() == "prefab.entity" {
                let mut node = node.clone();
                crate::prefab::normalize_prefab_entity_node(&mut node).ok()?;
                node
            } else {
                node.clone()
            };
            let SemanticIdentity::DocumentPath { document, path } = &node.reference.identity else {
                return None;
            };
            if *document != scene.into_raw() {
                return None;
            }
            let entity = path.as_str().strip_prefix("scene/entity/")?.parse().ok()?;
            (node.reference == entity_ref(scene, entity)).then_some((entity, node))
        })
        .collect::<BTreeMap<_, _>>();
    let mut roots = Vec::new();
    for (entity, node) in &nodes {
        let parents = node
            .relations
            .iter()
            .filter(|relation| {
                relation.kind.as_str() == "semantic.contained_by"
                    && relation.source == node.reference
            })
            .collect::<Vec<_>>();
        if parents.len() != 1 {
            return Vec::new();
        }
        let parent = &parents[0].target;
        if parent == &scene_root_ref(scene) {
            roots.push(*entity);
            continue;
        }
        let SemanticIdentity::DocumentPath { document, path } = &parent.identity else {
            return Vec::new();
        };
        let Some(parent_id) = path
            .as_str()
            .strip_prefix("scene/entity/")
            .and_then(|id| id.parse().ok())
        else {
            return Vec::new();
        };
        if *document != scene.into_raw() || parent != &entity_ref(scene, parent_id) {
            return Vec::new();
        }
        if !nodes.contains_key(&parent_id) {
            roots.push(*entity);
        }
    }
    roots
}

fn check_scene_baseline(
    port: &dyn ProjectSessionQueryPort,
    target: SceneEditTarget,
    mode: ScenePreparationMode,
) -> Result<(), Error> {
    check_target(port, target)?;
    if let ScenePreparationMode::Accepted(expected) = mode {
        match port.author_cursor()? {
            Some(current) if current == expected => {}
            Some(_) => {
                return Err(error(
                    Code::RevisionConflict,
                    "Scene Accepted Root changed while planning",
                ));
            }
            None => {
                return Err(error(
                    Code::Unsupported,
                    "provider cannot prove the Scene Accepted Root cursor",
                ));
            }
        }
    }
    Ok(())
}

async fn finish_scene_command(
    mode: ScenePreparationMode,
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    command: ProjectCommand,
    label: &str,
    context: &OperationContext,
    read_bytes: u64,
) -> Result<ScenePlan, Error> {
    check_context(context, read_bytes)?;
    check_scene_baseline(port, target, mode)?;
    match mode {
        ScenePreparationMode::Published => {
            prepare_command(port, target, command, label, context, read_bytes)
                .await
                .map(ScenePlan::Published)
        }
        ScenePreparationMode::Accepted(_) => {
            if !matches!(&command, ProjectCommand::ApplySemanticAction { .. }) {
                return Err(error(
                    Code::Unsupported,
                    "Scene session planner cannot return a publication or resource transaction",
                ));
            }
            Ok(ScenePlan::Accepted(command))
        }
    }
}

async fn prepare_command(
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    command: ProjectCommand,
    label: &str,
    context: &OperationContext,
    read_bytes: u64,
) -> Result<ProjectPreparedCommand, Error> {
    check_context(context, read_bytes)?;
    check_target(port, target)?;
    let prepared = port
        .prepare_command(command, label.to_owned(), target.expected_project_revision)
        .await?;
    check_context(context, read_bytes)?;
    Ok(prepared)
}

/// Recover only the exact animation family retained by the import baseline for this Prefab's
/// single Model. Names and paths are deliberately ignored. Edited clips cannot silently inherit
/// the baseline because current Animator references still float by AssetId.
async fn imported_animation_clips(
    mode: ScenePreparationMode,
    port: &dyn ProjectSessionQueryPort,
    target: SceneEditTarget,
    prefab: &PrefabDocument,
    context: &OperationContext,
    read_bytes: &mut u64,
) -> Result<Vec<AssetId>, Error> {
    if prefab
        .scene
        .components
        .values()
        .any(|component| matches!(component.kind, SceneComponentKind::Animator { .. }))
    {
        // New imports author their exact Animator inside the Prefab definition. The fallback
        // below exists only for v1 Prefabs and must not create a second driver.
        return Ok(Vec::new());
    }
    let models: BTreeSet<_> = prefab
        .scene
        .components
        .values()
        .filter_map(|component| match component.kind {
            SceneComponentKind::MeshRenderer { model, .. }
            | SceneComponentKind::SkinnedMeshRenderer { model, .. } => Some(model),
            _ => None,
        })
        .collect();
    if models.len() != 1 {
        // A general Prefab may be empty or contain several render resources. Without one exact
        // imported Model there is no safe animation association to infer.
        return Ok(Vec::new());
    }
    let model = *models.iter().next().unwrap();
    let catalog = port.current_catalog()?;
    if catalog.project_id != target.project {
        return Err(error(
            Code::InvalidTarget,
            "animation catalog belongs to another project",
        ));
    }
    let model_revision = catalog
        .assets
        .get(&model)
        .filter(|asset| asset.kind == db::AssetKind::Model)
        .and_then(|asset| asset.current_revision)
        .ok_or_else(|| error(Code::InvalidTarget, "Prefab Model has no current revision"))?;
    let records: BTreeSet<_> = catalog
        .dependencies
        .iter()
        .filter(|edge| edge.target == model && edge.pinned_revision == Some(model_revision))
        .filter_map(|edge| {
            catalog
                .assets
                .get(&edge.source)
                .is_some_and(|asset| asset.kind == db::AssetKind::Custom(IMPORT_RECORD_KIND.into()))
                .then_some(edge.source)
        })
        .collect();
    let record = match records.len() {
        0 => return Ok(Vec::new()),
        1 => *records.iter().next().unwrap(),
        _ => {
            return Err(error(
                Code::InvalidTarget,
                "Prefab Model has multiple exact import baselines",
            ));
        }
    };
    let author = read_author_for_mode(
        mode,
        port,
        target,
        record,
        "cell.import_record",
        context,
        read_bytes,
    )
    .await?;
    let record = ImportRecord::decode(&author.document.bytes).map_err(|failure| {
        error(
            Code::InvalidRequest,
            format!("invalid import baseline: {failure}"),
        )
    })?;
    let model_targets: Vec<_> = record
        .source_map
        .mappings
        .iter()
        .filter(|mapping| mapping.target.asset == model)
        .collect();
    if model_targets.is_empty()
        || model_targets
            .iter()
            .any(|mapping| mapping.target.baseline_revision != Some(model_revision))
    {
        return Err(error(
            Code::InvalidTarget,
            "import baseline does not exactly identify the Prefab Model revision",
        ));
    }
    let mut clips = BTreeSet::new();
    for mapping in &record.source_map.mappings {
        let Some(asset) = catalog.assets.get(&mapping.target.asset) else {
            continue;
        };
        if asset.kind != db::AssetKind::Animation {
            continue;
        }
        let baseline = mapping.target.baseline_revision.ok_or_else(|| {
            error(
                Code::InvalidTarget,
                "imported Animation baseline revision is absent",
            )
        })?;
        if asset.current_revision != Some(baseline) {
            return Err(error(
                Code::RevisionConflict,
                "imported Animation changed after the retained baseline",
            ));
        }
        if catalog
            .revisions
            .get(&baseline)
            .is_none_or(|revision| revision.asset_id != asset.id)
        {
            return Err(error(
                Code::InvalidTarget,
                "imported Animation baseline has the wrong owner",
            ));
        }
        clips.insert(asset.id);
    }
    Ok(clips.into_iter().collect())
}

async fn read_author_for_mode(
    mode: ScenePreparationMode,
    port: &dyn ProjectSessionQueryPort,
    target: SceneEditTarget,
    asset: AssetId,
    domain: &str,
    context: &OperationContext,
    read_bytes: &mut u64,
) -> Result<ProjectAuthorDocument, Error> {
    check_scene_baseline(port, target, mode)?;
    check_context(context, *read_bytes)?;
    let max_bytes = context.byte_budget.map_or(MAX_AUTHOR_BYTES, |budget| {
        MAX_AUTHOR_BYTES.min(budget.saturating_sub(*read_bytes))
    });
    let author = port
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: target.project,
                asset,
                expected_project_revision: target.expected_project_revision,
                max_bytes,
            },
            context.clone(),
        )
        .await?;
    check_scene_baseline(port, target, mode)?;
    if author.project != target.project || author.asset != asset || author.document.domain != domain
    {
        return Err(error(
            Code::InvalidTarget,
            "author identity or domain does not match the requested document",
        ));
    }
    if author.project_revision != target.expected_project_revision {
        return Err(error(
            Code::RevisionConflict,
            "author project revision changed",
        ));
    }
    let bytes = author.document.bytes.len() as u64;
    if bytes > max_bytes {
        return Err(error(
            Code::BudgetExceeded,
            "Scene edit author input exceeds its byte budget",
        ));
    }
    *read_bytes = read_bytes.checked_add(bytes).ok_or_else(|| {
        error(
            Code::BudgetExceeded,
            "Scene edit author byte count overflow",
        )
    })?;
    check_context(context, *read_bytes)?;
    Ok(author)
}

fn check_target(port: &dyn ProjectSessionQueryPort, target: SceneEditTarget) -> Result<(), Error> {
    if port.manifest().project_id != target.project {
        return Err(error(
            Code::InvalidTarget,
            "Scene edit belongs to another project",
        ));
    }
    let current = port.current_explorer_snapshot()?;
    if current.project_id != target.project {
        return Err(error(
            Code::InvalidTarget,
            "project snapshot identity changed",
        ));
    }
    if current.generation != target.expected_project_revision.value() {
        return Err(error(
            Code::RevisionConflict,
            "Scene edit project revision is stale",
        ));
    }
    Ok(())
}

fn parent_reference(
    asset: AssetId,
    scene: &SceneDocument,
    parent: Option<SceneEntityId>,
) -> Result<SemanticRef, Error> {
    match parent {
        Some(entity) => {
            require_entity(scene, entity)?;
            Ok(entity_ref(asset, entity))
        }
        None => Ok(scene_root_ref(asset)),
    }
}

fn require_entity(scene: &SceneDocument, entity: SceneEntityId) -> Result<(), Error> {
    if scene.entities.contains_key(&entity) {
        Ok(())
    } else {
        Err(error(Code::InvalidRequest, "Scene entity does not exist"))
    }
}

fn hierarchy_index(index: usize) -> Result<SemanticValue, Error> {
    i64::try_from(index)
        .map(SemanticValue::Integer)
        .map_err(|_| {
            error(
                Code::InvalidRequest,
                "Scene hierarchy index exceeds the semantic integer range",
            )
        })
}

fn transform_arguments(transform: SceneTransform) -> BTreeMap<SemanticName, SemanticValue> {
    [
        ("scene.translation_x", transform.translation[0]),
        ("scene.translation_y", transform.translation[1]),
        ("scene.translation_z", transform.translation[2]),
        ("scene.rotation_x", transform.rotation[0]),
        ("scene.rotation_y", transform.rotation[1]),
        ("scene.rotation_z", transform.rotation[2]),
        ("scene.rotation_w", transform.rotation[3]),
        ("scene.scale_x", transform.scale[0]),
        ("scene.scale_y", transform.scale[1]),
        ("scene.scale_z", transform.scale[2]),
    ]
    .into_iter()
    .map(|(key, value)| (semantic_name(key), SemanticValue::Number(value)))
    .collect()
}

fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name")
}

fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, OPERATION, message)
}

fn adapter_error(error: ProjectCommandError) -> Error {
    Error::from_command(OPERATION, error.code, error.message)
}

fn check_context(context: &OperationContext, bytes: u64) -> Result<(), Error> {
    context.check(bytes).map_err(|failure| match failure {
        StorageError::Cancelled => error(Code::Cancelled, failure.to_string()),
        _ => error(Code::BudgetExceeded, failure.to_string()),
    })
}
