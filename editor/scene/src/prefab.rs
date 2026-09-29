//! Project and semantic adapter for single-root Prefab definitions.
use crate::SceneProjectAdapter;
use cell_3d::document::{PrefabDocument, PrefabDocumentError, PrefabImportDraft};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectDomainSchema,
    ProjectErrorCode,
};
use cell_semantics::*;
use db::{AssetId, AssetKind};
use std::collections::BTreeMap;

/// Canonical author references retain the entity portion of component identity.
pub fn prefab_entity_ref(asset: AssetId, entity: cell_3d::document::SceneEntityId) -> SemanticRef {
    let mut reference = crate::entity_ref(asset, entity);
    translate_ref(&mut reference, "scene", "prefab").expect("canonical Scene entity reference");
    reference
}
pub fn prefab_component_ref(
    asset: AssetId,
    entity: cell_3d::document::SceneEntityId,
    component: cell_3d::document::SceneComponentId,
) -> SemanticRef {
    let mut reference = crate::component_ref(asset, entity, component);
    translate_ref(&mut reference, "scene", "prefab").expect("canonical Scene component reference");
    reference
}

#[derive(Default)]
pub struct PrefabProjectAdapter {
    runtime: bool,
    effects: bool,
    gaussian: bool,
    behavior: bool,
    public_interfaces: bool,
}
impl PrefabProjectAdapter {
    /// Opt into schema 6 author behavior; existing adapters retain their migration targets.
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
        }
    }

    pub fn new() -> Self {
        Self {
            runtime: false,
            effects: false,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
        }
    }
    pub fn new_effects() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
        }
    }
    pub fn new_runtime() -> Self {
        Self {
            runtime: true,
            effects: false,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
        }
    }
    pub fn new_gaussian() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: true,
            behavior: false,
            public_interfaces: false,
        }
    }
    pub fn encode(&self, prefab: &PrefabDocument) -> Result<Vec<u8>, ProjectCommandError> {
        prefab.validate().map_err(prefab_error)?;
        serde_json::to_vec(prefab).map_err(invalid)
    }
    pub fn decode(&self, bytes: &[u8]) -> Result<PrefabDocument, ProjectCommandError> {
        let prefab: PrefabDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        prefab.validate().map_err(prefab_error)?;
        Ok(prefab)
    }
    fn snapshot(
        &self,
        asset: AssetId,
        prefab: &PrefabDocument,
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let adapter = if self.behavior {
            SceneProjectAdapter::new_behavior()
        } else {
            SceneProjectAdapter::new()
        };
        let mut snapshot =
            adapter.query_snapshot_for_owner(asset, &prefab.scene, revision, true)?;
        snapshot.domain = "cell.prefab".parse().unwrap();
        for node in &mut snapshot.nodes {
            let is_root_entity = node.reference == crate::entity_ref(asset, prefab.root);
            let is_document = node.reference.kind.as_str() == "scene.document";
            translate_ref(&mut node.reference, "scene", "prefab")?;
            node.kind = translate_name(&node.kind, "scene", "prefab");
            node.properties = std::mem::take(&mut node.properties)
                .into_iter()
                .map(|(name, mut property)| {
                    translate_value(&mut property.value, "scene", "prefab")?;
                    Ok((translate_name(&name, "scene", "prefab"), property))
                })
                .collect::<Result<_, ProjectCommandError>>()?;
            for relation in &mut node.relations {
                translate_ref(&mut relation.source, "scene", "prefab")?;
                translate_ref(&mut relation.target, "scene", "prefab")?;
            }
            node.affordances.retain(|action| {
                action.operation.as_str() != "scene.prefab_instantiate"
                    && !(is_document
                        && matches!(
                            action.operation.as_str(),
                            "scene.entity_create"
                                | "scene.light_create"
                                | "scene.entities_delete"
                                | "scene.entities_clone"
                                | "scene.fragment_paste"
                        ))
                    && !(is_root_entity
                        && matches!(
                            action.operation.as_str(),
                            "scene.entity_delete"
                                | "scene.entity_clone"
                                | "scene.entity_reparent"
                                | "scene.entity_reorder"
                        ))
            });
            for action in &mut node.affordances {
                translate_action(action, "scene", "prefab");
            }
            if let Some(origin) = &mut node.origin {
                origin.source_kind = translate_name(&origin.source_kind, "scene", "prefab");
                if let Some(path) = &mut origin.path {
                    *path = path.replacen("scene/", "prefab/", 1);
                }
            }
            if is_document {
                node.description = Some("Single-root Prefab Definition".into());
            }
        }
        snapshot.canonicalize();
        Ok(snapshot)
    }
}
impl ProjectDomainAdapter for PrefabProjectAdapter {
    fn minimum_project_epoch(&self) -> u32 {
        if self.public_interfaces {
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
        let scene = self.decode(bytes)?.scene;
        let a = crate::material_bindings::validate(&scene, descriptors)?;
        let b = crate::effect_bindings::validate(asset, &scene, true, descriptors)?;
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
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            a, b, behavior,
        ]))
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        let prefab = self.decode(bytes)?;
        let scene = &prefab.scene;
        Ok(match prefab.schema_version {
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
            _ => unreachable!("validated schema"),
        })
    }
    fn migrate_document(
        &self,
        _asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<cell_project::ProjectDomainMigration>, ProjectCommandError> {
        let before = self.decode(bytes)?;
        let Some(after) = (if self.behavior {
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
        .map_err(prefab_error)?
        else {
            return Ok(None);
        };
        Ok(Some(cell_project::ProjectDomainMigration {
            from_schema: before.schema_version,
            to_schema: after.schema_version,
            bytes: self.encode(&after)?,
            identity_map: crate::material_bindings::identity_map(&before.scene),
        }))
    }
    fn domain(&self) -> SemanticName {
        "cell.prefab".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Prefab
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if *context.kind != AssetKind::Prefab || !context.blobs.is_empty() {
            return Err(invalid("Prefab candidate kind or blob manifest"));
        }
        let draft = PrefabImportDraft::decode(bytes).map_err(invalid)?;
        let bindings = context
            .bindings
            .iter()
            .map(|(slot, identity)| {
                (
                    slot.clone(),
                    cell_3d::asset::AssetRef {
                        asset: identity.asset,
                        revision: identity.revision,
                    },
                )
            })
            .collect();
        let prefab = draft
            .resolve(context.identity.asset, &bindings)
            .map_err(invalid)?;
        self.encode(&prefab)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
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
        schema.domain = self.domain();
        schema
            .operations
            .retain(|op| op.action.operation.as_str() != "scene.prefab_instantiate");
        for op in &mut schema.operations {
            op.target_kinds = op
                .target_kinds
                .iter()
                .filter(|kind| kind.as_str() != "scene.document")
                .map(|kind| translate_name(kind, "scene", "prefab"))
                .collect();
            translate_action(&mut op.action, "scene", "prefab");
        }
        Ok(schema)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.query_snapshot(asset, bytes, revision)?;
        if let Some(behavior) = self.decode(bytes)?.scene.behavior {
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
        let mut snapshot = self.snapshot(asset, &self.decode(bytes)?, revision)?;
        blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
        Ok(snapshot)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(crate::discovery::referenced_assets(
            &self.decode(bytes)?.scene,
        ))
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = PrefabDocument::new(asset, "Prefab");
        if self.behavior {
            prefab = prefab.migrate_behavior().map_err(prefab_error)?.unwrap();
        }
        self.encode(&prefab)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let prefab = self.decode(bytes)?;
        crate::behavior::validate_host(None, &prefab.scene, true)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        cell_project::validate_domain_request(&self.operation_schema()?, request)?;
        let before = self.decode(bytes)?;
        let before_snapshot = self.snapshot(asset, &before, revision)?;
        let target = before_snapshot
            .nodes
            .iter()
            .find(|node| node.reference == request.target)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::InvalidTarget,
                    "Prefab target does not belong to this definition",
                )
            })?;
        if !target
            .affordances
            .iter()
            .any(|action| action.operation == request.operation)
        {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "operation is unavailable on this Prefab target; the definition root cannot be removed or moved",
            ));
        }
        let mut translated = request.clone();
        translated.operation = translate_name(&translated.operation, "prefab", "scene");
        translate_ref(&mut translated.target, "prefab", "scene")?;
        translated.arguments = translated
            .arguments
            .into_iter()
            .map(|(name, mut value)| {
                translate_value(&mut value, "prefab", "scene")?;
                Ok((translate_name(&name, "prefab", "scene"), value))
            })
            .collect::<Result<_, ProjectCommandError>>()?;
        let adapter = if self.behavior {
            SceneProjectAdapter::new_behavior()
        } else {
            SceneProjectAdapter::new()
        };
        let mut after = before;
        adapter.edit_document_for_owner(asset, &mut after.scene, revision, &translated, true)?;
        after.validate().map_err(prefab_error)?;
        let after_snapshot = self.snapshot(asset, &after, revision + 1)?;
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&after)?,
            diff: diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?,
            reverse_diff: diff_complete_snapshots(&after_snapshot, &before_snapshot)
                .map_err(invalid)?,
        })
    }
    fn duplicate_document(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        prefab.scene = adapter.decode(&adapter.duplicate_document(
            source,
            destination,
            &adapter.encode(&prefab.scene)?,
            assets,
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
    }
    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        prefab.scene = adapter.decode(&adapter.duplicate_with_identity_map(
            source,
            destination,
            &adapter.encode(&prefab.scene)?,
            identities,
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
    }

    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Prefab packages do not contain opaque data blocks"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|reference| !identities.assets.contains_key(&reference.asset))
        {
            return Err(invalid("resource package is missing a referenced asset"));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
    }

    fn prepare_package_document(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &BTreeMap<AssetId, cell_project::ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Prefab packages do not contain opaque data blocks"));
        }
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        let assets = identities
            .iter()
            .map(|(old, new)| (*old, new.asset))
            .collect();
        prefab.scene = adapter.decode(&adapter.duplicate_with_revisions(
            source,
            context.identity.asset,
            &adapter.encode(&prefab.scene)?,
            &assets,
            Some(identities),
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
    }
}
fn translate_name(name: &SemanticName, from: &str, to: &str) -> SemanticName {
    name.as_str()
        .strip_prefix(&format!("{from}."))
        .map(|suffix| {
            format!("{to}.{suffix}")
                .parse()
                .expect("translated semantic name")
        })
        .unwrap_or_else(|| name.clone())
}
fn translate_ref(
    reference: &mut SemanticRef,
    from: &str,
    to: &str,
) -> Result<(), ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &mut reference.identity else {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "Prefab author reference must be a document path",
        ));
    };
    // Embedded Blueprint identities belong to this outer asset and have their own
    // canonical namespace; only the host Scene/Prefab paths are translated.
    if (reference.kind.as_str() == "behavior.owner" && path.as_str() == "behavior")
        || ((reference.kind.as_str().starts_with("blueprint.")
            || reference.kind.as_str().starts_with("behavior."))
            && path.as_str().starts_with("behavior/"))
    {
        return Ok(());
    }
    let suffix = path
        .as_str()
        .strip_prefix(&format!("{from}/"))
        .ok_or_else(|| {
            error(
                ProjectErrorCode::InvalidTarget,
                "reference has the wrong domain path",
            )
        })?;
    *path = SemanticPath::new(format!("{to}/{suffix}")).map_err(invalid)?;
    reference.kind = translate_name(&reference.kind, from, to);
    Ok(())
}
fn translate_value(
    value: &mut SemanticValue,
    from: &str,
    to: &str,
) -> Result<(), ProjectCommandError> {
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            SemanticValue::Reference(reference) => translate_ref(reference, from, to)?,
            SemanticValue::List(values) => pending.extend(values),
            SemanticValue::Object(values) => pending.extend(values.values_mut()),
            _ => {}
        }
    }
    Ok(())
}
fn translate_action(action: &mut SemanticActionDescriptor, from: &str, to: &str) {
    action.operation = translate_name(&action.operation, from, to);
    action.label = action.operation.to_string();
    for parameter in &mut action.parameters {
        parameter.name = translate_name(&parameter.name, from, to);
        parameter.label = parameter.name.to_string();
    }
}
fn error(code: ProjectErrorCode, message: &str) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn invalid(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

fn prefab_error(error_value: PrefabDocumentError) -> ProjectCommandError {
    let code = match error_value {
        PrefabDocumentError::UnsupportedFormat | PrefabDocumentError::NestedPrefabUnsupported => {
            ProjectErrorCode::Unsupported
        }
        PrefabDocumentError::InvalidRoot | PrefabDocumentError::Scene(_) => {
            ProjectErrorCode::InvalidRequest
        }
    };
    error(code, &error_value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::document::SceneDocumentError;

    #[test]
    fn document_error_mapping_preserves_project_error_codes() {
        for (document_error, expected) in [
            (
                PrefabDocumentError::UnsupportedFormat,
                ProjectErrorCode::Unsupported,
            ),
            (
                PrefabDocumentError::NestedPrefabUnsupported,
                ProjectErrorCode::Unsupported,
            ),
            (
                PrefabDocumentError::InvalidRoot,
                ProjectErrorCode::InvalidRequest,
            ),
            (
                PrefabDocumentError::Scene(SceneDocumentError::InvalidHierarchy),
                ProjectErrorCode::InvalidRequest,
            ),
        ] {
            assert_eq!(prefab_error(document_error).code, expected);
        }
    }
}
