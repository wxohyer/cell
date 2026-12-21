//! 场景项目适配器的文档复制、编解码、编辑事务与语义快照查询实现。

use super::*;

impl SceneProjectAdapter {
    pub(crate) fn duplicate_with_identity_map(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_identity_sources(source, destination, bytes, identities, None)
    }
    pub(crate) fn duplicate_with_identity_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: Option<&cell_project::ProjectDomainDescriptors>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut scene = self.decode(bytes)?;
        let resolved = sources
            .map(|sources| crate::attachment::resolved_source(&scene, sources))
            .transpose()?
            .flatten();
        let attachment = scene
            .attachment
            .take()
            .map(|a| {
                crate::attachment::remap_with_definition(
                    &a,
                    destination,
                    identities,
                    resolved.as_ref().map(|r| &r.definition),
                    |resource| {
                        let identity = identities.remap(cell_project::ImportAssetIdentity {
                            asset: resource.asset,
                            revision: resource.revision,
                        })?;
                        Ok(cell_3d::document::SceneBehaviorResource {
                            asset: identity.asset,
                            revision: identity.revision,
                            kind: resource.kind.clone(),
                        })
                    },
                )
            })
            .transpose()?;
        crate::package_remap::scene_exact_resources(&mut scene, identities)?;
        let bytes = self.encode(&scene)?;
        let bytes =
            self.duplicate_local_identities(source, destination, &bytes, &identities.assets)?;
        let mut copied = self.decode(&bytes)?;
        copied.attachment = attachment;
        self.encode(&copied)
    }

    pub(super) fn duplicate_local_identities(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut scene = self.decode(bytes)?;
        // Exact resource references and the attachment were processed once by the
        // current full-identity copier. This phase remaps local Entity/Component IDs.
        debug_assert!(scene.attachment.is_none());
        crate::material_bindings::remap_local_sources(&mut scene, assets);
        let namespace = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
        let entity_id =
            |id: SceneEntityId| namespace.derive::<SceneEntityId>(format!("entity/{id}"));
        let component_id =
            |id: SceneComponentId| namespace.derive::<SceneComponentId>(format!("component/{id}"));
        let instance_id = |id: cell_3d::document::PrefabInstanceId| {
            namespace.derive::<cell_3d::document::PrefabInstanceId>(format!("instance/{id}"))
        };
        let asset_id = |id: &mut AssetId| {
            if let Some(copied) = assets.get(id) {
                *id = *copied;
            }
        };
        let old_instances: BTreeMap<_, _> = scene
            .components
            .values()
            .filter_map(|c| match c.kind {
                SceneComponentKind::PrefabInstance {
                    instance, prefab, ..
                } => Some((instance, prefab)),
                _ => None,
            })
            .collect();
        let old_entities: std::collections::BTreeSet<_> = scene.entities.keys().copied().collect();
        let value = |value: &mut SceneValue| -> Result<(), ProjectCommandError> {
            match value {
                SceneValue::Entity(id) => {
                    if !old_entities.contains(id) {
                        return Err(invalid("Scene copy contains a dangling entity reference"));
                    }
                    *id = entity_id(*id);
                }
                SceneValue::Asset(id) => asset_id(id),
                _ => {}
            }
            Ok(())
        };
        for id in &mut scene.roots {
            *id = entity_id(*id);
        }
        scene.entities = scene
            .entities
            .into_values()
            .map(|mut entity| {
                entity.id = entity_id(entity.id);
                entity.parent = entity.parent.map(entity_id);
                for id in &mut entity.children {
                    *id = entity_id(*id);
                }
                for id in &mut entity.components {
                    *id = component_id(*id);
                }
                if let Some(source) = &mut entity.prefab_source {
                    asset_id(&mut source.prefab);
                    source.instance = instance_id(source.instance);
                }
                (entity.id, entity)
            })
            .collect();
        let mut components = BTreeMap::new();
        for mut component in scene.components.into_values() {
            component.id = component_id(component.id);
            component.entity = entity_id(component.entity);
            if let Some(mut curve) =
                cell_3d::parametric::ParametricCurve::from_component(&component.kind)
            {
                let point_generator = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
                // A deterministic destination namespace remaps every independent point and closure alias.
                let remap: std::collections::BTreeMap<_, _> = curve
                    .point_ids()
                    .into_iter()
                    .map(|id| {
                        (
                            id,
                            point_generator.derive::<cell_3d::parametric::CurvePointId>(format!(
                                "curvepoint/{id}"
                            )),
                        )
                    })
                    .collect();
                curve.remap_point_ids_with(&remap);
                component.kind = curve.into_component();
            }
            match &mut component.kind {
                SceneComponentKind::Effect(effect) => {
                    effect.visit_targets_mut(|target| match target {
                        cell_3d::document::EffectTarget::Scene {
                            scene,
                            entity,
                            component,
                            instance_path,
                            ..
                        } => {
                            if *scene == _source {
                                *scene = destination;
                            } else {
                                asset_id(scene);
                            }
                            if instance_path.is_empty() {
                                *entity = entity_id(*entity);
                                *component = component_id(*component);
                            }
                            if let Some(prefab) = instance_path
                                .first()
                                .and_then(|i| old_instances.get(i))
                                .and_then(|p| assets.get(p))
                            {
                                let definition_ids =
                                    cell_id::NamespacedIdGenerator::new(*prefab.as_raw());
                                *entity = definition_ids.derive(format!("entity/{entity}"));
                                *component =
                                    definition_ids.derive(format!("component/{component}"));
                            }
                            for instance in instance_path {
                                *instance = instance_id(*instance);
                            }
                        }
                        cell_3d::document::EffectTarget::PrefabLocal {
                            entity, component, ..
                        } => {
                            *entity = entity_id(*entity);
                            *component = component_id(*component);
                        }
                    });
                }
                SceneComponentKind::MeshRenderer { model, .. }
                | SceneComponentKind::SkinnedMeshRenderer { model, .. } => {
                    asset_id(model);
                }
                SceneComponentKind::Animator {
                    controller, clips, ..
                } => {
                    if let Some(id) = controller {
                        asset_id(id);
                    }
                    for id in clips {
                        asset_id(id);
                    }
                }
                SceneComponentKind::GaussianRenderer { source } => asset_id(source),
                SceneComponentKind::PrefabInstance {
                    prefab,
                    instance,
                    local_to_entity,
                    ..
                } => {
                    asset_id(prefab);
                    *instance = instance_id(*instance);
                    for id in local_to_entity.values_mut() {
                        if !old_entities.contains(id) {
                            return Err(invalid("Scene copy contains a dangling prefab entity"));
                        }
                        *id = entity_id(*id);
                    }
                }
                SceneComponentKind::Custom { properties, .. } => {
                    for item in properties.values_mut() {
                        value(item)?;
                    }
                }
                SceneComponentKind::Transform(_)
                | SceneComponentKind::UiSurface(_)
                | SceneComponentKind::AudioSource(_)
                | SceneComponentKind::AudioListener(_)
                | SceneComponentKind::PlaneMesh(_)
                | SceneComponentKind::CubeMesh(_)
                | SceneComponentKind::CircleMesh(_)
                | SceneComponentKind::UvSphereMesh(_)
                | SceneComponentKind::CylinderMesh(_)
                | SceneComponentKind::ConeMesh(_)
                | SceneComponentKind::TorusMesh(_)
                | SceneComponentKind::GridMesh(_)
                | SceneComponentKind::Curve(_)
                | SceneComponentKind::Camera { .. }
                | SceneComponentKind::OrbitCameraController(_)
                | SceneComponentKind::PlanarMoveCameraController(_)
                | SceneComponentKind::FlyCameraController(_)
                | SceneComponentKind::PointLight(_)
                | SceneComponentKind::DirectionalLight(_)
                | SceneComponentKind::SpotLight(_)
                | SceneComponentKind::AreaLight(_) => {}
            }
            components.insert(component.id, component);
        }
        scene.components = components;
        scene.main_camera = scene.main_camera.map(component_id);
        scene.main_audio_listener = scene.main_audio_listener.map(component_id);
        self.encode(&scene)
    }

    /// Current baseline author adapter.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn encode(&self, scene: &SceneDocument) -> Result<Vec<u8>, ProjectCommandError> {
        scene.validate().map_err(adapter_error)?;
        serde_json::to_vec_pretty(scene).map_err(adapter_error)
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<SceneDocument, ProjectCommandError> {
        let scene: SceneDocument = serde_json::from_slice(bytes).map_err(adapter_error)?;
        scene.validate().map_err(adapter_error)?;
        Ok(scene)
    }

    pub(crate) fn edit_document_for_owner_with_sources(
        &self,
        asset: AssetId,
        scene: &mut SceneDocument,
        revision: u64,
        request: &SemanticActionRequest,
        is_prefab: bool,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<(), ProjectCommandError> {
        cell_project::validate_domain_request(&self.operation_schema()?, request)?;
        if request.operation.as_str().starts_with("behavior.")
            || request.operation.as_str().starts_with("blueprint.")
        {
            let host = crate::behavior::SceneBehaviorHost {
                asset: Some(asset),
                scene,
                is_prefab,
            };
            let result =
                blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                    asset.into_raw(),
                    revision,
                    scene.attachment.as_ref(),
                    request,
                    descriptors,
                    &host,
                    crate::behavior::project_reference,
                )?;
            scene.attachment = result.attachment;
            scene.validate().map_err(adapter_error)?;
            return crate::behavior::validate_host(Some(asset), scene, is_prefab);
        }
        if request
            .expected_revision
            .is_some_and(|value| value != revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected Scene revision {:?}, current revision {revision}",
                    request.expected_revision
                ),
            ));
        }
        if request.dry_run {
            return Err(invalid(
                "semantic dry-run must use ProjectCommandRequest.dry_run",
            ));
        }
        validate_reference(asset, scene, &request.target)?;
        let mut values: Vec<_> = request.arguments.values().collect();
        while let Some(value) = values.pop() {
            match value {
                SemanticValue::Reference(reference) => validate_reference(asset, scene, reference)?,
                SemanticValue::List(items) => values.extend(items),
                SemanticValue::Object(items) => values.extend(items.values()),
                _ => {}
            }
        }
        apply_request(scene, asset, revision, request, is_prefab)?;
        scene.validate().map_err(adapter_error)?;
        crate::effect_bindings::validate_local(asset, scene, is_prefab)?;
        crate::behavior::validate_host(Some(asset), scene, is_prefab)
    }


    pub(crate) fn snapshot_for_owner_with_source(
        &self,
        asset: AssetId,
        revision: u64,
        scene: &SceneDocument,
        is_prefab: bool,
        resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = SemanticSnapshot::new(name("cell.scene"), revision);
        snapshot.nodes.push(scene_root_node(asset, scene));

        snapshot.nodes[0].properties.insert(
            name("scene.attachment"),
            SemanticProperty {
                value: author_value(&scene.attachment)?,
                mutable: false,
                sensitive: false,
            },
        );
        for entity in scene.entities.values() {
            let mut node = entity_node(asset, entity);
            node.properties.insert(
                name("scene.record"),
                SemanticProperty {
                    value: author_value(entity)?,
                    mutable: false,
                    sensitive: false,
                },
            );
            snapshot.nodes.push(node);
        }
        for component in scene.components.values() {
            let mut node = component_node(asset, component);
            node.properties.insert(
                name("scene.record"),
                SemanticProperty {
                    value: author_value(component)?,
                    mutable: false,
                    sensitive: false,
                },
            );
            // 普通浮点作者值保留符号位；typed Number 的 PartialEq 无法描述 +0/-0 的持久区别。
            // 精确记录仅限这个组件，不建立第二份可写文档或忽略实际字段差异。
            node.properties.insert(
                name("scene.author_record"),
                SemanticProperty {
                    value: SemanticValue::Text(
                        serde_json::to_string(component).map_err(adapter_error)?,
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
            snapshot.nodes.push(node);
        }

        let host = crate::behavior::SceneBehaviorHost {
            asset: Some(asset),
            scene,
            is_prefab,
        };
        let mut behavior = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            revision,
            scene.attachment.as_ref(),
            resolved,
            &host,
        )?;
        if let Some(owner) = behavior
            .nodes
            .iter_mut()
            .find(|node| node.reference.kind.as_str() == "behavior.owner")
        {
            owner.properties.insert(
                name("behavior.host_events"),
                SemanticProperty {
                    value: host.event_catalog(),
                    mutable: false,
                    sensitive: false,
                },
            );
            owner.properties.insert(
                name("behavior.local_target_events"),
                SemanticProperty {
                    value: SemanticValue::List(Vec::new()),
                    mutable: false,
                    sensitive: false,
                },
            );
            for action in &mut owner.affordances {
                if action.operation.as_str() == "behavior.event_handler_ensure"
                    && let Some(parameter) = action
                        .parameters
                        .iter_mut()
                        .find(|parameter| parameter.name.as_str() == "behavior.host_event")
                {
                    parameter.schema.allowed = host
                        .owner_events()
                        .iter()
                        .map(|value| SemanticValue::Text((*value).into()))
                        .collect();
                }
            }
            owner.relations.push(SemanticRelation {
                kind: name("semantic.contained_by"),
                source: owner.reference.clone(),
                target: scene_root_ref(asset),
                label: None,
            });
        }

        snapshot.nodes.extend(behavior.nodes);

        snapshot.canonicalize();
        Ok(snapshot)
    }

    /// 局部语义差分：当 `before_scene.attachment == after_scene.attachment` 时，
    /// 仅为发生变化的根壳、实体与组件（含 `forced_*` 以保留 `-0.0`/`+0.0` 符号位精度）
    /// 构建最小语义快照并求双向差分，避免全文档遍历与序列化。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn diff_changed_host_rows(
        &self,
        asset: AssetId,
        before_revision: u64,
        after_revision: u64,
        before_scene: &SceneDocument,
        after_scene: &SceneDocument,
        forced_entities: &std::collections::BTreeSet<SceneEntityId>,
        forced_components: &std::collections::BTreeSet<SceneComponentId>,
    ) -> Result<(cell_semantics::SemanticDiff, cell_semantics::SemanticDiff), ProjectCommandError>
    {
        let mut before_partial = SemanticSnapshot::new(name("cell.scene"), before_revision);
        let mut after_partial = SemanticSnapshot::new(name("cell.scene"), after_revision);

        if before_scene.name != after_scene.name
            || before_scene.roots != after_scene.roots
            || before_scene.main_camera != after_scene.main_camera
            || before_scene.main_audio_listener != after_scene.main_audio_listener
        {
            before_partial
                .nodes
                .push(scene_root_node(asset, before_scene));
            after_partial
                .nodes
                .push(scene_root_node(asset, after_scene));
        }

        let build_entity_node = |entity: &SceneEntity| -> Result<SemanticNode, ProjectCommandError> {
            let mut node = entity_node(asset, entity);
            node.properties.insert(
                name("scene.record"),
                SemanticProperty {
                    value: author_value(entity)?,
                    mutable: false,
                    sensitive: false,
                },
            );
            Ok(node)
        };

        for (id, before_entity) in &before_scene.entities {
            match after_scene.entities.get(id) {
                Some(after_entity) => {
                    if before_entity != after_entity || forced_entities.contains(id) {
                        before_partial
                            .nodes
                            .push(build_entity_node(before_entity)?);
                        after_partial.nodes.push(build_entity_node(after_entity)?);
                    }
                }
                None => {
                    before_partial
                        .nodes
                        .push(build_entity_node(before_entity)?);
                }
            }
        }
        for (id, after_entity) in &after_scene.entities {
            if !before_scene.entities.contains_key(id) {
                after_partial.nodes.push(build_entity_node(after_entity)?);
            }
        }

        let build_component_node =
            |component: &SceneComponent| -> Result<SemanticNode, ProjectCommandError> {
                let mut node = component_node(asset, component);
                node.properties.insert(
                    name("scene.record"),
                    SemanticProperty {
                        value: author_value(component)?,
                        mutable: false,
                        sensitive: false,
                    },
                );
                node.properties.insert(
                    name("scene.author_record"),
                    SemanticProperty {
                        value: SemanticValue::Text(
                            serde_json::to_string(component).map_err(adapter_error)?,
                        ),
                        mutable: false,
                        sensitive: false,
                    },
                );
                Ok(node)
            };

        for (id, before_component) in &before_scene.components {
            match after_scene.components.get(id) {
                Some(after_component) => {
                    if before_component != after_component || forced_components.contains(id) {
                        before_partial
                            .nodes
                            .push(build_component_node(before_component)?);
                        after_partial
                            .nodes
                            .push(build_component_node(after_component)?);
                    }
                }
                None => {
                    before_partial
                        .nodes
                        .push(build_component_node(before_component)?);
                }
            }
        }
        for (id, after_component) in &after_scene.components {
            if !before_scene.components.contains_key(id) {
                after_partial
                    .nodes
                    .push(build_component_node(after_component)?);
            }
        }

        before_partial.canonicalize();
        after_partial.canonicalize();
        let diff = cell_semantics::diff_complete_snapshots(&before_partial, &after_partial)
            .map_err(adapter_error)?;
        let reverse_diff = cell_semantics::diff_complete_snapshots(&after_partial, &before_partial)
            .map_err(adapter_error)?;
        Ok((diff, reverse_diff))
    }

    /// Pure capability projection from a validated current author document. The host supplies the
    /// exact authorized asset/revision; this projection neither establishes permissions nor writes.
    pub fn current_authoring_snapshot(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        scene: &SceneDocument,
        revision: u64,
        is_prefab: bool,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        scene.validate_metadata().map_err(adapter_error)?;
        let mut snapshot = self.query_snapshot_for_owner(asset, scene, revision, is_prefab)?;
        crate::attachment::enrich_query(&mut snapshot, project, asset, scene, None);
        Ok(snapshot)
    }

    pub(crate) fn query_snapshot_for_owner(
        &self,
        asset: AssetId,
        scene: &SceneDocument,
        revision: u64,
        is_prefab: bool,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.query_snapshot_for_owner_with_source(asset, scene, revision, is_prefab, None)
    }
    pub(crate) fn query_snapshot_for_owner_with_source(
        &self,
        asset: AssetId,
        scene: &SceneDocument,
        revision: u64,
        is_prefab: bool,
        resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot =
            self.snapshot_for_owner_with_source(asset, revision, scene, is_prefab, resolved)?;
        let schema = crate::discovery::schema();
        for node in &mut snapshot.nodes {
            if !node.reference.kind.as_str().starts_with("scene.") {
                continue;
            }
            node.affordances = schema
                .operations
                .iter()
                .filter(|op| {
                    op.target_kinds.contains(&node.reference.kind)
                        && match op.action.operation.as_str() {
                            "scene.effect_instantiate" | "scene.effect_add" => true,
                            "scene.gaussian_instantiate" => true,
                            "scene.effect_set" => node.kind.as_str() == "scene.component.effect",
                            "scene.parametric_mesh_create" | "scene.curve_create" => true,
                            "scene.parametric_mesh_set" => {
                                node.kind.as_str().starts_with("scene.component.mesh.")
                            }
                            "scene.curve_set" | "scene.curve_edit" => {
                                node.kind.as_str().starts_with("scene.component.curve.")
                            }
                            "scene.light_create" => true,
                            "scene.area_light_create" | "scene.camera_create" | "scene.controlled_camera_create" => true,
                            "scene.light_set" => {
                                matches!(
                                    node.kind.as_str(),
                                    "scene.component.punctual_light"
                                        | "scene.component.point_light"
                                        | "scene.component.directional_light"
                                        | "scene.component.spot_light"
                                )
                            }
                            "scene.area_light_set" => {
                                node.kind.as_str() == "scene.component.area_light"
                            }
                            "scene.camera_set" => node.kind.as_str() == "scene.component.camera",
                            "scene.camera_main_set" => !is_prefab,
                            "scene.audio_listener_main_set" => !is_prefab,
                            "scene.audio_source_create" | "scene.audio_source_add" | "scene.ui_surface_add" => true,
                            "scene.ui_surface_set" => node.kind.as_str() == "scene.component.ui_surface",
                            "scene.audio_source_set" => node.kind.as_str() == "scene.component.audio_source",
                            "scene.audio_listener_set" => node.kind.as_str() == "scene.component.audio_listener",
                            "scene.audio_listener_add" => target_entity(&node.reference).ok().and_then(|id| scene.entities.get(&id))
                                .is_some_and(|entity| !entity.components.iter().any(|id| matches!(scene.components[id].kind, SceneComponentKind::AudioListener(_)))),

                            "scene.camera_add" => {
                                target_entity(&node.reference).ok().and_then(|id| scene.entities.get(&id)).is_some_and(|entity| !entity.components.iter().any(|id| matches!(scene.components[id].kind, SceneComponentKind::Camera {..})))
                            }
                            "scene.camera_controller_add" => {
                                target_entity(&node.reference).ok().and_then(|id| scene.entities.get(&id)).is_some_and(|entity| { let kinds = entity.components.iter().map(|id| &scene.components[id].kind).collect::<Vec<_>>(); kinds.iter().any(|kind| matches!(kind, SceneComponentKind::Camera{..})) && !kinds.iter().any(|kind| cell_3d::camera_controller::CameraControllerConfig::from_component(kind).is_some()) })
                            }
                            "scene.camera_controller_set" | "scene.camera_controller_replace" | "scene.camera_controller_remove" => {
                                target_component(&node.reference).ok().and_then(|id| scene.component(id)).is_some_and(|c| cell_3d::camera_controller::CameraControllerConfig::from_component(&c.kind).is_some())
                            }
                            "scene.component_remove" => {
                                node.kind.as_str() != "scene.component.transform"
                            }
                            "scene.component_property_set" => {
                                matches!(
                                    node.kind.as_str(),
                                    "scene.component.animator" | "scene.component.custom"
                                )
                            }
                            "scene.asset_reference_set" => {
                                node.kind.as_str().starts_with("scene.component.mesh.")
                                    || node.kind.as_str().starts_with("scene.component.curve.")
                                    || matches!(
                                        node.kind.as_str(),
                                        "scene.component.mesh_renderer"
                                            | "scene.component.skinned_mesh_renderer"
                                            | "scene.component.animator"
                                            | "scene.component.gaussian_renderer"
                                    )
                            }
                            "scene.material_binding_set" => {
                                node.kind.as_str().starts_with("scene.component.mesh.")
                                    || node.kind.as_str().starts_with("scene.component.curve.")
                                    || matches!(
                                        node.kind.as_str(),
                                        "scene.component.mesh_renderer"
                                            | "scene.component.prefab_instance"
                                    )
                            }
                            _ => true,
                        }
                })
                .map(|op| op.action.clone())
                .collect();
            if let Ok(id) = target_component(&node.reference)
                && let Some(component) = scene.component(id)
            {
                asset_slots::decorate(&component.kind, node);
            }
        }
        Ok(snapshot)
    }
}
