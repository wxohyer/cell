//! Release Scene/Prefab descriptors. No author Blueprint definitions or editor state.
//! Program and binding-plan chunks are linked by the release envelope and checked
//! against `RuntimeBehaviorLink`; this codec does not serialize executable authority.
use crate::{
    asset::{AssetError, AssetResult},
    document::*,
    projection::{ProjectionLimits, ResourceVersion},
};
use blueprint_definition::{BehaviorSlotId, DefinitionId};
use db::{AssetId, AssetKind, AssetRevisionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCENE_RUNTIME_SCHEMA: &str = "cell.scene_runtime";
pub const PREFAB_RUNTIME_SCHEMA: &str = "cell.prefab_runtime";
pub const SCENE_RUNTIME_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug)]
pub struct SceneRuntimeLimits {
    pub max_bytes: u64,
    pub max_entities: usize,
    pub max_components: usize,
    pub max_resource_versions: usize,
}
impl Default for SceneRuntimeLimits {
    fn default() -> Self {
        let projection = ProjectionLimits::default();
        Self {
            max_bytes: 16 * 1024 * 1024,
            max_entities: projection.max_document_entities,
            max_components: projection.max_document_components,
            max_resource_versions: 4096,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeBehaviorLink {
    pub slot_id: BehaviorSlotId,
    pub definition: DefinitionId,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeResourceVersion {
    pub asset: AssetId,
    pub revision: AssetRevisionId,
}
impl From<ResourceVersion> for RuntimeResourceVersion {
    fn from(value: ResourceVersion) -> Self {
        Self {
            asset: value.asset,
            revision: value.revision,
        }
    }
}
impl From<RuntimeResourceVersion> for ResourceVersion {
    fn from(value: RuntimeResourceVersion) -> Self {
        Self {
            asset: value.asset,
            revision: value.revision,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeResourceDependency {
    pub resource: RuntimeResourceVersion,
    pub expected_kind: Option<AssetKind>,
}

/// Explicit runtime fields, not an embedded author-document envelope. Stable entity,
/// component, Prefab and resource identities retain their original domain semantics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneRuntimeData {
    pub schema_id: String,
    pub schema_version: u32,
    pub name: String,
    pub roots: Vec<SceneEntityId>,
    pub entities: Vec<SceneEntity>,
    pub components: Vec<SceneComponent>,
    pub main_camera: Option<SceneComponentId>,
    pub main_audio_listener: Option<SceneComponentId>,
    pub behavior: Option<RuntimeBehaviorLink>,
    /// Exact selections for AssetId-only/floating domain references. No live catalog fallback.
    pub current_versions: Vec<RuntimeResourceVersion>,
    /// Complete direct geometry, audio, effect and UI surface closure.
    /// Compiled behavior resources live in the binding plan.
    pub dependencies: Vec<RuntimeResourceDependency>,
}

impl SceneRuntimeData {
    pub fn from_scene(
        scene: &SceneDocument,
        current: &BTreeMap<AssetId, ResourceVersion>,
    ) -> AssetResult<Self> {
        scene
            .validate_metadata()
            .map_err(|_| AssetError::Invalid("runtime Scene author metadata"))?;
        let (current_versions, dependencies) = freeze_references(scene, current)?;
        let data = Self {
            schema_id: SCENE_RUNTIME_SCHEMA.into(),
            schema_version: SCENE_RUNTIME_VERSION,
            name: scene.name.clone(),
            roots: scene.roots.clone(),
            entities: scene.entities.values().cloned().collect(),
            components: scene.components.values().cloned().collect(),
            main_camera: scene.main_camera,
            main_audio_listener: scene.main_audio_listener,
            behavior: scene
                .attachment
                .as_ref()
                .map(|attachment| RuntimeBehaviorLink {
                    slot_id: attachment.slot_id,
                    definition: attachment.definition_id(),
                }),
            current_versions,
            dependencies,
        };
        data.validate(Default::default())?;
        Ok(data)
    }
    pub fn current_version_map(&self) -> AssetResult<BTreeMap<AssetId, ResourceVersion>> {
        let mut result = BTreeMap::new();
        for value in &self.current_versions {
            if result.insert(value.asset, (*value).into()).is_some() {
                return Err(AssetError::Invalid("duplicate runtime current resource"));
            }
        }
        Ok(result)
    }
    /// Reuse the existing pure domain validator/projector. Author attachment is absent;
    /// its equivalent executable binding plan remains owned by the release envelope.
    pub fn to_scene(&self) -> AssetResult<SceneDocument> {
        let mut scene = SceneDocument::new(self.name.clone());
        scene.roots = self.roots.clone();
        scene.main_camera = self.main_camera;
        scene.main_audio_listener = self.main_audio_listener;
        for value in &self.entities {
            if scene.entities.insert(value.id, value.clone()).is_some() {
                return Err(AssetError::Invalid("duplicate runtime entity identity"));
            }
        }
        for value in &self.components {
            if scene.components.insert(value.id, value.clone()).is_some() {
                return Err(AssetError::Invalid("duplicate runtime component identity"));
            }
        }
        scene
            .validate_metadata()
            .map_err(|_| AssetError::Invalid("runtime Scene hierarchy/components"))?;
        Ok(scene)
    }
    pub fn validate(&self, limits: SceneRuntimeLimits) -> AssetResult<()> {
        if self.schema_id != SCENE_RUNTIME_SCHEMA || self.schema_version != SCENE_RUNTIME_VERSION {
            return Err(AssetError::Unsupported);
        }
        if self.entities.len() > limits.max_entities
            || self.components.len() > limits.max_components
            || self.current_versions.len() > limits.max_resource_versions
            || self.dependencies.len() > limits.max_resource_versions
        {
            return Err(AssetError::Budget);
        }
        let scene = self.to_scene()?;
        let current = self.current_version_map()?;
        let (selected, dependencies) = freeze_references(&scene, &current)?;
        if selected != self.current_versions || dependencies != self.dependencies {
            return Err(AssetError::Invalid(
                "runtime references differ from exact descriptor closure",
            ));
        }
        Ok(())
    }
    pub fn encode(&self, limits: SceneRuntimeLimits) -> AssetResult<Vec<u8>> {
        self.validate(limits)?;
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() as u64 > limits.max_bytes {
            return Err(AssetError::Budget);
        }
        preflight(&bytes, limits)?;
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8], limits: SceneRuntimeLimits) -> AssetResult<Self> {
        if bytes.len() as u64 > limits.max_bytes {
            return Err(AssetError::Budget);
        }
        preflight(bytes, limits)?;
        let data: Self = serde_json::from_slice(bytes)?;
        data.validate(limits)?;
        Ok(data)
    }
}

fn preflight(bytes: &[u8], limits: SceneRuntimeLimits) -> AssetResult<()> {
    let arrays = [
        ("entities", limits.max_entities),
        ("components", limits.max_components),
        ("roots", limits.max_entities),
        ("current_versions", limits.max_resource_versions),
        ("dependencies", limits.max_resource_versions),
    ];
    let max_values = limits
        .max_entities
        .saturating_mul(32)
        .saturating_add(limits.max_components.saturating_mul(512))
        .saturating_add(limits.max_resource_versions.saturating_mul(16))
        .saturating_add(512);
    crate::bounded_json::validate(
        bytes,
        crate::bounded_json::JsonLimits {
            max_bytes: limits.max_bytes,
            max_depth: 64,
            max_values,
            max_text_bytes: usize::try_from(limits.max_bytes).unwrap_or(usize::MAX),
            max_string_bytes: 1024 * 1024,
            max_object_entries: limits.max_entities.max(limits.max_components).max(256),
            max_array_entries: limits.max_entities.max(limits.max_components).max(262_144),
            named_arrays: &arrays,
        },
    )
}

fn freeze_references(
    scene: &SceneDocument,
    current: &BTreeMap<AssetId, ResourceVersion>,
) -> AssetResult<(Vec<RuntimeResourceVersion>, Vec<RuntimeResourceDependency>)> {
    let mut selected = BTreeMap::new();
    let mut dependencies = BTreeMap::<RuntimeResourceVersion, Option<AssetKind>>::new();
    for reference in resource_refs::scene_runtime_references(scene) {
        let resource = match reference.pinned_revision {
            Some(revision) => RuntimeResourceVersion {
                asset: reference.asset,
                revision,
            },
            None => {
                let version = *current
                    .get(&reference.asset)
                    .filter(|value| value.asset == reference.asset)
                    .ok_or(AssetError::Invalid(
                        "runtime reference has no exact frozen version",
                    ))?;
                selected.insert(version.asset, version.into());
                version.into()
            }
        };
        if let Some(previous) = dependencies.get_mut(&resource) {
            match (&*previous, reference.expected_kind) {
                (Some(expected), Some(actual)) if *expected != actual => {
                    return Err(AssetError::Invalid("runtime resource kind mismatch"));
                }
                (None, actual) => *previous = actual,
                _ => {}
            }
        } else {
            dependencies.insert(resource, reference.expected_kind);
        }
    }
    Ok((
        selected.into_values().collect(),
        dependencies
            .into_iter()
            .map(|(resource, expected_kind)| RuntimeResourceDependency {
                resource,
                expected_kind,
            })
            .collect(),
    ))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabRuntimeData {
    pub schema_id: String,
    pub schema_version: u32,
    pub root: SceneEntityId,
    pub scene: SceneRuntimeData,
}
impl PrefabRuntimeData {
    pub fn from_prefab(
        prefab: &PrefabDocument,
        current: &BTreeMap<AssetId, ResourceVersion>,
    ) -> AssetResult<Self> {
        prefab
            .validate_metadata()
            .map_err(|_| AssetError::Invalid("runtime Prefab author metadata"))?;
        let data = Self {
            schema_id: PREFAB_RUNTIME_SCHEMA.into(),
            schema_version: SCENE_RUNTIME_VERSION,
            root: prefab.root,
            scene: SceneRuntimeData::from_scene(&prefab.scene, current)?,
        };
        data.validate(Default::default())?;
        Ok(data)
    }
    pub fn to_prefab(&self) -> AssetResult<PrefabDocument> {
        let prefab = PrefabDocument {
            schema_id: "cell.prefab".into(),
            schema_version: SCENE_DOCUMENT_SCHEMA_VERSION,
            root: self.root,
            scene: self.scene.to_scene()?,
        };
        prefab
            .validate_metadata()
            .map_err(|_| AssetError::Invalid("runtime Prefab hierarchy"))?;
        Ok(prefab)
    }
    pub fn validate(&self, limits: SceneRuntimeLimits) -> AssetResult<()> {
        if self.schema_id != PREFAB_RUNTIME_SCHEMA || self.schema_version != SCENE_RUNTIME_VERSION {
            return Err(AssetError::Unsupported);
        }
        self.scene.validate(limits)?;
        self.to_prefab()?;
        Ok(())
    }
    pub fn encode(&self, limits: SceneRuntimeLimits) -> AssetResult<Vec<u8>> {
        self.validate(limits)?;
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() as u64 > limits.max_bytes {
            return Err(AssetError::Budget);
        }
        preflight(&bytes, limits)?;
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8], limits: SceneRuntimeLimits) -> AssetResult<Self> {
        if bytes.len() as u64 > limits.max_bytes {
            return Err(AssetError::Budget);
        }
        preflight(bytes, limits)?;
        let data: Self = serde_json::from_slice(bytes)?;
        data.validate(limits)?;
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn ui_surface_uses_the_exact_ui_version_and_preserves_the_container_identity() {
        let mut ids = SequenceIdGenerator::new(86_009);
        let mut scene = SceneDocument::new("Wall");
        let entity = scene.create_entity(&mut ids, None, "UI surface").unwrap();
        let asset = ids.generate();
        let version = ResourceVersion {
            asset,
            revision: ids.generate(),
        };
        let surface = crate::ui_surface::UiSurface {
            source: Some(crate::asset::AssetRef {
                asset,
                revision: None,
            }),
            node: Some(ids.generate()),
            ..Default::default()
        };
        scene
            .add_component(&mut ids, entity, SceneComponentKind::UiSurface(surface))
            .unwrap();
        assert!(SceneRuntimeData::from_scene(&scene, &BTreeMap::new()).is_err());
        let data =
            SceneRuntimeData::from_scene(&scene, &BTreeMap::from([(asset, version)])).unwrap();
        assert_eq!(
            data.dependencies[0].expected_kind,
            Some(crate::ui_surface::ui_asset_kind())
        );
        assert_eq!(data.current_version_map().unwrap()[&asset], version);
        let bytes = data.encode(Default::default()).unwrap();
        let decoded = SceneRuntimeData::decode(&bytes, Default::default()).unwrap();
        assert_eq!(decoded.to_scene().unwrap(), scene);
        let mut incorrect = decoded;
        incorrect.dependencies.clear();
        assert!(incorrect.encode(Default::default()).is_err());
    }

    fn fixture() -> (
        SceneDocument,
        BTreeMap<AssetId, ResourceVersion>,
        AssetRevisionId,
    ) {
        let mut ids = SequenceIdGenerator::new(86_001);
        let mut scene = SceneDocument::new("Runtime Scene");
        let entity = scene
            .create_entity(&mut ids, None, "Visible Model")
            .unwrap();
        let model = ids.generate();
        let model_version = ResourceVersion {
            asset: model,
            revision: ids.generate(),
        };
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let audio = ids.generate();
        let old_revision = ids.generate();
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::AudioSource(crate::audio::AudioSource {
                    clip: Some(crate::asset::AssetRef {
                        asset: audio,
                        revision: Some(old_revision),
                    }),
                    ..Default::default()
                }),
            )
            .unwrap();
        let definition = blueprint_definition::BlueprintDefinition {
            main_event_graph: None,
            id: ids.generate(),
            graphs: vec![],
            variables: vec![],
            events: vec![],
            interfaces: vec![],
            handlers: vec![],
            bindings: vec![],
            imports: vec![],
            library_imports: vec![],
            types: vec![],
        };
        scene.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
            ids.generate(),
            blueprint_definition::EmbeddedBehavior {
                definition,
                slot: Default::default(),
            },
        ));
        (
            scene,
            BTreeMap::from([(model, model_version)]),
            old_revision,
        )
    }
    #[test]
    fn release_scene_preserves_semantics_and_pins_without_author_blueprint() {
        let (scene, current, old_revision) = fixture();
        let data = SceneRuntimeData::from_scene(&scene, &current).unwrap();
        let bytes = data.encode(Default::default()).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(json.get("attachment").is_none());
        assert!(json["behavior"].get("source").is_none());
        assert!(json["behavior"].get("graphs").is_none());
        assert_eq!(
            data.behavior.unwrap().definition,
            scene.attachment.as_ref().unwrap().definition_id()
        );
        assert!(
            data.dependencies
                .iter()
                .any(|reference| reference.resource.revision == old_revision)
        );
        let roundtrip = SceneRuntimeData::decode(&bytes, Default::default()).unwrap();
        let mut expected = scene.clone();
        expected.attachment = None;
        assert_eq!(roundtrip.to_scene().unwrap(), expected);
        assert_eq!(roundtrip.current_version_map().unwrap(), current);
        assert!(SceneRuntimeData::from_scene(&scene, &BTreeMap::new()).is_err());
    }
    #[test]
    fn corrupted_closure_duplicate_ids_and_author_fields_are_rejected() {
        let (scene, current, _) = fixture();
        let data = SceneRuntimeData::from_scene(&scene, &current).unwrap();
        let mut missing = data.clone();
        missing.dependencies.pop();
        assert!(
            SceneRuntimeData::decode(&serde_json::to_vec(&missing).unwrap(), Default::default())
                .is_err()
        );
        let mut duplicate = data.clone();
        duplicate.entities.push(duplicate.entities[0].clone());
        assert!(
            SceneRuntimeData::decode(&serde_json::to_vec(&duplicate).unwrap(), Default::default())
                .is_err()
        );
        let mut json = serde_json::to_value(&data).unwrap();
        json["attachment"] = serde_json::json!({"source": {}});
        assert!(
            SceneRuntimeData::decode(&serde_json::to_vec(&json).unwrap(), Default::default())
                .is_err()
        );
        let bytes = data.encode(Default::default()).unwrap();
        assert!(matches!(
            SceneRuntimeData::decode(
                &bytes,
                SceneRuntimeLimits {
                    max_bytes: 1,
                    ..Default::default()
                }
            ),
            Err(AssetError::Budget)
        ));
    }
    #[test]
    fn prefab_runtime_roundtrip_retains_single_root_and_full_domain_validation() {
        let mut ids = SequenceIdGenerator::new(86_901);
        let prefab = PrefabDocument::new(ids.generate(), "Prefab");
        let data = PrefabRuntimeData::from_prefab(&prefab, &BTreeMap::new()).unwrap();
        let bytes = data.encode(Default::default()).unwrap();
        let decoded = PrefabRuntimeData::decode(&bytes, Default::default()).unwrap();
        assert_eq!(decoded.to_prefab().unwrap(), prefab);
        let mut wrong = decoded;
        wrong.root = ids.generate();
        assert!(wrong.validate(Default::default()).is_err());
    }
}
