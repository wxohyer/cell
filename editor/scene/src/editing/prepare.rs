//! 场景编辑命令异步准备与会话编辑编排实现。

use super::*;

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
pub(super) enum ScenePreparationMode {
    Published,
    Accepted(cell_project::ProjectEditCursor),
}
pub(super) enum ScenePlan {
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
            | SceneEditRequest::SetTransforms { .. }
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
        SceneEditRequest::SetEntitiesActive { entities, active } => {
            if entities.is_empty() || entities.len() > 8192 {
                return Err(error(
                    Code::InvalidRequest,
                    "entities list must be nonempty and at most 8192",
                ));
            }
            let mut seen = BTreeSet::new();
            let mut changed = Vec::new();
            for entity in entities {
                let stored = scene
                    .entity(entity)
                    .ok_or_else(|| error(Code::InvalidTarget, "missing Scene entity"))?;
                if seen.insert(entity) && stored.active != active {
                    changed.push(entity);
                }
            }
            if changed.is_empty() {
                return Ok(None);
            }
            if changed.len() == 1 {
                (
                    entity_ref(target.scene, changed[0]),
                    "scene.entity_active_set",
                    BTreeMap::from([(semantic_name("scene.active"), SemanticValue::Bool(active))]),
                )
            } else {
                (
                    scene_root_ref(target.scene),
                    "scene.entities_active_set",
                    BTreeMap::from([
                        (
                            semantic_name("scene.entities"),
                            SemanticValue::List(
                                changed
                                    .into_iter()
                                    .map(|id| {
                                        SemanticValue::Reference(Box::new(entity_ref(
                                            target.scene,
                                            id,
                                        )))
                                    })
                                    .collect(),
                            ),
                        ),
                        (semantic_name("scene.active"), SemanticValue::Bool(active)),
                    ]),
                )
            }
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
        SceneEditRequest::ReparentEntities {
            entities,
            parent,
            index,
        } => {
            let roots = crate::scene_selection_roots(&scene, &entities).map_err(adapter_error)?;
            let parent = match parent {
                Some(parent) => {
                    require_entity(&scene, parent)?;
                    Some(parent)
                }
                None => None,
            };
            let semantic_index = hierarchy_index(index)?;
            let mut candidate = scene.clone();
            crate::project_adapter::reparent_scene_entities(&mut candidate, &roots, parent, index)
                .map_err(adapter_error)?;
            if candidate == scene {
                return Ok(None);
            }
            (
                scene_root_ref(target.scene),
                "scene.entities_reparent",
                BTreeMap::from([
                    (
                        semantic_name("scene.entities"),
                        SemanticValue::List(
                            roots
                                .into_iter()
                                .map(|id| {
                                    SemanticValue::Reference(Box::new(entity_ref(target.scene, id)))
                                })
                                .collect(),
                        ),
                    ),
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
        | SceneEditRequest::SetTransform { .. }
        | SceneEditRequest::SetTransforms { .. } => unreachable!("scalar edit planned above"),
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

