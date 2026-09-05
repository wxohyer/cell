//! Single-root Prefab definitions reuse the Scene author kernel, with a separate format and adapter.
use crate::{
    SceneComponent, SceneComponentKind, SceneDocument, SceneEntity, SceneEntityId,
    SceneProjectAdapter, SceneTransform,
};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectDomainSchema,
    ProjectErrorCode,
};
use cell_semantics::*;
use db::{AssetId, AssetKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabDocument {
    pub format: String,
    pub schema_version: u32,
    pub root: SceneEntityId,
    pub scene: SceneDocument,
}
impl PrefabDocument {
    pub fn new(asset: AssetId, name: impl Into<String>) -> Self {
        let mut scene = SceneDocument::new(name);
        let ids = cell_id::NamespacedIdGenerator::new(*asset.as_raw());
        let root = ids.derive("prefab/root");
        let transform = ids.derive("prefab/root/transform");
        scene.roots.push(root);
        scene.entities.insert(
            root,
            SceneEntity {
                id: root,
                name: scene.name.clone(),
                active: true,
                parent: None,
                children: vec![],
                components: vec![transform],
                prefab_source: None,
            },
        );
        scene.components.insert(
            transform,
            SceneComponent {
                id: transform,
                entity: root,
                kind: SceneComponentKind::Transform(SceneTransform::default()),
            },
        );
        Self {
            format: "cell.prefab".into(),
            schema_version: 1,
            root,
            scene,
        }
    }
    pub fn validate(&self) -> Result<(), ProjectCommandError> {
        if self.format != "cell.prefab" || self.schema_version != 1 {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "unsupported Prefab definition format",
            ));
        }
        self.scene.validate().map_err(invalid)?;
        if self.scene.roots != [self.root] {
            return Err(error(
                ProjectErrorCode::InvalidRequest,
                "Prefab definition requires its original single root",
            ));
        }
        if self
            .scene
            .entities
            .values()
            .any(|entity| entity.prefab_source.is_some())
            || self.scene.components.values().any(|component| {
                matches!(component.kind, SceneComponentKind::PrefabInstance { .. })
            })
        {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "nested Prefab definitions and variants are unsupported",
            ));
        }
        Ok(())
    }
}
#[derive(Default)]
pub struct PrefabProjectAdapter;
impl PrefabProjectAdapter {
    pub fn new() -> Self {
        Self
    }
    pub fn encode(&self, prefab: &PrefabDocument) -> Result<Vec<u8>, ProjectCommandError> {
        prefab.validate()?;
        serde_json::to_vec(prefab).map_err(invalid)
    }
    pub fn decode(&self, bytes: &[u8]) -> Result<PrefabDocument, ProjectCommandError> {
        let prefab: PrefabDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        prefab.validate()?;
        Ok(prefab)
    }
    fn snapshot(
        &self,
        asset: AssetId,
        prefab: &PrefabDocument,
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let adapter = SceneProjectAdapter::new();
        let mut snapshot =
            adapter.query_snapshot(asset, &adapter.encode(&prefab.scene)?, revision)?;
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
                    && !(is_document && action.operation.as_str() == "scene.entity_create")
                    && !(is_root_entity
                        && matches!(
                            action.operation.as_str(),
                            "scene.entity_delete"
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
    fn domain(&self) -> SemanticName {
        "cell.prefab".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Prefab
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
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
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.snapshot(asset, &self.decode(bytes)?, revision)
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
        self.encode(&PrefabDocument::new(asset, "Prefab"))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode(bytes).map(|_| ())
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
        let adapter = SceneProjectAdapter::new();
        let mut after = before;
        adapter.edit_document(asset, &mut after.scene, revision, &translated)?;
        after.validate()?;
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
