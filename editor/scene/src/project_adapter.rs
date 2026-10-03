use std::collections::BTreeMap;

use cell_id::SystemIdGenerator;
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticIdentity, SemanticName, SemanticNode, SemanticOrigin,
    SemanticPath, SemanticProperty, SemanticRef, SemanticRelation, SemanticSnapshot, SemanticState,
    SemanticValue,
};
use db::{AssetId, AssetKind};

use cell_3d::document::{
    CameraProjection, LightKind, SceneComponent, SceneComponentId, SceneComponentKind,
    SceneDocument, SceneEntity, SceneEntityId, SceneTransform, SceneValue,
};

#[path = "asset_slots.rs"]
mod asset_slots;

#[derive(Default)]
pub struct SceneProjectAdapter {
    main_events: bool,
    event_outputs: bool,
    light_camera: bool,
    parametric: bool,
    runtime: bool,
    effects: bool,
    gaussian: bool,
    behavior: bool,
    public_interfaces: bool,
    reuse: bool,
}

impl SceneProjectAdapter {
    /// New Scene documents use the versioned author light/camera component format.
    /// Explicit Scene/Prefab v9 and project epoch16 authoring.
    pub fn parametric_authoring() -> Self {
        let mut adapter = Self::light_camera_authoring();
        adapter.parametric = true;
        adapter
    }

    pub fn light_camera_authoring() -> Self {
        let mut adapter = Self::event_output_authoring();
        adapter.light_camera = true;
        adapter
    }
    /// Opt in to the event data-output writer barrier; existing documents convert only by command.
    pub fn event_output_authoring() -> Self {
        let mut adapter = Self::main_event_authoring();
        adapter.event_outputs = true;
        adapter
    }

    /// Explicit epoch-12 creation and conversion support; legacy constructors remain compatible.
    pub fn main_event_authoring() -> Self {
        let mut adapter = Self::reuse_authoring();
        adapter.main_events = true;
        adapter
    }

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
        let behavior = scene
            .behavior
            .take()
            .map(|b| crate::attachment::remap_legacy(&b, destination, identities))
            .transpose()?;
        crate::package_remap::scene_exact_resources(&mut scene, identities)?;
        let bytes = self.encode(&scene)?;
        let bytes =
            self.duplicate_with_revisions(source, destination, &bytes, &identities.assets, None)?;
        let mut copied = self.decode(&bytes)?;
        copied.attachment = attachment;
        copied.behavior = behavior;
        self.encode(&copied)
    }

    pub(crate) fn duplicate_with_revisions(
        &self,
        _source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
        identities: Option<&BTreeMap<AssetId, cell_project::ImportAssetIdentity>>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut scene = self.decode(bytes)?;
        if let Some(attachment) = scene.attachment.take() {
            let map = cell_project::ProjectDocumentIdentityMap {
                assets: assets.clone(),
                ..Default::default()
            };
            scene.attachment = Some(crate::attachment::remap(
                &attachment,
                destination,
                &map,
                |resource| {
                    let mut reference = cell_3d::asset::AssetRef {
                        asset: resource.asset,
                        revision: resource.revision,
                    };
                    crate::package_remap::reference(&mut reference, assets, identities)?;
                    Ok(cell_3d::document::SceneBehaviorResource {
                        asset: reference.asset,
                        revision: reference.revision,
                        kind: resource.kind.clone(),
                    })
                },
            )?);
        }
        crate::material_bindings::remap(&mut scene, assets, identities)?;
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
                match &mut curve {
                    cell_3d::parametric::ParametricCurve::Bezier(v) => {
                        if let cell_3d::parametric::BezierShape::Free { points, .. } = &mut v.shape
                        {
                            for point in points {
                                point.id = remap[&point.id];
                            }
                        }
                    }
                    cell_3d::parametric::ParametricCurve::Nurbs(v) => {
                        if let cell_3d::parametric::NurbsShape::Free {
                            points,
                            control_sequence,
                            ..
                        } = &mut v.shape
                        {
                            for point in points {
                                point.id = remap[&point.id];
                            }
                            for id in control_sequence {
                                *id = remap[id];
                            }
                        }
                    }
                }
                component.kind = curve.into_component();
            }
            match &mut component.kind {
                SceneComponentKind::Effect(effect) => {
                    crate::effect_bindings::remap_resources(effect, assets, identities)?;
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
                SceneComponentKind::MeshRenderer {
                    model, materials, ..
                }
                | SceneComponentKind::SkinnedMeshRenderer {
                    model, materials, ..
                } => {
                    asset_id(model);
                    for id in materials {
                        asset_id(id);
                    }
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
                    overrides,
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
                    for item in overrides {
                        value(&mut item.value)?;
                    }
                }
                SceneComponentKind::Custom { properties, .. } => {
                    for item in properties.values_mut() {
                        value(item)?;
                    }
                }
                SceneComponentKind::Transform(_)
                | SceneComponentKind::Camera { .. }
                | SceneComponentKind::PunctualLight { .. }
                | SceneComponentKind::PointLight(_)
                | SceneComponentKind::DirectionalLight(_)
                | SceneComponentKind::SpotLight(_)
                | SceneComponentKind::AreaLight(_)
                | SceneComponentKind::Light { .. } => {}
                _ => {}
            }
            components.insert(component.id, component);
        }
        scene.components = components;
        scene.main_camera = scene.main_camera.map(component_id);
        if let Some(behavior) = &scene.behavior {
            let mapping = blueprint_definition::BehaviorIdentityMap::for_namespace(
                destination.into_raw(),
                &behavior.definition,
            )
            .map_err(adapter_error)?;
            let mut behavior = mapping.apply(behavior).map_err(adapter_error)?;
            for resource in behavior.slot.resources.values_mut() {
                let mut reference = cell_3d::asset::AssetRef {
                    asset: resource.asset,
                    revision: resource.revision,
                };
                crate::package_remap::reference(&mut reference, assets, identities)?;
                resource.asset = reference.asset;
                resource.revision = reference.revision;
            }
            for target in behavior.slot.targets.values_mut() {
                match target {
                    cell_3d::document::SceneBehaviorTarget::Entity { entity } => {
                        *entity = entity_id(*entity)
                    }
                    cell_3d::document::SceneBehaviorTarget::Component { entity, component } => {
                        *entity = entity_id(*entity);
                        *component = component_id(*component);
                    }
                }
            }
            scene.behavior = Some(behavior);
        }
        self.encode(&scene)
    }

    /// Opt into schema 6 author behavior; existing adapters retain their migration targets.
    /// Explicit Scene/Prefab 7 authoring. Older images retain their own codec until migration.
    pub fn reuse_authoring() -> Self {
        Self {
            reuse: true,
            ..Self::public_interface_authoring()
        }
    }
    pub fn public_interface_authoring() -> Self {
        Self {
            public_interfaces: true,
            ..Self::new_behavior()
        }
    }
    pub fn new_behavior() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: true,
            behavior: true,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }

    pub fn new() -> Self {
        Self {
            runtime: false,
            effects: false,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }
    pub fn new_effects() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }
    pub fn new_runtime() -> Self {
        Self {
            runtime: true,
            effects: false,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }
    pub fn new_gaussian() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: true,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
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

    pub(crate) fn edit_document_for_owner_with_source(
        &self,
        asset: AssetId,
        scene: &mut SceneDocument,
        revision: u64,
        request: &SemanticActionRequest,
        is_prefab: bool,
        resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
    ) -> Result<(), ProjectCommandError> {
        cell_project::validate_domain_request(&self.operation_schema()?, request)?;
        if request.operation.as_str().starts_with("behavior.")
            || request.operation.as_str().starts_with("blueprint.")
        {
            if !self.behavior
                || scene.schema_version < cell_3d::document::SCENE_BEHAVIOR_SCHEMA_VERSION
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "embedded behavior requires explicit Scene/Prefab schema 6 migration",
                ));
            }
            if scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION {
                let host = crate::behavior::SceneBehaviorHost {
                    asset: Some(asset),
                    scene,
                    is_prefab,
                };
                let result = blueprint_editor::attachment_authoring::apply_attachment_request_mode(
                    asset.into_raw(),
                    revision,
                    scene.attachment.as_ref(),
                    request,
                    resolved,
                    &host,
                    self.main_events,
                )?;
                scene.attachment = result.attachment;
                scene.validate().map_err(adapter_error)?;
                return crate::behavior::validate_host(Some(asset), scene, is_prefab);
            }
            let host = crate::behavior::SceneBehaviorHost {
                asset: Some(asset),
                scene,
                is_prefab,
            };
            let result = blueprint_editor::behavior::apply_behavior_request(
                asset.into_raw(),
                revision,
                scene.behavior.as_ref(),
                request,
                &host,
            )?;
            if result
                .behavior
                .as_ref()
                .is_some_and(|behavior| blueprint_editor::uses_reuse_features(&behavior.definition))
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "NeedsMigration: Scene/Prefab 7 is required for reuse author features",
                ));
            }
            scene.behavior = result.behavior;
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
        apply_request(scene, asset, request)?;
        scene.validate().map_err(adapter_error)?;
        crate::behavior::validate_host(Some(asset), scene, is_prefab)
    }

    #[cfg(test)]
    fn snapshot(
        &self,
        asset: AssetId,
        revision: u64,
        scene: &SceneDocument,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.snapshot_for_owner_with_source(asset, revision, scene, false, None)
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
        if scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION {
            snapshot.nodes[0].properties.insert(
                name("scene.attachment"),
                SemanticProperty {
                    value: author_value(&scene.attachment)?,
                    mutable: false,
                    sensitive: false,
                },
            );
        } else if scene.schema_version >= cell_3d::document::SCENE_BEHAVIOR_SCHEMA_VERSION {
            snapshot.nodes[0].properties.insert(
                name("scene.behavior"),
                SemanticProperty {
                    value: author_value(&scene.behavior)?,
                    mutable: false,
                    sensitive: false,
                },
            );
        }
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
            snapshot.nodes.push(node);
        }
        if scene.schema_version >= cell_3d::document::SCENE_BEHAVIOR_SCHEMA_VERSION {
            let host = crate::behavior::SceneBehaviorHost {
                asset: Some(asset),
                scene,
                is_prefab,
            };
            let mut behavior =
                if scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION {
                    blueprint_editor::attachment_authoring::shared_attachment_snapshot(
                        asset.into_raw(),
                        revision,
                        scene.attachment.as_ref(),
                        resolved,
                        &host,
                    )?
                } else {
                    blueprint_editor::behavior::shared_behavior_snapshot(
                        asset.into_raw(),
                        revision,
                        scene.behavior.as_ref(),
                        &host,
                    )?
                };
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
                    if action.operation.as_str() == "behavior.event_handler_ensure" {
                        if let Some(parameter) = action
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
                }
                owner.relations.push(SemanticRelation {
                    kind: name("semantic.contained_by"),
                    source: owner.reference.clone(),
                    target: scene_root_ref(asset),
                    label: None,
                });
            }
            if !self.behavior {
                for node in &mut behavior.nodes {
                    node.affordances.clear();
                }
            }
            snapshot.nodes.extend(behavior.nodes);
        }
        snapshot.canonicalize();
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
                            "scene.effect_instantiate" | "scene.effect_add" => {
                                scene.schema_version >= 4
                            }
                            "scene.gaussian_instantiate" => scene.schema_version >= 5,
                            "scene.effect_set" => {
                                scene.schema_version >= 4
                                    && node.kind.as_str() == "scene.component.effect"
                            }
                            "scene.parametric_mesh_create" | "scene.curve_create" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION
                            }
                            "scene.parametric_mesh_set" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION
                                    && node.kind.as_str().starts_with("scene.component.mesh.")
                            }
                            "scene.curve_closed_set" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION
                                    && node.kind.as_str().starts_with("scene.component.curve.")
                                    && node.properties.get(&name("scene.curve_mode")).is_some_and(
                                        |p| p.value == SemanticValue::Text("free".into()),
                                    )
                            }
                            "scene.curve_set" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION
                                    && node.kind.as_str().starts_with("scene.component.curve.")
                            }
                            "scene.curve_make_editable" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION
                                    && node.kind.as_str().starts_with("scene.component.curve.")
                                    && node.properties.get(&name("scene.curve_mode")).is_some_and(
                                        |p| p.value == SemanticValue::Text("circle".into()),
                                    )
                            }
                            "scene.light_create" => scene.schema_version >= 3,
                            "scene.area_light_create" | "scene.camera_create" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                            }
                            "scene.light_set" => {
                                scene.schema_version >= 3
                                    && matches!(
                                        node.kind.as_str(),
                                        "scene.component.punctual_light"
                                            | "scene.component.point_light"
                                            | "scene.component.directional_light"
                                            | "scene.component.spot_light"
                                    )
                            }
                            "scene.area_light_set" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                                    && node.kind.as_str() == "scene.component.area_light"
                            }
                            "scene.camera_set" => {
                                scene.schema_version
                                    >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                                    && node.kind.as_str() == "scene.component.camera"
                            }
                            "scene.camera_main_set" => {
                                !is_prefab
                                    && scene.schema_version
                                        >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                            }
                            "scene.light_convert_legacy" => {
                                scene.schema_version >= 3
                                    && node.kind.as_str() == "scene.component.light"
                            }
                            "scene.component_remove" => {
                                node.kind.as_str() != "scene.component.transform"
                            }
                            "scene.component_property_set" => {
                                matches!(
                                    node.kind.as_str(),
                                    "scene.component.animator"
                                        | "scene.component.camera"
                                        | "scene.component.light"
                                        | "scene.component.custom"
                                ) && !(scene.schema_version
                                    >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                                    && node.kind.as_str() == "scene.component.camera")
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
                                scene.schema_version >= 2
                                    && (node.kind.as_str().starts_with("scene.component.mesh.")
                                        || node.kind.as_str().starts_with("scene.component.curve.")
                                        || matches!(
                                            node.kind.as_str(),
                                            "scene.component.mesh_renderer"
                                                | "scene.component.prefab_instance"
                                        ))
                            }
                            _ => true,
                        }
                })
                .map(|op| op.action.clone())
                .collect();
            if let Ok(id) = target_component(&node.reference) {
                if let Some(component) = scene.component(id) {
                    asset_slots::decorate(&component.kind, node);
                }
            }
        }
        Ok(snapshot)
    }
}

impl ProjectDomainAdapter for SceneProjectAdapter {
    fn minimum_project_epoch(&self) -> u32 {
        if self.parametric {
            return 16;
        }
        if self.light_camera {
            return 15;
        }
        if self.event_outputs {
            return 13;
        }
        if self.main_events {
            return 12;
        }
        if self.reuse {
            11
        } else if self.public_interfaces {
            10
        } else if self.behavior {
            9
        } else if self.gaussian {
            7
        } else if self.effects {
            7
        } else if self.runtime {
            6
        } else {
            2
        }
    }

    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        let a = crate::material_bindings::validate(&scene, descriptors)?;
        let b = crate::effect_bindings::validate(asset, &scene, false, descriptors)?;
        let behavior = if let Some(behavior) = &scene.behavior {
            blueprint_editor::public_interface::validate_interface_imports(
                behavior,
                descriptors,
                |r| cell_project::ProjectDomainAssetReference {
                    asset: r.asset,
                    pinned_revision: r.revision,
                    expected_kind: Some(r.kind.clone()),
                },
            )?
        } else {
            cell_project::ProjectDomainRelationCheck::Complete
        };
        let attachment = crate::attachment::validate_resolved(asset, &scene, false, descriptors)?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            a, b, behavior, attachment,
        ]))
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        Ok(match scene.schema_version {
            1 => 2,
            2 => 5,
            3 => 6,
            4 => 7,
            5 => 7,
            6 => scene
                .behavior
                .as_ref()
                .map(|behavior| blueprint_editor::required_behavior_epoch(&behavior.definition))
                .unwrap_or(8),
            7 => scene
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .map(blueprint_editor::required_behavior_epoch)
                .unwrap_or(11)
                .max(11),
            cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION => 15,
            cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION => 16,
            _ => unreachable!("validated schema"),
        })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<cell_project::ProjectDomainMigration>, ProjectCommandError> {
        let before = self.decode(bytes)?;
        let Some(after) = (if self.parametric {
            before.migrate_parametric()
        } else if self.reuse {
            before.migrate_reuse(crate::behavior::migration_slot(asset, &before))
        } else if self.behavior {
            before.migrate_behavior()
        } else if self.gaussian {
            before.migrate_gaussian()
        } else if self.effects {
            before.migrate_effects()
        } else if self.runtime {
            before.migrate_runtime()
        } else {
            before.migrate_material_bindings()
        })
        .map_err(adapter_error)?
        else {
            return Ok(None);
        };
        Ok(Some(cell_project::ProjectDomainMigration {
            from_schema: before.schema_version,
            to_schema: after.schema_version,
            bytes: self.encode(&after)?,
            identity_map: crate::material_bindings::identity_map(&before),
        }))
    }
    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
        let attached = blueprint_editor::attachment_authoring::attachment_operation_schema();
        for operation in attached.operations {
            if let Some(existing) = schema
                .operations
                .iter_mut()
                .find(|entry| entry.action.operation == operation.action.operation)
            {
                existing.target_kinds.extend(operation.target_kinds);
            } else {
                schema.operations.push(operation);
            }
        }
        if !self.behavior {
            schema.operations.retain(|operation| {
                !operation.action.operation.as_str().starts_with("behavior.")
                    && !operation
                        .action
                        .operation
                        .as_str()
                        .starts_with("blueprint.")
            });
        }
        Ok(schema)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(crate::discovery::referenced_assets(&self.decode(bytes)?))
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let scene = &document;
        if scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION {
            let current = self.query_source_requirements(asset, bytes, descriptors)?;
            let requested =
                blueprint_editor::attachment_authoring::requested_attachment_source_requirements(
                    request,
                    descriptors,
                    &crate::behavior::SceneBehaviorHost {
                        asset: Some(asset),
                        scene,
                        is_prefab: false,
                    },
                    crate::behavior::project_reference,
                )?;
            Ok(blueprint_editor::public_interface::merge_relation_checks([
                current, requested,
            ]))
        } else {
            Ok(cell_project::ProjectDomainRelationCheck::Complete)
        }
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        if let Some(behavior) = &scene.behavior {
            return blueprint_editor::public_interface::validate_interface_imports(
                behavior,
                descriptors,
                crate::behavior::project_reference,
            );
        }
        crate::attachment::validate_resolved(asset, &scene, false, descriptors)
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        let source = crate::attachment::resolved_source(&scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let mut snapshot =
            self.query_snapshot_for_owner_with_source(asset, &scene, revision, false, resolved)?;
        crate::attachment::enrich_query(&mut snapshot, project, asset, &scene, source.as_ref());
        Ok(snapshot)
    }
    fn prepare_extraction(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        _descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        let mut scene = self.decode(input.current)?;
        let before = self.snapshot_for_owner_with_source(
            context.owner,
            context.expected_owner_revision,
            &scene,
            false,
            None,
        )?;
        let library = crate::attachment::extract(context, input.request, &mut scene, false)?;
        let after = self.snapshot_for_owner_with_source(
            context.owner,
            context
                .expected_owner_revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
            &scene,
            false,
            Some(
                blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
                    document: context.new_asset.into_raw(),
                    definition: &library.definition,
                },
            ),
        )?;
        crate::attachment::extraction_result(
            context,
            input,
            self.encode(&scene)?,
            &library,
            &before,
            &after,
        )
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_snapshot(asset, bytes, revision)?;
        if let Some(behavior) = self.decode(bytes)?.behavior {
            blueprint_editor::public_interface::enrich_public_interface_query(
                &mut snapshot,
                project.into_raw(),
                asset.into_raw(),
                &behavior.definition,
            );
        }
        Ok(snapshot)
    }
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        let mut snapshot = self.query_snapshot_for_owner(asset, &scene, revision, false)?;
        blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
        Ok(snapshot)
    }

    fn domain(&self) -> SemanticName {
        name("cell.scene")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Scene)
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let mut scene = SceneDocument::new("Scene");
        if self.reuse {
            scene = scene
                .migrate_reuse(crate::behavior::migration_slot(asset, &scene))
                .map_err(adapter_error)?
                .unwrap();
        } else if self.behavior {
            scene = scene.migrate_behavior().map_err(adapter_error)?.unwrap();
        }
        if self.light_camera {
            scene.schema_version = cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
        }
        if self.parametric {
            scene.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
        }
        self.encode(&scene)
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action_with_sources(asset, bytes, revision, request, &Default::default())
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut scene = self.decode(bytes)?;
        let source = crate::attachment::resolved_source(&scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let before =
            self.snapshot_for_owner_with_source(asset, revision, &scene, false, resolved)?;
        if request.operation.as_str() == "behavior.source_set"
            && scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION
        {
            let applied =
                blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                    asset.into_raw(),
                    revision,
                    scene.attachment.as_ref(),
                    request,
                    descriptors,
                    &crate::behavior::SceneBehaviorHost {
                        asset: Some(asset),
                        scene: &scene,
                        is_prefab: false,
                    },
                    crate::behavior::project_reference,
                )?;
            scene.attachment = applied.attachment;
        } else {
            self.edit_document_for_owner_with_source(
                asset, &mut scene, revision, request, false, resolved,
            )?;
        }
        let next_source = crate::attachment::resolved_source(&scene, descriptors)?;
        let after = self.snapshot_for_owner_with_source(
            asset,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
            &scene,
            false,
            crate::attachment::borrowed_source(next_source.as_ref()),
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&scene)?,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }

    fn duplicate_document(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_revisions(source, destination, bytes, assets, None)
    }

    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_identity_map(source, destination, bytes, identities)
    }

    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_identity_sources(source, destination, bytes, identities, Some(sources))
    }
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Scene package cannot include opaque blobs"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|r| !identities.assets.contains_key(&r.asset))
        {
            return Err(invalid("package missing referenced asset"));
        }
        self.duplicate_with_identity_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            Some(sources),
        )
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Scene packages do not contain opaque data blocks"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|reference| !identities.assets.contains_key(&reference.asset))
        {
            return Err(invalid("resource package is missing a referenced asset"));
        }
        self.duplicate_with_identity_map(source, context.identity.asset, bytes, identities)
    }

    fn prepare_package_document(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &BTreeMap<AssetId, cell_project::ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Scene packages do not contain opaque data blocks"));
        }
        let assets = identities
            .iter()
            .map(|(old, new)| (*old, new.asset))
            .collect();
        self.duplicate_with_revisions(
            source,
            context.identity.asset,
            bytes,
            &assets,
            Some(identities),
        )
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let scene = self.decode(bytes)?;
        crate::behavior::validate_host(None, &scene, false)
    }
}

fn apply_request(
    scene: &mut SceneDocument,
    asset: AssetId,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let mut ids = SystemIdGenerator;
    match request.operation.as_str() {
        "scene.effect_instantiate" => {
            if scene.schema_version < 4 {
                return Err(invalid(
                    "enable Scene v4 through explicit project migration first",
                ));
            }
            let parent = target_parent(&request.target)?;
            let effect = argument_asset(request, "scene.effect_asset")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Effect Instance");
            let anchor_values = match argument(request, "scene.effect_anchors")? {
                SemanticValue::List(values) if !values.is_empty() && values.len() <= 16 => values,
                _ => return Err(invalid("Effect requires between 1 and 16 anchors")),
            };
            let entity = scene
                .create_entity(&mut ids, parent, instance_name)
                .map_err(adapter_error)?;
            let transform = scene
                .entity(entity)
                .and_then(|entity| {
                    entity.components.iter().copied().find(|component| {
                        scene.component(*component).is_some_and(|component| {
                            matches!(component.kind, SceneComponentKind::Transform(_))
                        })
                    })
                })
                .ok_or_else(|| invalid("Effect entity Transform absent"))?;
            let mut anchors = BTreeMap::new();
            for value in anchor_values {
                let id =
                    cell_3d::asset::LocalId::new(text(value)?.to_owned()).map_err(adapter_error)?;
                if anchors
                    .insert(
                        id,
                        cell_3d::document::EffectAnchorBinding {
                            target: cell_3d::document::EffectTarget::Scene {
                                scene: asset,
                                entity,
                                component: transform,
                                instance_path: vec![],
                                model_node: None,
                            },
                            offset: SceneTransform::default(),
                        },
                    )
                    .is_some()
                {
                    return Err(invalid("Effect anchor IDs must be unique"));
                }
            }
            let binding = cell_3d::document::EffectComponent {
                effect: cell_3d::asset::AssetRef {
                    asset: effect,
                    revision: None,
                },
                enabled: true,
                seed_override: None,
                tint: [1.0; 4],
                intensity: 1.0,
                anchors,
                clock: cell_3d::document::EffectClockBinding::Scene {
                    group: cell_3d::asset::LocalId::new("scene")
                        .expect("static Effect clock group"),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            };
            binding.validate().map_err(adapter_error)?;
            scene
                .add_component(&mut ids, entity, SceneComponentKind::Effect(binding))
                .map_err(adapter_error)?;
        }
        "scene.gaussian_instantiate" => {
            if scene.schema_version < 5 {
                return Err(invalid(
                    "enable Scene v5 through explicit project migration first",
                ));
            }
            let parent = target_parent(&request.target)?;
            let source = argument_asset(request, "scene.gaussian")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Gaussian Instance");
            scene
                .instantiate_gaussian(&mut ids, parent, source, instance_name)
                .map_err(adapter_error)?;
        }
        "scene.effect_add" | "scene.effect_set" => {
            if scene.schema_version < 4 {
                return Err(invalid(
                    "enable Scene v4 through explicit project migration first",
                ));
            }
            let payload = argument_text(request, "scene.effect")?;
            if payload.len() > 65536 {
                return Err(invalid("effect binding exceeds 64 KiB"));
            }
            let effect: cell_3d::document::EffectComponent =
                serde_json::from_str(payload).map_err(adapter_error)?;
            effect.validate().map_err(adapter_error)?;
            if request.operation.as_str() == "scene.effect_add" {
                scene
                    .add_component(
                        &mut ids,
                        target_entity(&request.target)?,
                        SceneComponentKind::Effect(effect),
                    )
                    .map_err(adapter_error)?;
            } else {
                let component = scene
                    .component_mut(target_component(&request.target)?)
                    .ok_or_else(|| invalid("missing Effect component"))?;
                if !matches!(component.kind, SceneComponentKind::Effect(_)) {
                    return Err(invalid("target is not an Effect component"));
                }
                component.kind = SceneComponentKind::Effect(effect);
            }
        }

        "scene.parametric_mesh_create"
        | "scene.parametric_mesh_set"
        | "scene.curve_create"
        | "scene.curve_set"
        | "scene.curve_make_editable"
        | "scene.curve_closed_set" => {
            crate::parametric_editing::apply(scene, request, &mut ids)?;
        }
        "scene.light_create" => {
            if scene.schema_version < 3 {
                return Err(invalid(
                    "enable Scene v3 through project migration before creating lights",
                ));
            }
            let light = light_from_request(request)?;
            let initial_transform = initial_transform_from_request(request)?;
            let entity = scene
                .create_entity(
                    &mut ids,
                    target_parent(&request.target)?,
                    argument_text(request, "scene.name")?,
                )
                .map_err(adapter_error)?;
            if let Some(transform) = initial_transform {
                scene
                    .set_transform(entity, transform)
                    .map_err(adapter_error)?;
            }
            let kind = if scene.schema_version
                >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
            {
                match light {
                    cell_3d::light::PunctualLight::Directional {
                        color_linear,
                        illuminance_lux,
                    } => SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
                        color_linear,
                        illuminance_lux,
                    }),
                    cell_3d::light::PunctualLight::Point {
                        color_linear,
                        intensity_candela,
                        range_meters,
                    } => SceneComponentKind::PointLight(cell_3d::light::PointLight {
                        color_linear,
                        intensity_candela,
                        range_meters,
                    }),
                    cell_3d::light::PunctualLight::Spot {
                        color_linear,
                        intensity_candela,
                        range_meters,
                        inner_cone_angle_rad,
                        outer_cone_angle_rad,
                    } => SceneComponentKind::SpotLight(cell_3d::light::SpotLight {
                        color_linear,
                        intensity_candela,
                        range_meters,
                        inner_cone_angle_rad,
                        outer_cone_angle_rad,
                    }),
                }
            } else {
                if matches!(light, cell_3d::light::PunctualLight::Spot { .. }) {
                    return Err(invalid("Spot requires Scene v8"));
                }
                SceneComponentKind::PunctualLight { light }
            };
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
        }
        "scene.area_light_create" | "scene.camera_create" => {
            if scene.schema_version < cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION {
                return Err(invalid("AreaLight and Camera creation require Scene v8"));
            }
            let kind = if request.operation.as_str() == "scene.area_light_create" {
                SceneComponentKind::AreaLight(area_light_from_request(request)?)
            } else {
                camera_from_request(request)?.into_component()
            };
            let transform = initial_transform_from_request(request)?.unwrap_or_default();
            let entity = scene
                .create_entity(
                    &mut ids,
                    target_parent(&request.target)?,
                    argument_text(request, "scene.name")?,
                )
                .map_err(adapter_error)?;
            scene
                .set_transform(entity, transform)
                .map_err(adapter_error)?;
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
        }
        "scene.area_light_set" | "scene.camera_set" => {
            if scene.schema_version < cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION {
                return Err(invalid("typed light and Camera edits require Scene v8"));
            }
            let component = scene
                .component_mut(target_component(&request.target)?)
                .ok_or_else(|| invalid("missing author component"))?;
            let kind = if request.operation.as_str() == "scene.area_light_set" {
                if !matches!(component.kind, SceneComponentKind::AreaLight(_)) {
                    return Err(invalid("target is not an AreaLight"));
                }
                SceneComponentKind::AreaLight(area_light_from_request(request)?)
            } else {
                if !matches!(component.kind, SceneComponentKind::Camera { .. }) {
                    return Err(invalid("target is not a Camera"));
                }
                camera_from_request(request)?.into_component()
            };
            component.kind = kind;
        }
        "scene.camera_main_set" => {
            if scene.schema_version < cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION {
                return Err(invalid("main camera requires Scene v8"));
            }
            let camera = match request.arguments.get(&name("scene.main_camera")) {
                Some(SemanticValue::Null) => None,
                Some(SemanticValue::Text(value)) => Some(
                    value
                        .parse()
                        .map_err(|_| invalid("invalid Camera component ID"))?,
                ),
                _ => return Err(invalid("main camera must be a Camera component ID or null")),
            };
            scene.set_main_camera(camera).map_err(adapter_error)?;
        }
        "scene.light_set" | "scene.light_convert_legacy" => {
            if scene.schema_version < 3 {
                return Err(invalid("physical lights require Scene v3"));
            }
            let typed_schema =
                scene.schema_version >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
            let component = scene
                .component_mut(target_component(&request.target)?)
                .ok_or_else(|| invalid("missing light"))?;
            let new_light = light_from_request(request)?;
            let compatible = match (&component.kind, &new_light) {
                (SceneComponentKind::Light { .. }, _) => {
                    request.operation.as_str() == "scene.light_convert_legacy"
                }
                (SceneComponentKind::PunctualLight { .. }, _) => {
                    request.operation.as_str() == "scene.light_set"
                }
                (
                    SceneComponentKind::PointLight(_),
                    cell_3d::light::PunctualLight::Point { .. },
                )
                | (
                    SceneComponentKind::DirectionalLight(_),
                    cell_3d::light::PunctualLight::Directional { .. },
                )
                | (SceneComponentKind::SpotLight(_), cell_3d::light::PunctualLight::Spot { .. }) => {
                    request.operation.as_str() == "scene.light_set"
                }
                _ => false,
            };
            if !compatible {
                return Err(invalid("light action does not match the component type"));
            }
            component.kind = match new_light {
                cell_3d::light::PunctualLight::Directional {
                    color_linear,
                    illuminance_lux,
                } if typed_schema => {
                    SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
                        color_linear,
                        illuminance_lux,
                    })
                }
                cell_3d::light::PunctualLight::Point {
                    color_linear,
                    intensity_candela,
                    range_meters,
                } if typed_schema => SceneComponentKind::PointLight(cell_3d::light::PointLight {
                    color_linear,
                    intensity_candela,
                    range_meters,
                }),
                cell_3d::light::PunctualLight::Spot {
                    color_linear,
                    intensity_candela,
                    range_meters,
                    inner_cone_angle_rad,
                    outer_cone_angle_rad,
                } if typed_schema => SceneComponentKind::SpotLight(cell_3d::light::SpotLight {
                    color_linear,
                    intensity_candela,
                    range_meters,
                    inner_cone_angle_rad,
                    outer_cone_angle_rad,
                }),
                light => SceneComponentKind::PunctualLight { light },
            };
        }
        "scene.entity_create" => {
            let parent = target_parent(&request.target)?;
            let entity_name = argument_text(request, "scene.name")?;
            scene
                .create_entity(&mut ids, parent, entity_name)
                .map_err(adapter_error)?;
        }
        "scene.entity_delete" => {
            crate::fragment::delete_scene_entities(scene, &[target_entity(&request.target)?])?;
        }
        "scene.entities_delete" => {
            crate::fragment::delete_scene_entities(scene, &argument_entities(request)?)?;
        }
        "scene.entities_clone" => {
            crate::fragment::duplicate_scene_entities(
                scene,
                &argument_entities(request)?,
                &mut ids,
            )?;
        }
        "scene.fragment_paste" => {
            crate::fragment::paste_scene_fragment(
                scene,
                asset,
                argument_text(request, "scene.fragment")?,
                target_parent(&request.target)?,
                &mut ids,
            )?;
        }
        "scene.entity_rename" => {
            let entity = target_entity(&request.target)?;
            let name = argument_text(request, "scene.name")?.trim();
            if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                return Err(invalid("scene entity name is invalid"));
            }
            scene
                .entities
                .get_mut(&entity)
                .ok_or_else(|| invalid("scene entity does not exist"))?
                .name = name.into();
        }
        "scene.entity_active_set" => {
            let active = boolean(argument(request, "scene.active")?)?;
            scene
                .entities
                .get_mut(&target_entity(&request.target)?)
                .ok_or_else(|| invalid("Scene entity does not exist"))?
                .active = active;
        }
        "scene.entity_clone" => {
            crate::fragment::duplicate_scene_entities(
                scene,
                &[target_entity(&request.target)?],
                &mut ids,
            )?;
        }
        "scene.entity_reparent" => {
            let entity = target_entity(&request.target)?;
            let parent = match request.arguments.get(&name("scene.parent")) {
                Some(SemanticValue::Reference(reference)) => Some(target_entity(reference)?),
                Some(SemanticValue::Null) | None => None,
                _ => return Err(invalid("scene.parent must be an entity reference or null")),
            };
            let index = argument_integer(request, "scene.index")?.max(0) as usize;
            scene
                .reparent(entity, parent, index)
                .map_err(adapter_error)?;
        }
        "scene.entity_reorder" => {
            scene
                .reorder(
                    target_entity(&request.target)?,
                    argument_integer(request, "scene.index")?.max(0) as usize,
                )
                .map_err(adapter_error)?;
        }
        "scene.transform_set" => {
            let entity = target_entity(&request.target)?;
            let transform = SceneTransform {
                translation: [
                    argument_number(request, "scene.translation_x")?,
                    argument_number(request, "scene.translation_y")?,
                    argument_number(request, "scene.translation_z")?,
                ],
                rotation: [
                    argument_number(request, "scene.rotation_x")?,
                    argument_number(request, "scene.rotation_y")?,
                    argument_number(request, "scene.rotation_z")?,
                    argument_number(request, "scene.rotation_w")?,
                ],
                scale: [
                    argument_number(request, "scene.scale_x")?,
                    argument_number(request, "scene.scale_y")?,
                    argument_number(request, "scene.scale_z")?,
                ],
            };
            scene
                .set_transform(entity, transform)
                .map_err(adapter_error)?;
        }
        "scene.component_add" => {
            if scene.schema_version >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                && argument_text(request, "scene.component_kind")? == "light"
            {
                return Err(invalid("Scene v8 lights use scene.light_create"));
            }
            let entity = target_entity(&request.target)?;
            let kind = component_from_request(request)?;
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
        }
        "scene.component_remove" => {
            let component = target_component(&request.target)?;
            if !scene.remove_component(component) {
                return Err(invalid("Transform or missing component cannot be removed"));
            }
        }
        "scene.component_property_set" => {
            if scene.schema_version >= cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                && scene
                    .component(target_component(&request.target)?)
                    .is_some_and(|component| {
                        matches!(component.kind, SceneComponentKind::Camera { .. })
                    })
            {
                return Err(invalid("Scene v8 Camera optics require scene.camera_set"));
            }
            let component = target_component(&request.target)?;
            let property = argument_text(request, "scene.property_name")?;
            let value = argument(request, "scene.property_value")?;
            set_component_property(
                scene
                    .component_mut(component)
                    .ok_or_else(|| invalid("Scene component does not exist"))?,
                property,
                value,
            )?;
        }
        "scene.prefab_instantiate" => {
            let parent = target_parent(&request.target)?;
            let prefab = argument_asset(request, "scene.prefab")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Prefab Instance");
            let entity = scene
                .instantiate_prefab(&mut ids, parent, prefab, instance_name)
                .map_err(adapter_error)?;
            let clips = argument_assets(request, "scene.clips")?;
            if !clips.is_empty() {
                scene
                    .add_component(
                        &mut ids,
                        entity,
                        SceneComponentKind::Animator {
                            controller: None,
                            clips,
                            autoplay: true,
                            speed: 1.0,
                        },
                    )
                    .map_err(adapter_error)?;
            }
        }
        "scene.material_binding_set" => {
            crate::material_editing::apply_request(
                scene,
                target_component(&request.target)?,
                request,
            )?;
        }
        "scene.asset_reference_set" => {
            let component = target_component(&request.target)?;
            let slot = argument_text(request, "scene.asset_slot")?;
            let asset = argument_asset(request, "scene.asset")?;
            set_asset_reference(
                scene
                    .component_mut(component)
                    .ok_or_else(|| invalid("Scene component does not exist"))?,
                slot,
                asset,
            )?;
        }
        operation => return Err(invalid(format!("unsupported Scene operation {operation}"))),
    }
    Ok(())
}

fn component_from_request(
    request: &SemanticActionRequest,
) -> Result<SceneComponentKind, ProjectCommandError> {
    Ok(match argument_text(request, "scene.component_kind")? {
        "mesh_renderer" => SceneComponentKind::MeshRenderer {
            model: argument_asset(request, "scene.model")?,
            materials: argument_assets(request, "scene.materials")?,
            material_bindings: Vec::new(),
            cast_shadows: true,
            receive_shadows: true,
        },
        "skinned_mesh_renderer" => SceneComponentKind::SkinnedMeshRenderer {
            model: argument_asset(request, "scene.model")?,
            materials: argument_assets(request, "scene.materials")?,
            skin: None,
        },
        "animator" => SceneComponentKind::Animator {
            controller: request
                .arguments
                .get(&name("scene.controller"))
                .map(asset)
                .transpose()?,
            clips: argument_assets(request, "scene.clips")?,
            autoplay: true,
            speed: 1.0,
        },
        "camera" => SceneComponentKind::Camera {
            projection: CameraProjection::Perspective,
            field_of_view: 60.0,
            orthographic_height: cell_3d::document::default_orthographic_height(),
            near: 0.1,
            far: 1_000.0,
        },
        "light" => SceneComponentKind::Light {
            kind: LightKind::Directional,
            color: [1.0; 3],
            intensity: 1.0,
            range: 10.0,
        },
        custom if custom.starts_with("custom.") => SceneComponentKind::Custom {
            type_name: custom.to_owned(),
            properties: BTreeMap::new(),
        },
        value => return Err(invalid(format!("unknown Scene component kind {value}"))),
    })
}

fn light_from_request(
    request: &SemanticActionRequest,
) -> Result<cell_3d::light::PunctualLight, ProjectCommandError> {
    use cell_3d::light::PunctualLight;
    let color_linear = [
        argument_number(request, "scene.color_r")?,
        argument_number(request, "scene.color_g")?,
        argument_number(request, "scene.color_b")?,
    ];
    let intensity = argument_number(request, "scene.intensity")?;
    let range = request
        .arguments
        .get(&name("scene.range_meters"))
        .map(number)
        .transpose()?;
    let light = match argument_text(request, "scene.light_type")? {
        "directional" if range.is_none() => PunctualLight::Directional {
            color_linear,
            illuminance_lux: intensity,
        },
        "point" => PunctualLight::Point {
            color_linear,
            intensity_candela: intensity,
            range_meters: range,
        },
        "spot" => PunctualLight::Spot {
            color_linear,
            intensity_candela: intensity,
            range_meters: range,
            inner_cone_angle_rad: argument_number(request, "scene.inner_cone_angle_rad")?,
            outer_cone_angle_rad: argument_number(request, "scene.outer_cone_angle_rad")?,
        },
        _ => {
            return Err(invalid(
                "light type must be directional (without range), point or spot",
            ));
        }
    };
    light.validate().map_err(adapter_error)?;
    Ok(light)
}
pub(crate) fn light_arguments(
    light: &cell_3d::light::PunctualLight,
) -> BTreeMap<SemanticName, SemanticValue> {
    use cell_3d::light::PunctualLight;
    let [r, g, b] = light.color();
    let mut args = BTreeMap::from([
        (
            name("scene.light_type"),
            SemanticValue::Text(
                match light {
                    PunctualLight::Directional { .. } => "directional",
                    PunctualLight::Point { .. } => "point",
                    PunctualLight::Spot { .. } => "spot",
                }
                .into(),
            ),
        ),
        (name("scene.color_r"), SemanticValue::Number(r)),
        (name("scene.color_g"), SemanticValue::Number(g)),
        (name("scene.color_b"), SemanticValue::Number(b)),
        (
            name("scene.intensity"),
            SemanticValue::Number(light.intensity()),
        ),
    ]);
    if let PunctualLight::Point {
        range_meters: Some(range),
        ..
    }
    | PunctualLight::Spot {
        range_meters: Some(range),
        ..
    } = light
    {
        args.insert(name("scene.range_meters"), SemanticValue::Number(*range));
    }
    if let PunctualLight::Spot {
        inner_cone_angle_rad,
        outer_cone_angle_rad,
        ..
    } = light
    {
        args.insert(
            name("scene.inner_cone_angle_rad"),
            SemanticValue::Number(*inner_cone_angle_rad),
        );
        args.insert(
            name("scene.outer_cone_angle_rad"),
            SemanticValue::Number(*outer_cone_angle_rad),
        );
    }
    args
}

fn bounded_json_argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    let payload = argument_text(request, key)?;
    if payload.len() > 4096 {
        return Err(invalid(format!("{key} exceeds the 4 KiB parameter budget")));
    }
    Ok(payload)
}

fn area_light_from_request(
    request: &SemanticActionRequest,
) -> Result<cell_3d::light::AreaLight, ProjectCommandError> {
    let value = serde_json::from_str::<cell_3d::light::AreaLight>(bounded_json_argument(
        request,
        "scene.area_light",
    )?)
    .map_err(adapter_error)?;
    value.validate().map_err(adapter_error)?;
    Ok(value)
}

fn camera_from_request(
    request: &SemanticActionRequest,
) -> Result<cell_3d::document::SceneCamera, ProjectCommandError> {
    let value = serde_json::from_str::<cell_3d::document::SceneCamera>(bounded_json_argument(
        request,
        "scene.camera",
    )?)
    .map_err(adapter_error)?;
    value.validate().map_err(adapter_error)?;
    Ok(value)
}

pub(crate) fn initial_transform_from_request(
    request: &SemanticActionRequest,
) -> Result<Option<SceneTransform>, ProjectCommandError> {
    let Some(_) = request.arguments.get(&name("scene.initial_transform")) else {
        return Ok(None);
    };
    let value = serde_json::from_str::<SceneTransform>(bounded_json_argument(
        request,
        "scene.initial_transform",
    )?)
    .map_err(adapter_error)?;
    value.validate().map_err(adapter_error)?;
    Ok(Some(value))
}

fn set_component_property(
    component: &mut SceneComponent,
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    match &mut component.kind {
        SceneComponentKind::Animator {
            autoplay, speed, ..
        } => match property {
            "autoplay" => *autoplay = boolean(value)?,
            "speed" => *speed = number(value)?,
            _ => return Err(invalid(format!("unsupported Animator property {property}"))),
        },
        SceneComponentKind::Camera {
            field_of_view,
            near,
            far,
            ..
        } => match property {
            "field_of_view" => *field_of_view = number(value)?,
            "near" => *near = number(value)?,
            "far" => *far = number(value)?,
            _ => return Err(invalid(format!("unsupported Camera property {property}"))),
        },
        SceneComponentKind::Light {
            intensity, range, ..
        } => match property {
            "intensity" => *intensity = number(value)?,
            "range" => *range = number(value)?,
            _ => return Err(invalid(format!("unsupported Light property {property}"))),
        },
        SceneComponentKind::Custom { properties, .. } => {
            properties.insert(property.into(), scene_value(value)?);
        }
        _ => return Err(invalid("component properties use a typed Scene action")),
    }
    Ok(())
}

fn set_asset_reference(
    component: &mut SceneComponent,
    slot: &str,
    asset: AssetId,
) -> Result<(), ProjectCommandError> {
    asset_slots::set(component, slot, asset)
}

fn scene_root_node(asset: AssetId, scene: &SceneDocument) -> SemanticNode {
    SemanticNode {
        reference: scene_root_ref(asset),
        kind: name("scene.document"),
        label: scene.name.clone(),
        description: Some("Scene document root".into()),
        state: SemanticState {
            enabled: true,
            ..SemanticState::default()
        },
        properties: BTreeMap::from([
            property(
                "scene.schema_version",
                SemanticValue::Integer(scene.schema_version as i64),
            ),
            property(
                "scene.roots",
                SemanticValue::List(
                    scene
                        .roots
                        .iter()
                        .map(|id| SemanticValue::Reference(Box::new(entity_ref(asset, *id))))
                        .collect(),
                ),
            ),
            property(
                "scene.entity_count",
                SemanticValue::Integer(scene.entities.len() as i64),
            ),
            property(
                "scene.component_count",
                SemanticValue::Integer(scene.components.len() as i64),
            ),
            property(
                "scene.main_camera",
                scene.main_camera.map_or(SemanticValue::Null, |component| {
                    SemanticValue::Text(component.to_string())
                }),
            ),
        ]),
        relations: Vec::new(),
        affordances: Vec::new(),
        origin: scene_origin(asset, "scene/root"),
    }
}

// Keep the full persisted author record as typed values, including ordered lists
// and original map keys. This is not a JSON byte/string comparison.
fn author_value(value: &impl serde::Serialize) -> Result<SemanticValue, ProjectCommandError> {
    fn convert(value: serde_json::Value) -> SemanticValue {
        match value {
            serde_json::Value::Null => SemanticValue::Null,
            serde_json::Value::Bool(value) => SemanticValue::Bool(value),
            serde_json::Value::String(value) => SemanticValue::Text(value),
            serde_json::Value::Number(value) => match value.as_i64() {
                Some(value) => SemanticValue::Integer(value),
                None if value.is_u64() => SemanticValue::Object(BTreeMap::from([(
                    name("semantic.unsigned"),
                    SemanticValue::Text(value.to_string()),
                )])),
                None => SemanticValue::Number(value.as_f64().expect("JSON finite number")),
            },
            serde_json::Value::Array(values) => {
                SemanticValue::List(values.into_iter().map(convert).collect())
            }
            serde_json::Value::Object(values) => SemanticValue::List(
                values
                    .into_iter()
                    .map(|(key, value)| {
                        SemanticValue::List(vec![SemanticValue::Text(key), convert(value)])
                    })
                    .collect(),
            ),
        }
    }
    serde_json::to_value(value)
        .map(convert)
        .map_err(adapter_error)
}

fn entity_node(asset: AssetId, entity: &SceneEntity) -> SemanticNode {
    let reference = entity_ref(asset, entity.id);
    SemanticNode {
        reference: reference.clone(),
        kind: name("scene.entity"),
        label: entity.name.clone(),
        description: entity
            .prefab_source
            .as_ref()
            .map(|source| format!("Prefab {}", source.prefab)),
        state: SemanticState {
            enabled: entity.active,
            ..SemanticState::default()
        },
        properties: BTreeMap::from([
            property("scene.name", SemanticValue::Text(entity.name.clone())),
            property("scene.active", SemanticValue::Bool(entity.active)),
        ]),
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference,
            target: entity
                .parent
                .map_or_else(|| scene_root_ref(asset), |parent| entity_ref(asset, parent)),
            label: None,
        }],
        affordances: Vec::new(),
        origin: scene_origin(asset, &format!("scene/entity/{}", entity.id)),
    }
}

fn component_node(asset: AssetId, component: &SceneComponent) -> SemanticNode {
    let reference = component_ref(asset, component.entity, component.id);
    let (kind, mut properties) = component_properties(&component.kind);
    properties.insert(
        name("scene.component_id"),
        SemanticProperty {
            value: SemanticValue::Text(component.id.to_string()),
            mutable: false,
            sensitive: false,
        },
    );
    SemanticNode {
        reference: reference.clone(),
        kind,
        label: component_label(&component.kind).into(),
        description: None,
        state: SemanticState {
            enabled: true,
            ..SemanticState::default()
        },
        properties,
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference,
            target: entity_ref(asset, component.entity),
            label: None,
        }],
        affordances: Vec::new(),
        origin: scene_origin(
            asset,
            &format!(
                "scene/entity/{}/component/{}",
                component.entity, component.id
            ),
        ),
    }
}

fn component_properties(
    kind: &SceneComponentKind,
) -> (SemanticName, BTreeMap<SemanticName, SemanticProperty>) {
    if let Some(value) = crate::parametric_editing::properties(kind) {
        return value;
    }
    match kind {
        SceneComponentKind::PointLight(light) => (
            name("scene.component.point_light"),
            light_arguments(&cell_3d::light::PunctualLight::from(light))
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::DirectionalLight(light) => (
            name("scene.component.directional_light"),
            light_arguments(&cell_3d::light::PunctualLight::from(light))
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::SpotLight(light) => (
            name("scene.component.spot_light"),
            light_arguments(&cell_3d::light::PunctualLight::from(light))
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::AreaLight(light) => (
            name("scene.component.area_light"),
            BTreeMap::from([
                property(
                    "scene.area_light",
                    SemanticValue::Text(serde_json::to_string(light).expect("validated AreaLight")),
                ),
                property(
                    "scene.luminous_flux_lm",
                    SemanticValue::Number(light.luminous_flux_lm),
                ),
                property(
                    "scene.width_meters",
                    SemanticValue::Number(light.width_meters),
                ),
                property(
                    "scene.height_meters",
                    SemanticValue::Number(light.height_meters),
                ),
            ]),
        ),
        SceneComponentKind::PunctualLight { light } => (
            name("scene.component.punctual_light"),
            light_arguments(light)
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::Effect(effect) => (
            name("scene.component.effect"),
            BTreeMap::from([property(
                "scene.effect",
                SemanticValue::Text(serde_json::to_string(effect).expect("validated effect")),
            )]),
        ),
        SceneComponentKind::Transform(transform) => (
            name("scene.component.transform"),
            BTreeMap::from([
                property(
                    "scene.translation",
                    SemanticValue::List(
                        transform
                            .translation
                            .iter()
                            .copied()
                            .map(SemanticValue::Number)
                            .collect(),
                    ),
                ),
                property(
                    "scene.rotation",
                    SemanticValue::List(
                        transform
                            .rotation
                            .iter()
                            .copied()
                            .map(SemanticValue::Number)
                            .collect(),
                    ),
                ),
                property(
                    "scene.scale",
                    SemanticValue::List(
                        transform
                            .scale
                            .iter()
                            .copied()
                            .map(SemanticValue::Number)
                            .collect(),
                    ),
                ),
            ]),
        ),
        SceneComponentKind::MeshRenderer { model, .. } => (
            name("scene.component.mesh_renderer"),
            BTreeMap::from([property(
                "scene.model",
                SemanticValue::Text(model.to_string()),
            )]),
        ),
        SceneComponentKind::SkinnedMeshRenderer { model, .. } => (
            name("scene.component.skinned_mesh_renderer"),
            BTreeMap::from([property(
                "scene.model",
                SemanticValue::Text(model.to_string()),
            )]),
        ),
        SceneComponentKind::GaussianRenderer { source } => (
            name("scene.component.gaussian_renderer"),
            BTreeMap::from([property(
                "scene.gaussian",
                SemanticValue::Text(source.to_string()),
            )]),
        ),
        SceneComponentKind::Animator {
            autoplay, speed, ..
        } => (
            name("scene.component.animator"),
            BTreeMap::from([
                property("scene.autoplay", SemanticValue::Bool(*autoplay)),
                property("scene.speed", SemanticValue::Number(*speed)),
            ]),
        ),
        SceneComponentKind::Camera {
            projection,
            field_of_view,
            orthographic_height,
            near,
            far,
            ..
        } => (
            name("scene.component.camera"),
            BTreeMap::from([
                property(
                    "scene.camera_projection",
                    SemanticValue::Text(
                        match projection {
                            CameraProjection::Perspective => "perspective",
                            CameraProjection::Orthographic => "orthographic",
                        }
                        .into(),
                    ),
                ),
                property("scene.field_of_view", SemanticValue::Number(*field_of_view)),
                property(
                    "scene.orthographic_height",
                    SemanticValue::Number(*orthographic_height),
                ),
                property("scene.near", SemanticValue::Number(*near)),
                property("scene.far", SemanticValue::Number(*far)),
            ]),
        ),
        SceneComponentKind::Light {
            intensity, range, ..
        } => (
            name("scene.component.light"),
            BTreeMap::from([
                property("scene.intensity", SemanticValue::Number(*intensity)),
                property("scene.range", SemanticValue::Number(*range)),
            ]),
        ),
        SceneComponentKind::PrefabInstance { prefab, .. } => (
            name("scene.component.prefab_instance"),
            BTreeMap::from([property(
                "scene.prefab",
                SemanticValue::Text(prefab.to_string()),
            )]),
        ),
        SceneComponentKind::Custom {
            type_name,
            properties,
        } => (
            name("scene.component.custom"),
            BTreeMap::from([
                property("scene.custom_type", SemanticValue::Text(type_name.clone())),
                property(
                    "scene.custom_properties",
                    SemanticValue::List(
                        properties
                            .iter()
                            .map(|(key, value)| {
                                SemanticValue::List(vec![
                                    SemanticValue::Text(key.clone()),
                                    semantic_value(value),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
        _ => unreachable!("parametric component handled above"),
    }
}

pub(crate) fn target_parent(
    reference: &SemanticRef,
) -> Result<Option<SceneEntityId>, ProjectCommandError> {
    if reference_path(reference)? == "scene/root" {
        Ok(None)
    } else {
        target_entity(reference).map(Some)
    }
}

fn validate_reference(
    asset: AssetId,
    scene: &SceneDocument,
    reference: &SemanticRef,
) -> Result<(), ProjectCommandError> {
    let canonical = match reference.kind.as_str() {
        "scene.document" => scene_root_ref(asset),
        "scene.entity" => {
            let id = target_entity(reference)?;
            if !scene.entities.contains_key(&id) {
                return Err(invalid("Scene entity does not exist"));
            }
            entity_ref(asset, id)
        }
        "scene.component" => {
            let id = target_component(reference)?;
            let component = scene
                .components
                .get(&id)
                .ok_or_else(|| invalid("Scene component does not exist"))?;
            component_ref(asset, component.entity, id)
        }
        _ => return Err(invalid("invalid Scene reference kind")),
    };
    if *reference != canonical {
        return Err(invalid(
            "Scene reference document, kind or owner path does not match",
        ));
    }
    Ok(())
}

fn target_entity(reference: &SemanticRef) -> Result<SceneEntityId, ProjectCommandError> {
    reference_path(reference)?
        .strip_prefix("scene/entity/")
        .filter(|suffix| !suffix.contains('/'))
        .ok_or_else(|| invalid("target is not a Scene entity"))?
        .parse()
        .map_err(|_| invalid("invalid SceneEntityId"))
}

pub(crate) fn target_component(
    reference: &SemanticRef,
) -> Result<SceneComponentId, ProjectCommandError> {
    reference_path(reference)?
        .rsplit_once("/component/")
        .ok_or_else(|| invalid("target is not a Scene component"))?
        .1
        .parse()
        .map_err(|_| invalid("invalid SceneComponentId"))
}

fn reference_path(reference: &SemanticRef) -> Result<&str, ProjectCommandError> {
    match &reference.identity {
        SemanticIdentity::DocumentPath { path, .. } => Ok(path.as_str()),
        _ => Err(invalid("Scene target must use a document path")),
    }
}

pub fn scene_root_ref(asset: AssetId) -> SemanticRef {
    document_ref(asset, "scene.document", "scene/root")
}

pub fn entity_ref(asset: AssetId, entity: SceneEntityId) -> SemanticRef {
    document_ref(asset, "scene.entity", &format!("scene/entity/{entity}"))
}

pub fn component_ref(
    asset: AssetId,
    entity: SceneEntityId,
    component: SceneComponentId,
) -> SemanticRef {
    document_ref(
        asset,
        "scene.component",
        &format!("scene/entity/{entity}/component/{component}"),
    )
}

fn document_ref(asset: AssetId, kind: &str, path: &str) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(path).expect("built-in Scene semantic path is valid"),
    )
}

fn scene_origin(asset: AssetId, path: &str) -> Option<SemanticOrigin> {
    Some(SemanticOrigin {
        source_kind: name("scene.editor_document"),
        document: Some(asset.into_raw()),
        path: Some(path.into()),
        span: None,
    })
}

fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| invalid(format!("missing argument {key}")))
}

fn argument_entities(
    request: &SemanticActionRequest,
) -> Result<Vec<SceneEntityId>, ProjectCommandError> {
    let SemanticValue::List(values) = argument(request, "scene.entities")? else {
        return Err(invalid(
            "scene.entities must contain complete entity references",
        ));
    };
    if values.is_empty() || values.len() > crate::MAX_SCENE_FRAGMENT_ENTITIES {
        return Err(invalid(
            "Scene selection is empty or exceeds the entity budget",
        ));
    }
    values
        .iter()
        .map(|value| match value {
            SemanticValue::Reference(reference) => target_entity(reference),
            _ => Err(invalid(
                "scene.entities must contain complete entity references",
            )),
        })
        .collect()
}

pub(crate) fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    text(argument(request, key)?)
}

fn argument_number(request: &SemanticActionRequest, key: &str) -> Result<f64, ProjectCommandError> {
    number(argument(request, key)?)
}

fn argument_integer(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<i64, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Integer(value) => Ok(*value),
        _ => Err(invalid(format!("argument {key} must be an integer"))),
    }
}

fn argument_asset(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<AssetId, ProjectCommandError> {
    asset(argument(request, key)?)
}

fn argument_assets(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<Vec<AssetId>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None => Ok(Vec::new()),
        Some(SemanticValue::List(values)) => values.iter().map(asset).collect(),
        Some(_) => Err(invalid(format!("argument {key} must be an AssetId list"))),
    }
}

fn asset(value: &SemanticValue) -> Result<AssetId, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => value
            .parse()
            .map_err(|_| invalid(format!("invalid AssetId {value}"))),
        _ => Err(invalid("AssetId must be encoded as text")),
    }
}

fn text(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid("value must be text")),
    }
}

fn number(value: &SemanticValue) -> Result<f64, ProjectCommandError> {
    match value {
        SemanticValue::Number(value) => Ok(*value),
        SemanticValue::Integer(value) => Ok(*value as f64),
        _ => Err(invalid("value must be numeric")),
    }
}

fn boolean(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid("value must be boolean")),
    }
}

fn scene_value(value: &SemanticValue) -> Result<SceneValue, ProjectCommandError> {
    Ok(match value {
        SemanticValue::Null => SceneValue::Null,
        SemanticValue::Bool(value) => SceneValue::Bool(*value),
        SemanticValue::Integer(value) => SceneValue::Integer(*value),
        SemanticValue::Number(value) => SceneValue::Number(*value),
        SemanticValue::Text(value) => SceneValue::Text(value.clone()),
        SemanticValue::List(values) => {
            SceneValue::Vector(values.iter().map(number).collect::<Result<Vec<_>, _>>()?)
        }
        SemanticValue::Reference(reference) => SceneValue::Entity(target_entity(reference)?),
        SemanticValue::Object(_) => return Err(invalid("nested semantic objects are unsupported")),
    })
}

fn semantic_value(value: &SceneValue) -> SemanticValue {
    match value {
        SceneValue::Null => SemanticValue::Null,
        SceneValue::Bool(value) => SemanticValue::Bool(*value),
        SceneValue::Integer(value) => SemanticValue::Integer(*value),
        SceneValue::Number(value) => SemanticValue::Number(*value),
        SceneValue::Text(value) => SemanticValue::Text(value.clone()),
        SceneValue::Vector(values) => {
            SemanticValue::List(values.iter().copied().map(SemanticValue::Number).collect())
        }
        SceneValue::Asset(value) => SemanticValue::Text(value.to_string()),
        SceneValue::Entity(value) => SemanticValue::Text(value.to_string()),
    }
}

fn component_label(kind: &SceneComponentKind) -> &'static str {
    if let Some(label) = crate::parametric_editing::label(kind) {
        return label;
    }
    match kind {
        SceneComponentKind::Effect(_) => "Effect",
        SceneComponentKind::Transform(_) => "Transform",
        SceneComponentKind::MeshRenderer { .. } => "Mesh Renderer",
        SceneComponentKind::SkinnedMeshRenderer { .. } => "Skinned Mesh Renderer",
        SceneComponentKind::GaussianRenderer { .. } => "Gaussian Renderer",
        SceneComponentKind::Animator { .. } => "Animator",
        SceneComponentKind::Camera { .. } => "Camera",
        SceneComponentKind::PointLight(_) => "Point Light",
        SceneComponentKind::DirectionalLight(_) => "Sun Light",
        SceneComponentKind::SpotLight(_) => "Spot Light",
        SceneComponentKind::AreaLight(_) => "Area Light",
        SceneComponentKind::Light { .. } => "Legacy Light",
        SceneComponentKind::PunctualLight { .. } => "Physical Light",
        SceneComponentKind::PrefabInstance { .. } => "Prefab Instance",
        SceneComponentKind::Custom { .. } => "Custom",
        _ => unreachable!("parametric component handled above"),
    }
}

fn property(key: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    (
        name(key),
        SemanticProperty {
            value,
            mutable: true,
            sensitive: false,
        },
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name is valid")
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn author_json_reencodes_compact_without_semantic_or_identity_changes() {
        let mut ids = SequenceIdGenerator::new(90);
        let asset = ids.generate();
        let adapter = SceneProjectAdapter::new();
        let mut scene = SceneDocument::new("人类可读场景");
        let root = scene.create_entity(&mut ids, None, "根对象").unwrap();
        let child = scene.create_entity(&mut ids, Some(root), "子对象").unwrap();
        scene
            .add_component(
                &mut ids,
                child,
                SceneComponentKind::Custom {
                    type_name: "Example".into(),
                    properties: BTreeMap::from([
                        ("owner".into(), SceneValue::Entity(root)),
                        ("label".into(), SceneValue::Text("你好，世界".into())),
                    ]),
                },
            )
            .unwrap();
        let compact = serde_json::to_vec(&scene).unwrap();
        let decoded = adapter.decode(&compact).unwrap();
        let pretty = adapter.encode(&decoded).unwrap();
        let reopened = adapter.decode(&pretty).unwrap();
        assert_eq!(decoded, scene);
        assert_eq!(reopened, scene);
        assert_eq!(adapter.encode(&reopened).unwrap(), pretty);
        assert!(
            std::str::from_utf8(&pretty)
                .unwrap()
                .starts_with("{\n  \"schema_version\": 1,")
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&compact).unwrap(),
            serde_json::from_slice::<serde_json::Value>(&pretty).unwrap(),
        );
        let before = adapter.snapshot(asset, 0, &decoded).unwrap();
        let after = adapter.snapshot(asset, 0, &reopened).unwrap();
        assert!(
            cell_semantics::diff_complete_snapshots(&before, &after)
                .unwrap()
                .changes
                .is_empty()
        );

        let action = request(
            &mut ids,
            entity_ref(asset, child),
            "scene.entity_rename",
            vec![("scene.name", SemanticValue::Text("重命名子对象".into()))],
        );
        let applied = adapter.apply_action(asset, &compact, 0, &action).unwrap();
        let mut expected = scene;
        expected.entities.get_mut(&child).unwrap().name = "重命名子对象".into();
        assert_eq!(adapter.decode(&applied.bytes).unwrap(), expected);
        assert!(
            std::str::from_utf8(&applied.bytes)
                .unwrap()
                .starts_with("{\n  ")
        );
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
    }

    fn request(
        ids: &mut SequenceIdGenerator,
        target: SemanticRef,
        operation: &str,
        arguments: Vec<(&str, SemanticValue)>,
    ) -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: ids.generate(),
            target,
            operation: name(operation),
            arguments: arguments.into_iter().map(|(k, v)| (name(k), v)).collect(),
            expected_revision: Some(0),
            dry_run: false,
        }
    }
    #[test]
    fn targets_bind_document_and_full_component_owner_path() {
        let mut ids = SequenceIdGenerator::new(100);
        let asset = ids.generate();
        let foreign = ids.generate();
        let adapter = SceneProjectAdapter::new();
        let mut scene = SceneDocument::new("test");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        let b = scene.create_entity(&mut ids, None, "B").unwrap();
        let component = scene
            .add_component(
                &mut ids,
                a,
                SceneComponentKind::Custom {
                    type_name: "test".into(),
                    properties: BTreeMap::new(),
                },
            )
            .unwrap();
        let bytes = adapter.encode(&scene).unwrap();
        for target in [
            component_ref(foreign, a, component),
            component_ref(asset, b, component),
        ] {
            let action = request(
                &mut ids,
                target,
                "scene.component_property_set",
                vec![
                    ("scene.property", SemanticValue::Text("value".into())),
                    ("scene.value", SemanticValue::Integer(1)),
                ],
            );
            assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        }
        let mut action = request(
            &mut ids,
            entity_ref(asset, a),
            "scene.entity_reorder",
            vec![("scene.index", SemanticValue::Integer(1))],
        );
        action.target.kind = name("scene.component");
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    }

    #[test]
    fn effect_instantiate_creates_one_entity_with_transform_and_complete_binding() {
        let mut ids = SequenceIdGenerator::new(100);
        let scene_asset = ids.generate();
        let effect_asset: AssetId = ids.generate();
        let adapter = SceneProjectAdapter::new_effects();
        let scene = SceneDocument::new("test")
            .migrate_effects()
            .unwrap()
            .unwrap();
        let bytes = adapter.encode(&scene).unwrap();
        let action = request(
            &mut ids,
            scene_root_ref(scene_asset),
            "scene.effect_instantiate",
            vec![
                (
                    "scene.effect_asset",
                    SemanticValue::Text(effect_asset.to_string()),
                ),
                (
                    "scene.effect_anchors",
                    SemanticValue::List(vec![
                        SemanticValue::Text("root".into()),
                        SemanticValue::Text("exhaust".into()),
                    ]),
                ),
                ("scene.name", SemanticValue::Text("Engine FX".into())),
            ],
        );
        let applied = adapter
            .apply_action(scene_asset, &bytes, 0, &action)
            .unwrap();
        let scene = adapter.decode(&applied.bytes).unwrap();
        assert_eq!(scene.entities.len(), 1);
        let entity = scene.entities.values().next().unwrap();
        assert_eq!(entity.name, "Engine FX");
        let effect = entity
            .components
            .iter()
            .find_map(|id| match &scene.components[id].kind {
                SceneComponentKind::Effect(effect) => Some(effect),
                _ => None,
            })
            .unwrap();
        assert_eq!(effect.effect.asset, effect_asset);
        assert_eq!(effect.anchors.len(), 2);
        assert!(effect.anchors.values().all(|anchor| {
            matches!(
                anchor.target,
                cell_3d::document::EffectTarget::Scene { entity: owner, .. }
                    if owner == entity.id
            )
        }));
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
    }
    #[test]
    fn gaussian_instantiate_is_one_reversible_semantic_change_and_roundtrips() {
        let mut ids = SequenceIdGenerator::new(500);
        let scene_asset = ids.generate();
        let gaussian = ids.generate::<AssetId>();
        let adapter = SceneProjectAdapter::new_gaussian();
        let scene = SceneDocument::new("test")
            .migrate_gaussian()
            .unwrap()
            .unwrap();
        let bytes = adapter.encode(&scene).unwrap();
        let action = request(
            &mut ids,
            scene_root_ref(scene_asset),
            "scene.gaussian_instantiate",
            vec![
                ("scene.gaussian", SemanticValue::Text(gaussian.to_string())),
                ("scene.name", SemanticValue::Text("Campus Scan".into())),
            ],
        );
        let applied = adapter
            .apply_action(scene_asset, &bytes, 0, &action)
            .unwrap();
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
        let reopened = adapter.decode(&applied.bytes).unwrap();
        assert_eq!(reopened.entities.len(), 1);
        let entity = reopened.entities.values().next().unwrap();
        assert_eq!(entity.name, "Campus Scan");
        assert_eq!(entity.components.len(), 2);
        assert!(entity.components.iter().any(|id| matches!(
            reopened.components[id].kind,
            SceneComponentKind::GaussianRenderer { source } if source == gaussian
        )));
        assert_eq!(
            adapter.decode(&adapter.encode(&reopened).unwrap()).unwrap(),
            reopened
        );
        let references = adapter.referenced_assets(&applied.bytes).unwrap();
        assert!(references.iter().any(|reference| {
            reference.asset == gaussian
                && reference.expected_kind == Some(AssetKind::Custom("gaussian-splat".into()))
                && reference.pinned_revision.is_none()
        }));
    }
    #[test]
    fn gaussian_reference_remaps_during_scene_duplicate() {
        let mut ids = SequenceIdGenerator::new(800);
        let source_scene = ids.generate::<AssetId>();
        let destination_scene = ids.generate::<AssetId>();
        let old_gaussian = ids.generate::<AssetId>();
        let new_gaussian = ids.generate::<AssetId>();
        let adapter = SceneProjectAdapter::new_gaussian();
        let mut scene = SceneDocument::new("scan")
            .migrate_gaussian()
            .unwrap()
            .unwrap();
        scene
            .instantiate_gaussian(&mut ids, None, old_gaussian, "Scan")
            .unwrap();
        let copied = adapter
            .duplicate_with_revisions(
                source_scene,
                destination_scene,
                &adapter.encode(&scene).unwrap(),
                &BTreeMap::from([(old_gaussian, new_gaussian)]),
                None,
            )
            .unwrap();
        let copied = adapter.decode(&copied).unwrap();
        assert!(copied.components.values().any(|component| matches!(
            component.kind,
            SceneComponentKind::GaussianRenderer { source } if source == new_gaussian
        )));
    }
    #[test]
    fn legacy_prefab_placement_adds_imported_animator_in_the_same_transaction() {
        let mut ids = SequenceIdGenerator::new(900);
        let scene_asset = ids.generate::<AssetId>();
        let prefab = ids.generate::<AssetId>();
        let first = ids.generate::<AssetId>();
        let second = ids.generate::<AssetId>();
        let adapter = SceneProjectAdapter::new();
        let bytes = adapter
            .encode(&SceneDocument::new("legacy placement"))
            .unwrap();
        let action = request(
            &mut ids,
            scene_root_ref(scene_asset),
            "scene.prefab_instantiate",
            vec![
                ("scene.prefab", SemanticValue::Text(prefab.to_string())),
                ("scene.name", SemanticValue::Text("Engine".into())),
                (
                    "scene.clips",
                    SemanticValue::List(vec![
                        SemanticValue::Text(first.to_string()),
                        SemanticValue::Text(second.to_string()),
                    ]),
                ),
            ],
        );
        let applied = adapter
            .apply_action(scene_asset, &bytes, 0, &action)
            .unwrap();
        let placed = adapter.decode(&applied.bytes).unwrap();
        assert_eq!(placed.entities.len(), 1);
        let entity = placed.entities.values().next().unwrap();
        assert_eq!(entity.components.len(), 3);
        assert!(entity.components.iter().any(|id| matches!(
            &placed.components[id].kind,
            SceneComponentKind::Animator {
                controller: None,
                clips,
                autoplay: true,
                speed,
            } if clips == &vec![first, second] && *speed == 1.0
        )));
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
    }
    #[test]
    fn order_material_and_colliding_custom_names_are_observable() {
        let mut ids = SequenceIdGenerator::new(100);
        let asset = ids.generate();
        let adapter = SceneProjectAdapter::new();
        let mut scene = SceneDocument::new("test");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        scene.create_entity(&mut ids, None, "B").unwrap();
        let model = ids.generate();
        let old_material = ids.generate();
        let material: AssetId = ids.generate();
        let component = scene
            .add_component(
                &mut ids,
                a,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: vec![old_material],
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let bytes = adapter.encode(&scene).unwrap();
        let order = request(
            &mut ids,
            entity_ref(asset, a),
            "scene.entity_reorder",
            vec![("scene.index", SemanticValue::Integer(1))],
        );
        let material = request(
            &mut ids,
            component_ref(asset, a, component),
            "scene.asset_reference_set",
            vec![
                ("scene.asset_slot", SemanticValue::Text("material".into())),
                ("scene.asset", SemanticValue::Text(material.to_string())),
            ],
        );
        for action in [order, material] {
            let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
            assert_ne!(applied.bytes, bytes);
            assert!(!applied.diff.changes.is_empty());
            assert!(!applied.reverse_diff.changes.is_empty());
        }
        let custom = scene
            .add_component(
                &mut ids,
                a,
                SceneComponentKind::Custom {
                    type_name: "test".into(),
                    properties: BTreeMap::from([
                        ("x-y".into(), SceneValue::Integer(1)),
                        ("x_y".into(), SceneValue::Integer(2)),
                    ]),
                },
            )
            .unwrap();
        let before = adapter.snapshot(asset, 0, &scene).unwrap();
        if let SceneComponentKind::Custom { properties, .. } =
            &mut scene.components.get_mut(&custom).unwrap().kind
        {
            properties.insert("x-y".into(), SceneValue::Integer(3));
        }
        assert!(
            !cell_semantics::diff_complete_snapshots(
                &before,
                &adapter.snapshot(asset, 1, &scene).unwrap()
            )
            .unwrap()
            .changes
            .is_empty()
        );
    }
    #[test]
    fn inconsistent_parent_and_component_links_fail_without_mutation() {
        let mut ids = SequenceIdGenerator::new(100);
        let mut scene = SceneDocument::new("test");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        scene.entities.get_mut(&a).unwrap().parent = Some(ids.generate());
        let invalid = scene.clone();
        assert!(scene.validate().is_err());
        assert!(scene.reorder(a, 0).is_err());
        assert_eq!(scene, invalid);
        assert!(
            SceneProjectAdapter::new()
                .decode(&serde_json::to_vec(&scene).unwrap())
                .is_err()
        );
        scene.entities.get_mut(&a).unwrap().parent = None;
        let component = scene.entities[&a].components[0];
        scene
            .entities
            .get_mut(&a)
            .unwrap()
            .components
            .push(component);
        assert!(scene.validate().is_err());
        scene.entities.get_mut(&a).unwrap().components.pop();
        scene.components.get_mut(&component).unwrap().id = ids.generate();
        assert!(scene.validate().is_err());
    }
}
