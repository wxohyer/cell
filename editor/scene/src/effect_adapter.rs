//! Effect author operations use the same Project candidate, permission and history boundary.
use cell_3d::asset::{AssetData, AssetDocument, MAX_DESCRIPTOR_BYTES};
use cell_project::*;
use cell_semantics::*;
use db::{AssetId, AssetKind};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub struct EffectAdapter;
pub fn effect_asset_kind() -> AssetKind {
    AssetKind::Custom("cell.effect".into())
}
pub fn effect_root_ref(asset: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.document"),
        asset.into_raw(),
        SemanticPath::new("effect/root").expect("effect path"),
    )
}

fn n(s: &str) -> SemanticName {
    s.parse().unwrap()
}
fn invalid(e: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, e.to_string())
}

const EFFECT_BODY_ROLE: u8 = 1;
const EFFECT_BODY_KEY: [u8; 16] = [0; 16];

fn default_particle_effect_document() -> AssetDocument {
    use cell_3d::asset::LocalId;
    use cell_3d::effects::*;
    let tex_id = LocalId::new("soft_particle").expect("valid local id");
    let anchor_id = LocalId::new("origin").expect("valid local id");
    let emitter_id = LocalId::new("emitter_1").expect("valid local id");
    AssetDocument::new(AssetData::Effect(EffectAsset {
        name: "新建粒子系统".into(),
        profile: "teaching_v1".into(),
        tick_rate: TICK_RATE,
        duration_ticks: 240,
        play_mode: PlayMode::Periodic,
        seed: 1,
        resources: vec![EffectResource {
            id: tex_id.clone(),
            kind: ResourceKind::Texture,
            source: EffectResourceSource::Builtin {
                builtin: BUILTIN_SOFT_CIRCLE_TEXTURE.into(),
            },
        }],
        anchors: vec![EffectAnchor {
            id: anchor_id.clone(),
            preview_transform: EffectTransform::default(),
        }],
        paths: Vec::new(),
        emitters: vec![Emitter {
            id: emitter_id,
            anchor: anchor_id,
            transform: EffectTransform::default(),
            space: ParticleSpace::AnchorLocal,
            window: [0, 240],
            rate_per_second: 36,
            bursts: Vec::new(),
            lifetime_ticks: [90, 150],
            motion: Motion::Ballistic {
                speed: [0.8, 1.8],
                cone_degrees: 22.0,
                acceleration: [0.0, -0.6, 0.0],
            },
            output: EffectOutput {
                texture: tex_id,
                blend: BlendMode::Additive,
                intensity: 1.4,
                uv: None,
                flipbook: None,
            },
            size_over_life: vec![
                CurveKey { u: 0.0, value: 0.06 },
                CurveKey { u: 0.3, value: 0.14 },
                CurveKey { u: 1.0, value: 0.02 },
            ],
            color_over_life: vec![
                CurveKey { u: 0.0, value: [1.0, 0.85, 0.45, 0.0] },
                CurveKey { u: 0.2, value: [1.0, 0.72, 0.30, 0.95] },
                CurveKey { u: 0.75, value: [0.95, 0.40, 0.18, 0.55] },
                CurveKey { u: 1.0, value: [0.55, 0.25, 0.15, 0.0] },
            ],
        }],
        surfaces: Vec::new(),
        volumes: Vec::new(),
        fire: None,
        metadata: None,
    }))
}

// 规范 JSON 是一个有界作者组，撤销与重开仍使用原 Project 快照。
fn body_group(bytes: &[u8]) -> ProjectDocumentPageGroup {
    ProjectDocumentPageGroup {
        role: EFFECT_BODY_ROLE,
        first: EFFECT_BODY_KEY,
        last: EFFECT_BODY_KEY,
        chunks: bytes
            .chunks(PROJECT_DOCUMENT_PAGE_MAX_BYTES)
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>()
            .into(),
    }
}

struct EffectWorking {
    owner: AssetId,
    bytes: Vec<u8>,
    references: Vec<ProjectDomainAssetReference>,
}

impl ProjectDomainWorkingState for EffectWorking {
    fn schema(&self) -> &str {
        "cell.effect"
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }

    fn encode(&self) -> Vec<u8> {
        self.bytes.clone()
    }

    fn prepare_action(
        &self,
        _asset: AssetId,
        _revision: u64,
        _request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        Ok(None)
    }

    fn transition(
        &self,
        _delta: &serde_json::Value,
        _reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "Effect 历史使用项目文档会话的作者页",
        ))
    }

    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
}

fn effect_references(document: &AssetDocument) -> Vec<ProjectDomainAssetReference> {
    document
        .references()
        .into_iter()
        .map(|(reference, kind)| ProjectDomainAssetReference {
            asset: reference.asset,
            pinned_revision: reference.revision,
            expected_kind: Some(kind),
        })
        .collect()
}

impl EffectAdapter {
    fn current_snapshot_base(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        let mut snapshot = SemanticSnapshot::new(self.domain(), revision);
        snapshot.nodes.push(SemanticNode {
            reference: effect_root_ref(asset),
            kind: n("effect.document"),
            label: effect.name.clone(),
            description: Some("Deterministic teaching effect".into()),
            state: SemanticState {
                enabled: true,
                ..Default::default()
            },
            properties: BTreeMap::from([(
                n("effect.document"),
                SemanticProperty {
                    value: SemanticValue::Text(
                        String::from_utf8(document.encode().map_err(invalid)?).map_err(invalid)?,
                    ),
                    mutable: true,
                    sensitive: false,
                },
            )]),
            relations: vec![],
            affordances: self
                .operation_schema()?
                .operations
                .into_iter()
                .map(|o| o.action)
                .collect(),
            origin: None,
        });
        Ok(snapshot)
    }
    pub fn new() -> Self {
        Self
    }
    pub fn decode(&self, bytes: &[u8]) -> Result<AssetDocument, ProjectCommandError> {
        let document = AssetDocument::decode(bytes).map_err(invalid)?;
        let AssetData::Effect(effect) = &document.data else {
            return Err(invalid("expected cell.effect descriptor"));
        };
        effect.validate_committed().map_err(invalid)?;
        Ok(document)
    }
}
impl ProjectDomainAdapter for EffectAdapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(4096)
    }

    fn encode_document_pages(
        &self,
        _asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<ProjectDocumentPages, ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("Effect 作者资源类型无效"));
        }
        let bytes = self.decode(bytes)?.encode().map_err(invalid)?;
        Ok(ProjectDocumentPages {
            groups: vec![body_group(&bytes)],
        })
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &ProjectDocumentPages,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let [body] = pages.groups.as_slice() else {
            return Err(invalid("Effect 需要一个作者组"));
        };
        let len = body.chunks.iter().map(Vec::len).sum::<usize>();
        if !self.supports(kind)
            || (body.role, body.first, body.last)
                != (EFFECT_BODY_ROLE, EFFECT_BODY_KEY, EFFECT_BODY_KEY)
            || !(1..=MAX_DESCRIPTOR_BYTES).contains(&len)
        {
            return Err(invalid("Effect 作者组无效"));
        }
        let document = self.decode(&body.chunks.concat())?;
        Ok(Arc::new(EffectWorking {
            owner: asset,
            bytes: document.encode().map_err(invalid)?,
            references: effect_references(&document),
        }))
    }

    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &Arc<dyn ProjectDomainWorkingState>,
        _pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDocumentPageEdit, ProjectCommandError> {
        let source = source
            .as_any()
            .and_then(|state| state.downcast_ref::<EffectWorking>())
            .filter(|state| state.owner == asset)
            .ok_or_else(|| invalid("Effect 作者文档身份不一致"))?;
        let replaced = self.apply_action(asset, &source.bytes, revision, request)?;
        let references = effect_references(&self.decode(&replaced.bytes)?);
        let replacement = Some((0, body_group(&replaced.bytes)));
        Ok(ProjectDocumentPageEdit {
            candidate: Arc::new(EffectWorking {
                owner: asset,
                bytes: replaced.bytes,
                references,
            }),
            result: ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: replaced.diff,
                reverse_diff: replaced.reverse_diff,
            },
            replacement,
        })
    }

    fn query_snapshot_with_project(
        &self,
        _project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.current_snapshot_base(asset, bytes, revision)
    }

    fn domain(&self) -> SemanticName {
        n("cell.effect")
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == effect_asset_kind()
    }

    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: vec![domain_operation(
                "effect.replace_document",
                &["effect.document"],
                "Replace the complete strictly validated Effect descriptor in one author transaction.",
                vec![domain_parameter(
                    "effect.document",
                    Some(SemanticValueKind::Text),
                    true,
                    "Canonical cell.effect JSON; bindings must reference authorized project resources",
                )],
            )],
        })
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let mut missing = vec![];
        let mut textures = BTreeMap::new();
        let mut models = BTreeMap::new();
        for (reference, kind) in document.references() {
            if let Some(d) = descriptors.get(reference.asset, reference.revision) {
                if d.kind != kind {
                    return Err(invalid("Effect dependency kind mismatch"));
                }
                match AssetDocument::decode(&d.bytes).map_err(invalid)?.data {
                    AssetData::Texture(t) => {
                        textures.insert((reference.asset, reference.revision), t);
                    }
                    AssetData::Model(m) => {
                        models.insert((reference.asset, reference.revision), m);
                    }
                    _ => return Err(invalid("Effect dependency must be Texture or Model")),
                }
            } else {
                missing.push(ProjectDomainAssetReference {
                    asset: reference.asset,
                    pinned_revision: reference.revision,
                    expected_kind: Some(kind),
                });
            }
        }
        if !missing.is_empty() {
            return Ok(ProjectDomainRelationCheck::Require(missing));
        }
        let AssetData::Effect(effect) = document.data else {
            unreachable!()
        };
        crate::effect_resources::validate(
            &effect,
            |r| textures.get(&(r.asset, r.revision)),
            |r| models.get(&(r.asset, r.revision)),
            |r| {
                descriptors
                    .get(r.asset, r.revision)
                    .map(|d| cell_3d::projection::ResourceVersion {
                        asset: d.asset,
                        revision: d.revision,
                    })
            },
        )?;
        Ok(ProjectDomainRelationCheck::Complete)
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let bytes = default_particle_effect_document().encode().map_err(invalid)?;
        self.validate_document(&bytes)?;
        Ok(bytes)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode(bytes).map(|_| ())
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !self.supports(context.kind) || !context.blobs.is_empty() {
            return Err(invalid(
                "Effect contains no data blocks and requires cell.effect kind",
            ));
        }
        let mut document = AssetDocument::decode(bytes).map_err(invalid)?;
        if !matches!(document.data, AssetData::Effect(_)) {
            return Err(invalid("Effect candidate kind mismatch"));
        }
        for (slot, r) in context.bindings {
            document
                .bind(
                    slot,
                    cell_3d::asset::AssetRef {
                        asset: r.asset,
                        revision: r.revision,
                    },
                )
                .map_err(invalid)?;
        }
        let bytes = document.encode().map_err(invalid)?;
        self.validate_document(&bytes)?;
        Ok(bytes)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(effect_references(&self.decode(bytes)?))
    }

    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.validate_document(bytes)?;
        let bytes = crate::ThreeDResourceAdapter::new().duplicate_document_with_identities(
            source,
            destination,
            bytes,
            identities,
        )?;
        self.validate_document(&bytes)?;
        Ok(bytes)
    }

    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.validate_document(bytes)?;
        let bytes = crate::ThreeDResourceAdapter::new()
            .prepare_package_document_with_identities(source, bytes, context, identities)?;
        self.validate_document(&bytes)?;
        Ok(bytes)
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        validate_domain_request(&self.operation_schema()?, request)?;
        if request.target != effect_root_ref(asset) {
            return Err(invalid("Effect target identity mismatch"));
        }
        if request.expected_revision.is_some_and(|r| r != revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Effect author revision changed",
            ));
        }
        if request.dry_run {
            return Err(invalid("dry run belongs to Project Command"));
        }
        let Some(SemanticValue::Text(candidate)) = request.arguments.get(&n("effect.document"))
        else {
            return Err(invalid("missing Effect document"));
        };
        let after_bytes = self
            .decode(candidate.as_bytes())?
            .encode()
            .map_err(invalid)?;
        if self.decode(bytes)?.encode().map_err(invalid)? == after_bytes {
            return Err(invalid("Effect definition unchanged"));
        }
        let before = self.current_snapshot_base(asset, bytes, revision)?;
        let after = self.current_snapshot_base(asset, &after_bytes, revision + 1)?;
        Ok(ProjectDomainApplyResult {
            bytes: after_bytes,
            diff: diff_complete_snapshots(&before, &after).map_err(invalid)?,
            reverse_diff: diff_complete_snapshots(&after, &before).map_err(invalid)?,
        })
    }
}

/// Build one candidate without writes. Alias targets may reference existing assets or siblings in
/// the same graph; the Project import operation assigns and validates all persistent identities.
pub fn effect_import_candidate(
    bytes: &[u8],
    key: CandidateAssetKey,
    path: db::AssetPath,
    aliases: &BTreeMap<String, ImportAssetTarget>,
) -> Result<ImportCandidateAsset, ProjectCommandError> {
    let document = AssetDocument::decode(bytes).map_err(invalid)?;
    let AssetData::Effect(effect) = &document.data else {
        return Err(invalid("expected Effect candidate"));
    };
    let mut bindings = BTreeMap::new();
    for resource in &effect.resources {
        if let cell_3d::effects::EffectResourceSource::Alias { alias } = &resource.source {
            let target = aliases
                .get(alias)
                .ok_or_else(|| invalid(format!("missing authorized Effect alias {alias}")))?;
            bindings.insert(resource.id.as_str().into(), target.clone());
        }
    }
    Ok(ImportCandidateAsset {
        key,
        kind: effect_asset_kind(),
        path,
        display_name: effect.name.clone(),
        tags: Default::default(),
        document: document.encode().map_err(invalid)?,
        blobs: vec![],
        bindings,
    })
}

#[cfg(test)]
mod author_tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn effect_unchanged_definition_is_no_op_and_changed_definition_has_complete_reverse_diff() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset = ids.generate();
        let mut document = AssetDocument::decode(include_bytes!(
            "../../../three_d/src/effects/fixtures/engine.celleffect"
        ))
        .unwrap();
        let AssetData::Effect(effect) = &mut document.data else {
            panic!()
        };
        for resource in &mut effect.resources {
            resource.source =
                cell_3d::effects::EffectResourceSource::Asset(cell_3d::asset::AssetRef {
                    asset: ids.generate(),
                    revision: Some(ids.generate()),
                });
        }
        let bytes = document.encode().unwrap();
        let mut request = |bytes: Vec<u8>| SemanticActionRequest {
            request_id: ids.generate(),
            target: effect_root_ref(asset),
            operation: n("effect.replace_document"),
            expected_revision: Some(6),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("effect.document"),
                SemanticValue::Text(String::from_utf8(bytes).unwrap()),
            )]),
        };
        let adapter = EffectAdapter::new();
        let no_change = adapter
            .apply_action(asset, &bytes, 6, &request(bytes.clone()))
            .unwrap_err();
        assert_eq!(no_change.code, ProjectErrorCode::InvalidRequest);
        assert_eq!(no_change.message, "Effect definition unchanged");
        let AssetData::Effect(effect) = &mut document.data else {
            panic!()
        };
        effect.seed += 1;
        let changed = adapter
            .apply_action(asset, &bytes, 6, &request(document.encode().unwrap()))
            .unwrap();
        assert_ne!(changed.bytes, bytes);
        assert!(!changed.diff.changes.is_empty());
        assert!(!changed.reverse_diff.changes.is_empty());
    }
}
