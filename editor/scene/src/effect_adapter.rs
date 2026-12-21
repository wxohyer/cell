//! Effect author operations use the same Project candidate, permission and history boundary.
use crate::effect_behavior::{self, EffectBehaviorHost, effect_anchor_ref, effect_emitter_ref};
use crate::embedded_blueprint_pages::Document;
use cell_3d::asset::{AssetData, AssetDocument, MAX_DESCRIPTOR_BYTES};
use cell_3d::effects::{EffectAsset, EffectBehaviorResource, EffectResourceSource};
use cell_project::*;
use cell_semantics::*;
use db::{AssetId, AssetKind};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub struct EffectAdapter {
    pub(crate) environment: blueprint_editor::BlueprintDefinitionEnvironment,
}
pub fn effect_asset_kind() -> AssetKind {
    AssetKind::Effect
}
pub fn is_effect_asset_kind(kind: &AssetKind) -> bool {
    matches!(kind, AssetKind::Effect)
        || matches!(kind, AssetKind::Custom(name) if name == "cell.effect")
}
pub fn asset_kinds_compatible(expected: &AssetKind, actual: &AssetKind) -> bool {
    expected == actual || (is_effect_asset_kind(expected) && is_effect_asset_kind(actual))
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

const EFFECT_SHELL_ROLE: u8 = 1;
const EFFECT_ATTACHMENT_ROLE: u8 = 2;
const EFFECT_GRAPH_INVENTORY_ROLE: u8 = 3;
const EFFECT_GRAPH_ROLE_OFFSET: u8 = 2;
const EFFECT_UNKEYED: [u8; 16] = [0; 16];
const EFFECT_PAGE_FORMAT: [u8; 4] = *b"CFXD";
const EFFECT_PAGE_VERSION: u8 = 1;
const EFFECT_EMBEDDED_LAYOUT: crate::embedded_blueprint_pages::EmbeddedPageLayout =
    crate::embedded_blueprint_pages::EmbeddedPageLayout {
        format: EFFECT_PAGE_FORMAT,
        version: EFFECT_PAGE_VERSION,
        attachment_role: EFFECT_ATTACHMENT_ROLE,
        inventory_role: EFFECT_GRAPH_INVENTORY_ROLE,
        graph_role_offset: EFFECT_GRAPH_ROLE_OFFSET,
        max_body: MAX_DESCRIPTOR_BYTES,
    };

fn default_effect_document() -> AssetDocument {
    use cell_3d::asset::LocalId;
    use cell_3d::effects::*;
    let tex_id = LocalId::new("soft_particle").expect("valid local id");
    let anchor_id = LocalId::new("origin").expect("valid local id");
    let emitter_id = LocalId::new("emitter_1").expect("valid local id");
    AssetDocument::new(AssetData::Effect(EffectAsset {
        name: "特效".into(),
        profile: "teaching_v1".into(),
        tick_rate: TICK_RATE,
        duration_ticks: 240,
        play_mode: PlayMode::Periodic,
        seed: 1,
        resources: vec![EffectResource {
            display_name: None,
            preview_transform: None,
            preview_animation: None,
            id: tex_id.clone(),
            kind: ResourceKind::Texture,
            source: EffectResourceSource::Builtin {
                builtin: BUILTIN_SOFT_CIRCLE_TEXTURE.into(),
            },
        }],
        anchors: vec![EffectAnchor {
            display_name: None,
            id: anchor_id.clone(),
            preview_transform: EffectTransform::default(),
        }],
        force_fields: Vec::new(),
        colliders: Vec::new(),
        collider_bindings: Vec::new(),
        paths: Vec::new(),
        wind: Default::default(),
        preview_audio: None,
        audio_volume: 1.0,
        audio_looping: false,
        sounds: Vec::new(),
        systems: vec![EffectSystem::initial_particles(vec![Emitter {
            display_name: None,
            collision: ParticleCollision::default(),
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
                CurveKey {
                    u: 0.0,
                    value: 0.06,
                },
                CurveKey {
                    u: 0.3,
                    value: 0.14,
                },
                CurveKey {
                    u: 1.0,
                    value: 0.02,
                },
            ],
            color_over_life: vec![
                CurveKey {
                    u: 0.0,
                    value: [1.0, 0.85, 0.45, 0.0],
                },
                CurveKey {
                    u: 0.2,
                    value: [1.0, 0.72, 0.30, 0.95],
                },
                CurveKey {
                    u: 0.75,
                    value: [0.95, 0.40, 0.18, 0.55],
                },
                CurveKey {
                    u: 1.0,
                    value: [0.55, 0.25, 0.15, 0.0],
                },
            ],
        }])],
        surfaces: Vec::new(),
        volumes: Vec::new(),
        metadata: None,
        attachment: None,
    }))
}

// The attachment has separate pages and is replaced by the domain reducer.
// Copying it into a temporary shell would duplicate the entire graph.
fn effect_shell(effect: &EffectAsset) -> EffectAsset {
    EffectAsset {
        name: effect.name.clone(),
        profile: effect.profile.clone(),
        tick_rate: effect.tick_rate,
        duration_ticks: effect.duration_ticks,
        play_mode: effect.play_mode,
        seed: effect.seed,
        wind: effect.wind,
        preview_audio: effect.preview_audio,
        audio_volume: effect.audio_volume,
        audio_looping: effect.audio_looping,
        sounds: effect.sounds.clone(),
        resources: effect.resources.clone(),
        anchors: effect.anchors.clone(),
        paths: effect.paths.clone(),
        force_fields: effect.force_fields.clone(),
        colliders: effect.colliders.clone(),
        collider_bindings: effect.collider_bindings.clone(),
        systems: effect.systems.clone(),
        surfaces: effect.surfaces.clone(),
        volumes: effect.volumes.clone(),
        metadata: effect.metadata.clone(),
        attachment: None,
    }
}

fn encode_effect_shell_group(
    asset: AssetId,
    effect: &EffectAsset,
) -> Result<ProjectDocumentPageGroup, ProjectCommandError> {
    let shell = effect_shell(effect);
    let payload = serde_json::to_vec(&shell).map_err(invalid)?;
    ProjectDocumentPageGroup::encode_payload(
        asset,
        EFFECT_PAGE_FORMAT,
        EFFECT_PAGE_VERSION,
        (EFFECT_SHELL_ROLE, EFFECT_UNKEYED, EFFECT_UNKEYED),
        &payload,
        MAX_DESCRIPTOR_BYTES,
    )
}

fn decode_effect_shell_group(
    asset: AssetId,
    group: &ProjectDocumentPageGroup,
) -> Result<EffectAsset, ProjectCommandError> {
    if (group.role, group.first, group.last) != (EFFECT_SHELL_ROLE, EFFECT_UNKEYED, EFFECT_UNKEYED)
    {
        return Err(invalid("Effect 壳页组角色或键值无效"));
    }
    let payload = group.decode_payload(
        asset,
        EFFECT_PAGE_FORMAT,
        EFFECT_PAGE_VERSION,
        MAX_DESCRIPTOR_BYTES,
    )?;
    let effect = serde_json::from_slice(&payload).map_err(invalid)?;
    if serde_json::to_vec(&effect).map_err(invalid)? != payload.as_ref() {
        return Err(invalid("Effect shell page is not canonical"));
    }
    Ok(effect)
}

fn encode_effect_pages(
    asset: AssetId,
    effect: &EffectAsset,
) -> Result<ProjectDocumentPages, ProjectCommandError> {
    let mut groups = vec![encode_effect_shell_group(asset, effect)?];
    groups.extend(crate::embedded_blueprint_pages::update_attachment_groups(
        asset,
        EFFECT_EMBEDDED_LAYOUT,
        None,
        effect.attachment.as_ref(),
        &[],
    )?);
    let pages = ProjectDocumentPages { groups };
    pages.validate_payload_extent(MAX_DESCRIPTOR_BYTES)?;
    Ok(pages)
}

fn canonical_len(document: &AssetDocument) -> Result<usize, ProjectCommandError> {
    document
        .encode()
        .map(|bytes| bytes.len())
        .map_err(|error| match error {
            cell_3d::asset::AssetError::Budget => ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "canonical Effect exceeds body limit",
            ),
            error => invalid(error),
        })
}

fn update_effect_pages(
    asset: AssetId,
    before: &EffectAsset,
    after: &EffectAsset,
    pages: &ProjectDocumentPages,
    replace_shell: bool,
) -> Result<ProjectDocumentPages, ProjectCommandError> {
    let (shell, attachment) = pages
        .groups
        .split_first()
        .filter(|(g, _)| g.role == EFFECT_SHELL_ROLE)
        .ok_or_else(|| invalid("Effect 壳页缺失"))?;
    let mut groups = vec![if replace_shell {
        encode_effect_shell_group(asset, after)?
    } else {
        shell.clone()
    }];
    groups.extend(crate::embedded_blueprint_pages::update_attachment_groups(
        asset,
        EFFECT_EMBEDDED_LAYOUT,
        before.attachment.as_ref(),
        after.attachment.as_ref(),
        attachment,
    )?);
    let updated = ProjectDocumentPages { groups };
    updated.validate_payload_extent(MAX_DESCRIPTOR_BYTES)?;
    Ok(updated)
}

struct EffectWorking {
    owner: AssetId,
    document: Document<AssetDocument>,
    encoded_upper: usize,
    references: Arc<[ProjectDomainAssetReference]>,
}

impl ProjectDomainWorkingState for EffectWorking {
    fn schema(&self) -> &str {
        "cell.effect"
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        if schema == blueprint_editor::BlueprintWorkingDefinition::COMPONENT_SCHEMA {
            self.document.definition_index()
        } else {
            None
        }
    }

    fn encoded_size_upper_bound(&self) -> usize {
        self.encoded_upper
    }

    fn encode(&self) -> Vec<u8> {
        self.document
            .current()
            .encode()
            .expect("validated Effect working document")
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
    let mut references: Vec<_> = document
        .references()
        .into_iter()
        .map(|(reference, kind)| ProjectDomainAssetReference {
            asset: reference.asset,
            pinned_revision: reference.revision,
            expected_kind: Some(kind),
        })
        .collect();
    if let AssetData::Effect(effect) = &document.data {
        references.extend(preview_animation_references(effect));
        references.extend(effect_behavior::attachment_references(effect));
    }
    references
}

fn validate_author_effect(effect: &EffectAsset) -> Result<(), ProjectCommandError> {
    if effect.sound_clips().any(|audio| audio.revision.is_some()) {
        return Err(invalid("Effect 作者音轨必须跟随项目声音资源"));
    }
    effect.validate_committed().map_err(invalid)
}

fn preview_animation_references(
    effect: &EffectAsset,
) -> impl Iterator<Item = ProjectDomainAssetReference> + '_ {
    effect
        .resources
        .iter()
        .filter_map(|resource| resource.preview_animation)
        .map(|clip| ProjectDomainAssetReference {
            asset: clip.asset,
            pinned_revision: clip.revision,
            expected_kind: Some(AssetKind::Animation),
        })
}

fn effect_visual_references(effect: &EffectAsset) -> Vec<(cell_3d::asset::AssetRef, AssetKind)> {
    effect
        .resources
        .iter()
        .filter_map(|resource| match &resource.source {
            EffectResourceSource::Asset(reference) => {
                let kind = match resource.kind {
                    cell_3d::effects::ResourceKind::Texture => AssetKind::Texture,
                    cell_3d::effects::ResourceKind::Model => AssetKind::Model,
                };
                Some((reference.clone(), kind))
            }
            _ => None,
        })
        .collect()
}

impl EffectAdapter {
    /// 短时读取同一作者代次的完整特效，不把物化副本留在历史栈里。
    pub fn working_document(
        asset: AssetId,
        state: &dyn ProjectDomainWorkingState,
    ) -> Option<std::borrow::Cow<'_, AssetDocument>> {
        let root = state.as_any()?.downcast_ref::<EffectWorking>()?;
        (root.owner == asset).then(|| root.document.current())
    }

    fn host_only_snapshot(
        &self,
        asset: AssetId,
        effect: &EffectAsset,
        encoded_document: String,
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = SemanticSnapshot::new(self.domain(), revision);
        let root_ref = effect_root_ref(asset);
        snapshot.nodes.push(SemanticNode {
            reference: root_ref.clone(),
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
                    value: SemanticValue::Text(encoded_document),
                    mutable: true,
                    sensitive: false,
                },
            )]),
            relations: vec![],
            affordances: self
                .operation_schema()?
                .operations
                .into_iter()
                .filter(|o| o.target_kinds.contains(&n("effect.document")))
                .map(|o| o.action)
                .collect(),
            origin: None,
        });

        for anchor in &effect.anchors {
            let reference = effect_anchor_ref(asset, &anchor.id);
            snapshot.nodes.push(SemanticNode {
                reference: reference.clone(),
                kind: n("effect.anchor"),
                label: anchor.id.as_str().into(),
                description: None,
                state: SemanticState {
                    enabled: true,
                    ..Default::default()
                },
                properties: BTreeMap::from([(
                    n("effect.anchor.id"),
                    SemanticProperty {
                        value: SemanticValue::Text(anchor.id.as_str().into()),
                        mutable: false,
                        sensitive: false,
                    },
                )]),
                relations: vec![SemanticRelation {
                    kind: n("semantic.contained_by"),
                    source: reference,
                    target: root_ref.clone(),
                    label: None,
                }],
                affordances: Vec::new(),
                origin: None,
            });
        }

        for emitter in effect.emitters() {
            let reference = effect_emitter_ref(asset, &emitter.id);
            snapshot.nodes.push(SemanticNode {
                reference: reference.clone(),
                kind: n("effect.emitter"),
                label: emitter.id.as_str().into(),
                description: None,
                state: SemanticState {
                    enabled: true,
                    ..Default::default()
                },
                properties: BTreeMap::from([
                    (
                        n("effect.emitter.id"),
                        SemanticProperty {
                            value: SemanticValue::Text(emitter.id.as_str().into()),
                            mutable: false,
                            sensitive: false,
                        },
                    ),
                    (
                        n("effect.emitter.anchor"),
                        SemanticProperty {
                            value: SemanticValue::Text(emitter.anchor.as_str().into()),
                            mutable: false,
                            sensitive: false,
                        },
                    ),
                ]),
                relations: vec![SemanticRelation {
                    kind: n("semantic.contained_by"),
                    source: reference,
                    target: root_ref.clone(),
                    label: None,
                }],
                affordances: Vec::new(),
                origin: None,
            });
        }

        for sound in effect.sound_objects() {
            let reference = effect_behavior::effect_sound_ref(asset, &sound.id);
            let readonly = |value| SemanticProperty {
                value,
                mutable: false,
                sensitive: false,
            };
            snapshot.nodes.push(SemanticNode {
                reference: reference.clone(),
                kind: n("effect.sound"),
                label: if sound.name.is_empty() {
                    sound.id.as_str().into()
                } else {
                    sound.name
                },
                description: None,
                state: SemanticState {
                    enabled: true,
                    ..Default::default()
                },
                properties: BTreeMap::from([
                    (
                        n("effect.sound.id"),
                        readonly(SemanticValue::Text(sound.id.as_str().into())),
                    ),
                    (
                        n("effect.sound.clip"),
                        readonly(SemanticValue::Text(sound.clip.asset.to_string())),
                    ),
                    (
                        n("effect.sound.volume"),
                        readonly(SemanticValue::Number(sound.volume.into())),
                    ),
                    (
                        n("effect.sound.looping"),
                        readonly(SemanticValue::Bool(sound.looping)),
                    ),
                ]),
                relations: vec![SemanticRelation {
                    kind: n("semantic.contained_by"),
                    source: reference,
                    target: root_ref.clone(),
                    label: None,
                }],
                affordances: Vec::new(),
                origin: None,
            });
        }

        Ok(snapshot)
    }

    fn snapshot_with_source(
        &self,
        asset: AssetId,
        document: &AssetDocument,
        revision: u64,
        resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        let encoded = String::from_utf8(document.encode().map_err(invalid)?).map_err(invalid)?;
        let mut snapshot = self.host_only_snapshot(asset, effect, encoded, revision)?;
        let root_ref = effect_root_ref(asset);

        let host = EffectBehaviorHost {
            asset: Some(asset),
            effect,
        };
        let mut behavior = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            revision,
            effect.attachment.as_ref(),
            resolved,
            &host,
        )?;
        if let Some(owner) = behavior
            .nodes
            .iter_mut()
            .find(|node| node.reference.kind.as_str() == "behavior.owner")
        {
            owner.properties.insert(
                n("behavior.host_events"),
                SemanticProperty {
                    value: host.event_catalog(),
                    mutable: false,
                    sensitive: false,
                },
            );
            owner.properties.insert(
                n("behavior.local_target_events"),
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
                kind: n("semantic.contained_by"),
                source: owner.reference.clone(),
                target: root_ref,
                label: None,
            });
        }
        snapshot.nodes.extend(behavior.nodes);
        snapshot.canonicalize();
        Ok(snapshot)
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<AssetDocument, ProjectCommandError> {
        let document = AssetDocument::decode(bytes).map_err(invalid)?;
        let AssetData::Effect(effect) = &document.data else {
            return Err(invalid("expected cell.effect descriptor"));
        };
        validate_author_effect(effect)?;
        Ok(document)
    }

    fn duplicate_with_identity_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: Option<&ProjectDomainDescriptors>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &mut document.data else {
            unreachable!()
        };
        let resolved = sources
            .map(|sources| effect_behavior::resolved_source(effect, sources))
            .transpose()?
            .flatten();
        let attachment = effect
            .attachment
            .take()
            .map(|attachment| {
                effect_behavior::remap_with_definition(
                    &attachment,
                    destination,
                    identities,
                    resolved.as_ref().map(|r| &r.definition),
                    |resource| {
                        let identity = identities.remap(ImportAssetIdentity {
                            asset: resource.asset,
                            revision: resource.revision,
                        })?;
                        Ok(EffectBehaviorResource {
                            asset: identity.asset,
                            revision: identity.revision,
                            kind: resource.kind.clone(),
                        })
                    },
                )
            })
            .transpose()?;
        let base_bytes = document.encode().map_err(invalid)?;
        let copied_bytes = crate::ThreeDResourceAdapter::new().duplicate_document_with_identities(
            source,
            destination,
            &base_bytes,
            identities,
        )?;
        let mut copied = self.decode(&copied_bytes)?;
        let AssetData::Effect(copied_effect) = &mut copied.data else {
            unreachable!()
        };
        copied_effect.attachment = attachment;
        let out = copied.encode().map_err(invalid)?;
        self.validate_document(&out)?;
        Ok(out)
    }
}

impl ProjectDomainAdapter for EffectAdapter {
    fn prepare_environment(
        &self,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        self.environment.prepare(budget)
    }

    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(8 * 1024)
    }

    fn encode_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<ProjectDocumentPages, ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("Effect 作者资源类型无效"));
        }
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        canonical_len(&document)?;
        encode_effect_pages(asset, effect)
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &ProjectDocumentPages,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("Effect 作者资源类型无效"));
        }
        pages.validate_payload_extent(MAX_DESCRIPTOR_BYTES)?;
        let (shell, rest) = pages
            .groups
            .split_first()
            .ok_or_else(|| invalid("Effect 作者页组为空"))?;
        let mut effect = decode_effect_shell_group(asset, shell)?;
        if effect.attachment.is_some() {
            return Err(invalid("Effect 壳页组不应包含内嵌蓝图"));
        }
        effect.attachment = crate::embedded_blueprint_pages::decode_attachment_groups(
            asset,
            EFFECT_EMBEDDED_LAYOUT,
            rest,
        )?;
        validate_author_effect(&effect)?;
        effect_behavior::validate_host(Some(asset), &effect)?;
        let document = AssetDocument::new(AssetData::Effect(effect));
        let encoded_upper = canonical_len(&document)?;
        let references = effect_references(&document);
        Ok(Arc::new(EffectWorking {
            owner: asset,
            document: Document::new(asset, document, &self.environment),
            encoded_upper,
            references: references.into(),
        }))
    }

    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &Arc<dyn ProjectDomainWorkingState>,
        pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDocumentPageEdit, ProjectCommandError> {
        let context = ProjectDomainPrepareContext::new(
            db::ProjectId::from_raw(asset.into_raw()),
            asset,
            ProjectCommandId::from_raw(request.request_id.into_raw()),
            ProjectEditCursor {
                session: ProjectEditSessionId::from_raw(request.request_id.into_raw()),
                seq: revision,
            },
        );
        let changes =
            self.prepare_document_page_changes(asset, revision, source, pages, request, &context)?;
        if changes.splices.is_empty() {
            return Ok(ProjectDocumentPageEdit {
                candidate: changes.candidate,
                result: changes.result,
                replacement: None,
            });
        }
        if changes.splices.len() == 1
            && changes.splices[0].remove == 1
            && changes.splices[0].insert.len() == 1
        {
            let splice = changes.splices.into_iter().next().unwrap();
            return Ok(ProjectDocumentPageEdit {
                candidate: changes.candidate,
                result: changes.result,
                replacement: Some((splice.start, splice.insert.into_iter().next().unwrap())),
            });
        }
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "Effect 多页组变更请使用 prepare_document_page_changes",
        ))
    }

    fn prepare_document_page_changes(
        &self,
        asset: AssetId,
        revision: u64,
        source: &Arc<dyn ProjectDomainWorkingState>,
        pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<ProjectDocumentPageChanges, ProjectCommandError> {
        let source_state = source
            .as_any()
            .and_then(|state| state.downcast_ref::<EffectWorking>())
            .filter(|state| state.owner == asset)
            .ok_or_else(|| invalid("Effect 作者文档身份不一致"))?;
        let operation = request.operation.as_str();
        let prepare = || -> Result<ProjectDocumentPageChanges, ProjectCommandError> {
            // 共用内嵌定义的局部记录、正反 Diff 和分页更新。
            if (operation.starts_with("blueprint.") || operation == "behavior.graph_actions")
                && let AssetData::Effect(effect) = &source_state.document.base.data
                && let Some(fast) = source_state.document.prepare_edit(
                    asset,
                    EFFECT_EMBEDDED_LAYOUT,
                    revision,
                    source_state.encoded_upper,
                    pages,
                    request,
                    source,
                    4, // data.value adds two levels around attachment
                    &EffectBehaviorHost {
                        asset: Some(asset),
                        effect,
                    },
                    |document, encoded_upper| {
                        Arc::new(EffectWorking {
                            owner: asset,
                            document,
                            encoded_upper,
                            references: source_state.references.clone(),
                        })
                    },
                )?
            {
                return Ok(fast);
            }

            let document = source_state.document.current();
            // 2. 内嵌蓝图结构/属性编辑路径：在结构化工作态上直接变更，仅重编码受影响的蓝图页组，壳页零重写。
            if operation.starts_with("behavior.") || operation.starts_with("blueprint.") {
                validate_domain_request(&self.operation_schema()?, request)?;
                let before_snapshot =
                    self.snapshot_with_source(asset, &document, revision, None)?;
                let AssetData::Effect(before_effect) = &document.data else {
                    unreachable!()
                };
                let host = EffectBehaviorHost {
                    asset: Some(asset),
                    effect: before_effect,
                };
                let applied =
                    blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                        asset.into_raw(),
                        revision,
                        before_effect.attachment.as_ref(),
                        request,
                        &Default::default(),
                        &host,
                        effect_behavior::project_reference,
                    )?;
                let mut effect = effect_shell(before_effect);
                effect.attachment = applied.attachment;
                effect.validate_committed().map_err(invalid)?;
                effect_behavior::validate_host(Some(asset), &effect)?;
                let after_doc = AssetDocument::new(AssetData::Effect(effect));
                let next_rev = revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("revision exhausted"))?;
                let after_snapshot =
                    self.snapshot_with_source(asset, &after_doc, next_rev, None)?;
                let diff =
                    diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?;
                let reverse_diff =
                    diff_complete_snapshots(&after_snapshot, &before_snapshot).map_err(invalid)?;
                let AssetData::Effect(after_effect) = &after_doc.data else {
                    unreachable!()
                };
                let updated =
                    update_effect_pages(asset, before_effect, after_effect, pages, false)?;
                let splices = ProjectDocumentPageSplice::between(pages, updated);
                let result = ProjectDomainDeltaResult {
                    delta: serde_json::Value::Null,
                    diff,
                    reverse_diff,
                };
                if splices.is_empty() {
                    return Ok(ProjectDocumentPageChanges {
                        candidate: source.clone(),
                        result,
                        splices,
                    });
                }
                let references = effect_references(&after_doc);
                let encoded_upper = canonical_len(&after_doc)?;
                return Ok(ProjectDocumentPageChanges {
                    candidate: Arc::new(EffectWorking {
                        owner: asset,
                        document: Document::new(asset, after_doc, &self.environment),
                        encoded_upper,
                        references: references.into(),
                    }),
                    result,
                    splices,
                });
            }

            // 3. 特效主体替换路径：仅在 attachment 未变时原样保留蓝图页组，只替换壳页。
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
            let Some(SemanticValue::Text(candidate_text)) =
                request.arguments.get(&n("effect.document"))
            else {
                return Err(invalid("missing Effect document"));
            };
            let after_doc = self.decode(candidate_text.as_bytes())?;
            let AssetData::Effect(before_effect) = &document.data else {
                unreachable!()
            };
            let AssetData::Effect(after_effect) = &after_doc.data else {
                unreachable!()
            };
            let before_bytes = document.encode().map_err(invalid)?;
            let after_bytes = after_doc.encode().map_err(|error| match error {
                cell_3d::asset::AssetError::Budget => ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "canonical Effect exceeds body limit",
                ),
                error => invalid(error),
            })?;
            if before_effect == after_effect && before_bytes == after_bytes {
                return Err(invalid("Effect definition unchanged"));
            }
            effect_behavior::validate_host(Some(asset), after_effect)?;
            let next_rev = revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?;
            let (diff, reverse_diff) = if before_effect.attachment == after_effect.attachment {
                let mut before_partial = self.host_only_snapshot(
                    asset,
                    before_effect,
                    String::from_utf8(before_bytes).map_err(invalid)?,
                    revision,
                )?;
                before_partial.canonicalize();
                let mut after_partial = self.host_only_snapshot(
                    asset,
                    after_effect,
                    String::from_utf8(after_bytes.clone()).map_err(invalid)?,
                    next_rev,
                )?;
                after_partial.canonicalize();
                (
                    diff_complete_snapshots(&before_partial, &after_partial).map_err(invalid)?,
                    diff_complete_snapshots(&after_partial, &before_partial).map_err(invalid)?,
                )
            } else {
                let before_snapshot =
                    self.snapshot_with_source(asset, &document, revision, None)?;
                let after_snapshot =
                    self.snapshot_with_source(asset, &after_doc, next_rev, None)?;
                (
                    diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?,
                    diff_complete_snapshots(&after_snapshot, &before_snapshot).map_err(invalid)?,
                )
            };
            let updated = update_effect_pages(asset, before_effect, after_effect, pages, true)?;
            let encoded_upper = after_bytes.len();
            let splices = ProjectDocumentPageSplice::between(pages, updated);
            let references = effect_references(&after_doc);
            Ok(ProjectDocumentPageChanges {
                candidate: Arc::new(EffectWorking {
                    owner: asset,
                    document: Document::new(asset, after_doc, &self.environment),
                    encoded_upper,
                    references: references.into(),
                }),
                result: ProjectDomainDeltaResult {
                    delta: serde_json::Value::Null,
                    diff,
                    reverse_diff,
                },
                splices,
            })
        };
        if operation.starts_with("behavior.") || operation.starts_with("blueprint.") {
            blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                asset, revision, request, context, prepare,
            )
        } else {
            prepare()
        }
    }

    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        effect_behavior::validate_resolved(asset, effect, descriptors)
    }

    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        let current = self.query_source_requirements(asset, bytes, descriptors)?;
        let requested =
            blueprint_editor::attachment_authoring::requested_attachment_source_requirements(
                request,
                descriptors,
                &EffectBehaviorHost {
                    asset: Some(asset),
                    effect,
                },
                effect_behavior::project_reference,
            )?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            current, requested,
        ]))
    }

    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        let source = effect_behavior::resolved_source(effect, descriptors)?;
        let resolved = effect_behavior::borrowed_source(source.as_ref());
        let mut snapshot = self.snapshot_with_source(asset, &document, revision, resolved)?;
        effect_behavior::enrich_query(&mut snapshot, project, asset, effect, source.as_ref());
        Ok(snapshot)
    }

    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.query_snapshot_with_sources(project, asset, bytes, revision, &Default::default())
    }

    fn prepare_extraction(
        &self,
        context: &ProjectDomainExtractionContext,
        input: ProjectDomainExtractionInput<'_>,
        _descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainExtraction, ProjectCommandError> {
        let mut document = self.decode(input.current)?;
        let before = self.snapshot_with_source(
            context.owner,
            &document,
            context.expected_owner_revision,
            None,
        )?;
        let library = {
            let AssetData::Effect(effect) = &mut document.data else {
                unreachable!()
            };
            effect_behavior::extract(context, input.request, effect)?
        };
        let after = self.snapshot_with_source(
            context.owner,
            &document,
            context
                .expected_owner_revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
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
            document.encode().map_err(invalid)?,
            &library,
            &before,
            &after,
        )
    }

    fn domain(&self) -> SemanticName {
        n("cell.effect")
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        is_effect_asset_kind(kind)
    }

    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        let mut operations = vec![domain_operation(
            "effect.replace_document",
            &["effect.document"],
            "Replace the complete strictly validated Effect descriptor in one author transaction.",
            vec![domain_parameter(
                "effect.document",
                Some(SemanticValueKind::Text),
                true,
                "Canonical cell.effect JSON; bindings must reference authorized project resources",
            )],
        )];
        let attached = blueprint_editor::attachment_authoring::attachment_operation_schema();
        for operation in attached.operations {
            if let Some(existing) = operations
                .iter_mut()
                .find(|entry| entry.action.operation == operation.action.operation)
            {
                existing.target_kinds.extend(operation.target_kinds);
            } else {
                operations.push(operation);
            }
        }
        Ok(ProjectDomainSchema {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations,
        })
    }

    fn validates_relations(&self) -> bool {
        true
    }

    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        let mut missing = vec![];
        let mut textures = BTreeMap::new();
        let mut models = BTreeMap::new();
        for (reference, kind) in effect_visual_references(effect) {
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
        for clip in effect.sound_clips() {
            match descriptors.get(clip.asset, clip.revision) {
                None => {
                    let reference = ProjectDomainAssetReference {
                        asset: clip.asset,
                        pinned_revision: clip.revision,
                        expected_kind: Some(AssetKind::Audio),
                    };
                    if !missing.contains(&reference) {
                        missing.push(reference);
                    }
                }
                Some(d) if d.kind != AssetKind::Audio => {
                    return Err(invalid("Effect soundtrack must be Audio"));
                }
                Some(_) => {}
            }
        }
        for reference in preview_animation_references(effect) {
            let Some(d) = descriptors.get(reference.asset, reference.pinned_revision) else {
                missing.push(reference);
                continue;
            };
            if d.kind != AssetKind::Animation
                || !matches!(
                    AssetDocument::decode(&d.bytes).map_err(invalid)?.data,
                    AssetData::Animation(_)
                )
            {
                return Err(invalid("Effect preview clip must be an Animation"));
            }
        }
        let visual_check = if !missing.is_empty() {
            ProjectDomainRelationCheck::Require(missing)
        } else {
            crate::effect_resources::validate(
                effect,
                |r| textures.get(&(r.asset, r.revision)),
                |r| models.get(&(r.asset, r.revision)),
                |r| {
                    descriptors.get(r.asset, r.revision).map(|d| {
                        cell_3d::projection::ResourceVersion {
                            asset: d.asset,
                            revision: d.revision,
                        }
                    })
                },
            )?;
            ProjectDomainRelationCheck::Complete
        };
        let attachment_check = effect_behavior::validate_resolved(asset, effect, descriptors)?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            visual_check,
            attachment_check,
        ]))
    }

    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let bytes = default_effect_document().encode().map_err(invalid)?;
        self.validate_document(&bytes)?;
        Ok(bytes)
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let document = self.decode(bytes)?;
        let AssetData::Effect(effect) = &document.data else {
            unreachable!()
        };
        effect_behavior::validate_host(None, effect)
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
        self.duplicate_with_identity_sources(source, destination, bytes, identities, None)
    }

    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_identity_sources(source, destination, bytes, identities, Some(sources))
    }

    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Effect packages do not contain opaque data blocks"));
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

    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Effect packages do not contain opaque data blocks"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|reference| !identities.assets.contains_key(&reference.asset))
        {
            return Err(invalid("resource package is missing a referenced asset"));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            sources,
        )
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
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        validate_domain_request(&self.operation_schema()?, request)?;
        let before_doc = self.decode(bytes)?;
        let before_source = {
            let AssetData::Effect(effect) = &before_doc.data else {
                unreachable!()
            };
            effect_behavior::resolved_source(effect, descriptors)?
        };
        let before_snapshot = self.snapshot_with_source(
            asset,
            &before_doc,
            revision,
            effect_behavior::borrowed_source(before_source.as_ref()),
        )?;

        if request.operation.as_str().starts_with("behavior.")
            || request.operation.as_str().starts_with("blueprint.")
        {
            let mut after_doc = before_doc;
            {
                let AssetData::Effect(effect) = &mut after_doc.data else {
                    unreachable!()
                };
                let host = EffectBehaviorHost {
                    asset: Some(asset),
                    effect,
                };
                let applied =
                    blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                        asset.into_raw(),
                        revision,
                        effect.attachment.as_ref(),
                        request,
                        descriptors,
                        &host,
                        effect_behavior::project_reference,
                    )?;
                effect.attachment = applied.attachment;
                effect.validate_committed().map_err(invalid)?;
                effect_behavior::validate_host(Some(asset), effect)?;
            }
            let after_bytes = after_doc.encode().map_err(invalid)?;
            let next_source = {
                let AssetData::Effect(effect) = &after_doc.data else {
                    unreachable!()
                };
                effect_behavior::resolved_source(effect, descriptors)?
            };
            let after_snapshot = self.snapshot_with_source(
                asset,
                &after_doc,
                revision
                    .checked_add(1)
                    .ok_or_else(|| invalid("revision exhausted"))?,
                effect_behavior::borrowed_source(next_source.as_ref()),
            )?;
            return Ok(ProjectDomainApplyResult {
                bytes: after_bytes,
                diff: diff_complete_snapshots(&before_snapshot, &after_snapshot)
                    .map_err(invalid)?,
                reverse_diff: diff_complete_snapshots(&after_snapshot, &before_snapshot)
                    .map_err(invalid)?,
            });
        }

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
        let after_doc = self.decode(candidate.as_bytes())?;
        let after_bytes = after_doc.encode().map_err(invalid)?;
        if before_doc.encode().map_err(invalid)? == after_bytes {
            return Err(invalid("Effect definition unchanged"));
        }
        let AssetData::Effect(after_effect) = &after_doc.data else {
            unreachable!()
        };
        effect_behavior::validate_host(Some(asset), after_effect)?;
        let next_source = effect_behavior::resolved_source(after_effect, descriptors)?;
        let after_snapshot = self.snapshot_with_source(
            asset,
            &after_doc,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
            effect_behavior::borrowed_source(next_source.as_ref()),
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: after_bytes,
            diff: diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?,
            reverse_diff: diff_complete_snapshots(&after_snapshot, &before_snapshot)
                .map_err(invalid)?,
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
        if let EffectResourceSource::Alias { alias } = &resource.source {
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
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn preview_animation_survives_effect_command_pages_and_exact_copy() {
        use cell_3d::asset::{AssetRef, LocalId};
        use cell_3d::effects::{EffectResource, ResourceKind};

        let mut ids = SequenceIdGenerator::new(882_200);
        let owner = ids.generate();
        let kind = effect_asset_kind();
        let model = AssetRef {
            asset: ids.generate(),
            revision: None,
        };
        let clip = AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        };
        let mut document = default_effect_document();
        let AssetData::Effect(effect) = &mut document.data else {
            unreachable!()
        };
        effect.resources.push(EffectResource {
            display_name: None,
            id: LocalId::new("reference").unwrap(),
            kind: ResourceKind::Model,
            source: EffectResourceSource::Asset(model),
            preview_transform: None,
            preview_animation: None,
        });
        let adapter = EffectAdapter::new();
        let before = document.encode().unwrap();
        let pages = adapter
            .encode_document_pages(owner, &kind, &before)
            .unwrap();
        let opened = adapter.open_document_pages(owner, &kind, &pages).unwrap();
        let AssetData::Effect(effect) = &mut document.data else {
            unreachable!()
        };
        effect.resources.last_mut().unwrap().preview_animation = Some(clip);
        let audio = AssetRef {
            asset: ids.generate(),
            revision: None,
        };
        effect.preview_audio = Some(audio);
        effect.audio_volume = 0.375;
        effect.audio_looping = true;
        // Two independent objects may share one project dependency.
        effect.sounds.push(cell_3d::effects::EffectSound {
            id: LocalId::new("second").unwrap(),
            name: "第二声部".into(),
            clip: audio,
            volume: 0.5,
            looping: false,
        });
        let after = document.encode().unwrap();
        let audio_version = cell_3d::projection::ResourceVersion {
            asset: audio.asset,
            revision: ids.generate(),
        };
        let model_version = cell_3d::projection::ResourceVersion {
            asset: model.asset,
            revision: ids.generate(),
        };
        assert!(
            document
                .freeze_runtime_references(&BTreeMap::from([(model.asset, model_version)]))
                .is_err()
        );
        let frozen = document
            .freeze_runtime_references(&BTreeMap::from([
                (audio.asset, audio_version),
                (model.asset, model_version),
            ]))
            .unwrap();
        let runtime_bytes = frozen.encode().unwrap();
        assert_eq!(
            frozen.references(),
            vec![
                (
                    AssetRef {
                        revision: Some(model_version.revision),
                        ..model
                    },
                    AssetKind::Model
                ),
                (
                    AssetRef {
                        revision: Some(audio_version.revision),
                        ..audio
                    },
                    AssetKind::Audio
                ),
            ]
        );
        assert!(adapter.decode(&runtime_bytes).is_err());
        let AssetData::Effect(runtime) = AssetDocument::decode(&runtime_bytes).unwrap().data else {
            unreachable!()
        };
        assert_eq!(
            runtime.preview_audio.unwrap().revision,
            Some(audio_version.revision)
        );
        assert!(runtime.audio_looping);
        assert_eq!(runtime.audio_volume, 0.375);
        assert_eq!(runtime.sounds[0].clip, runtime.preview_audio.unwrap());
        assert_eq!(runtime.sounds[0].volume, 0.5);
        let mut pinned = runtime;
        pinned.preview_audio = None;
        assert!(validate_author_effect(&pinned).is_err());
        assert_eq!(document.encode().unwrap(), after);
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: effect_root_ref(owner),
            operation: n("effect.replace_document"),
            expected_revision: Some(7),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("effect.document"),
                SemanticValue::Text(String::from_utf8(after.clone()).unwrap()),
            )]),
        };
        let edit = adapter
            .prepare_document_page_edit(owner, 7, &opened, &pages, &request)
            .unwrap();
        assert_eq!(opened.encode(), before);
        assert_eq!(edit.candidate.encode(), after);
        assert!(!edit.result.diff.changes.is_empty());
        assert!(!edit.result.reverse_diff.changes.is_empty());
        let mut updated = pages;
        let (index, replacement) = edit.replacement.unwrap();
        updated.groups[index] = replacement;
        let reopened = adapter.open_document_pages(owner, &kind, &updated).unwrap();
        assert_eq!(reopened.encode(), after);
        let references = adapter.referenced_assets(&after).unwrap();
        assert_eq!(reopened.referenced_assets(), references);
        assert_eq!(edit.candidate.referenced_assets(), references);
        assert!(references.contains(&ProjectDomainAssetReference {
            asset: audio.asset,
            pinned_revision: audio.revision,
            expected_kind: Some(AssetKind::Audio),
        }));
        assert!(references.contains(&ProjectDomainAssetReference {
            asset: clip.asset,
            pinned_revision: clip.revision,
            expected_kind: Some(AssetKind::Animation),
        }));
        assert_eq!(
            adapter
                .validate_relations(owner, &after, &Default::default())
                .unwrap(),
            ProjectDomainRelationCheck::Require(references)
        );

        let destination = ids.generate();
        let copied_clip = ids.generate();
        let copied_audio = ids.generate();
        let copied_revision = ids.generate();
        let mut identities = ProjectDocumentIdentityMap {
            assets: BTreeMap::from([(clip.asset, copied_clip), (audio.asset, copied_audio)]),
            ..Default::default()
        };
        assert!(
            adapter
                .duplicate_document_with_identities(owner, destination, &after, &identities)
                .is_err()
        );
        identities
            .revisions
            .insert((clip.asset, clip.revision.unwrap()), copied_revision);
        let copied = adapter
            .duplicate_document_with_identities(owner, destination, &after, &identities)
            .unwrap();
        let copied_refs = adapter.referenced_assets(&copied).unwrap();
        let AssetData::Effect(copy) = adapter.decode(&copied).unwrap().data else {
            unreachable!()
        };
        assert_eq!(copy.sounds[0].clip.asset, copied_audio);
        assert_eq!(copy.sounds[0].id.as_str(), "second");
        assert!(copied_refs.contains(&ProjectDomainAssetReference {
            asset: copied_audio,
            pinned_revision: None,
            expected_kind: Some(AssetKind::Audio),
        }));
        assert!(copied_refs.contains(&ProjectDomainAssetReference {
            asset: copied_clip,
            pinned_revision: Some(copied_revision),
            expected_kind: Some(AssetKind::Animation),
        }));
    }

    #[test]
    fn effect_shell_preserves_explicit_collider_bindings() {
        use cell_3d::effects::{ForceEmitter, ops};

        let asset = cell_id::SystemIdGenerator.generate();
        let AssetData::Effect(mut effect) = default_effect_document().data else {
            unreachable!()
        };
        let target = ForceEmitter::Particle(effect.emitter(0).unwrap().id.clone());
        let index = ops::add_collider(&mut effect, ops::ColliderPrimitive::Sphere).unwrap();
        effect.set_collider_selected(index, target, true).unwrap();
        let group = encode_effect_shell_group(asset, &effect).unwrap();
        let reopened = decode_effect_shell_group(asset, &group).unwrap();
        assert_eq!(reopened, effect);
        reopened.validate().unwrap();
    }

    #[test]
    fn effect_unchanged_definition_is_no_op_and_changed_definition_has_complete_reverse_diff() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset = ids.generate();
        let mut document = AssetDocument::decode(include_bytes!(
            "../../../three_d/src/effects/fixtures/engine.fx"
        ))
        .unwrap();
        let AssetData::Effect(effect) = &mut document.data else {
            panic!()
        };
        for resource in &mut effect.resources {
            resource.source = EffectResourceSource::Asset(cell_3d::asset::AssetRef {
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

    #[test]
    fn effect_starts_without_attachment_and_supports_lazy_create_and_local_binding() {
        let mut ids = SequenceIdGenerator::new(882100);
        let project = ids.generate();
        let asset: AssetId = ids.generate();
        let adapter = EffectAdapter::new();

        let bytes = adapter.create_document(asset).unwrap();
        let doc = adapter.decode(&bytes).unwrap();
        let AssetData::Effect(effect) = &doc.data else {
            panic!()
        };
        assert!(effect.attachment.is_none());

        let snapshot = adapter
            .query_snapshot_with_project(project, asset, &bytes, 0)
            .unwrap();
        let owner = snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "behavior.owner")
            .expect("behavior.owner node");
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.kind.as_str() == "effect.anchor")
        );
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.kind.as_str() == "effect.emitter")
        );

        // Lazily create inline behavior attachment.
        let create_req = SemanticActionRequest {
            request_id: ids.generate(),
            target: owner.reference.clone(),
            operation: n("behavior.ensure"),
            expected_revision: Some(0),
            dry_run: false,
            arguments: BTreeMap::new(),
        };
        let created = adapter.apply_action(asset, &bytes, 0, &create_req).unwrap();
        let created_doc = adapter.decode(&created.bytes).unwrap();
        let AssetData::Effect(created_effect) = &created_doc.data else {
            panic!()
        };
        let attachment = created_effect
            .attachment
            .as_ref()
            .expect("lazy inline attachment created");
        assert!(attachment.inline_definition().is_some());

        // Ensure effect.ready event handler.
        let event_req = SemanticActionRequest {
            request_id: ids.generate(),
            target: owner.reference.clone(),
            operation: n("behavior.event_handler_ensure"),
            expected_revision: Some(1),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("behavior.host_event"),
                SemanticValue::Text("effect.ready".into()),
            )]),
        };
        let with_event = adapter
            .apply_action(asset, &created.bytes, 1, &event_req)
            .unwrap();
        let with_event_doc = adapter.decode(&with_event.bytes).unwrap();
        let AssetData::Effect(with_event_effect) = &with_event_doc.data else {
            panic!()
        };
        let def = with_event_effect
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        assert_eq!(def.events.len(), 1);
        assert_eq!(def.events[0].host_event.as_deref(), Some("effect.ready"));

        let graph = blueprint_editor::graph_semantic_ref(
            asset.into_raw(),
            blueprint_editor::GraphTarget::Definition {
                definition: def.id,
                graph: def.handlers[0].graph,
            },
        );
        let mut doc = with_event_doc;
        let AssetData::Effect(effect) = &mut doc.data else {
            unreachable!()
        };
        let id = cell_3d::asset::LocalId::new("narration").unwrap();
        let clip = cell_3d::asset::AssetRef {
            asset: ids.generate(),
            revision: None,
        };
        effect.sounds.push(cell_3d::effects::EffectSound {
            id: id.clone(),
            clip,
            volume: 0.75,
            looping: false,
            name: "讲解".into(),
        });
        let bytes = doc.encode().unwrap();
        let snapshot = adapter
            .query_snapshot_with_project(project, asset, &bytes, 2)
            .unwrap();
        let reference = crate::effect_sound_ref(asset, &id);
        let row = snapshot
            .nodes
            .iter()
            .find(|node| node.reference == reference)
            .unwrap();
        assert_eq!(row.label, "讲解");
        assert_eq!(
            row.properties[&n("effect.sound.clip")].value,
            SemanticValue::Text(clip.asset.to_string())
        );
        let mut bind = SemanticActionRequest {
            request_id: ids.generate(),
            target: graph,
            operation: n("behavior.local_reference_create"),
            expected_revision: Some(2),
            dry_run: false,
            arguments: BTreeMap::from([
                (
                    n("behavior.target"),
                    SemanticValue::Reference(Box::new(reference)),
                ),
                (
                    n("behavior.name"),
                    SemanticValue::Text("声音 · 讲解".into()),
                ),
                (n("blueprint.position_x"), SemanticValue::Number(20.)),
                (n("blueprint.position_y"), SemanticValue::Number(30.)),
            ]),
        };
        let bound = adapter.apply_action(asset, &bytes, 2, &bind).unwrap();
        let AssetData::Effect(mut bound) = adapter.decode(&bound.bytes).unwrap().data else {
            unreachable!()
        };
        let context = crate::effect_library_binding_context(&bound).unwrap();
        assert_eq!(
            context.bindings.values().copied().collect::<Vec<_>>(),
            vec![blueprint_definition::ObjectKind::EffectSound]
        );
        bound.sounds.clear();
        assert!(bound.validate().is_err());
        bind.arguments.insert(
            n("behavior.target"),
            SemanticValue::Reference(Box::new(crate::effect_sound_ref(ids.generate(), &id))),
        );
        assert!(adapter.apply_action(asset, &bytes, 2, &bind).is_err());
    }
}

#[test]
fn effect_replace_with_unchanged_attachment_uses_host_only_diff_and_preserves_attachment_pages() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    let mut ids = SequenceIdGenerator::new(882_400);
    let project = ids.generate();
    let asset: AssetId = ids.generate();
    let kind = effect_asset_kind();
    let adapter = EffectAdapter::new();

    let base_bytes = adapter.create_document(asset).unwrap();
    let snapshot = adapter
        .query_snapshot_with_project(project, asset, &base_bytes, 0)
        .unwrap();
    let owner = snapshot
        .nodes
        .iter()
        .find(|node| node.reference.kind.as_str() == "behavior.owner")
        .unwrap()
        .reference
        .clone();
    let with_attachment = adapter
        .apply_action(
            asset,
            &base_bytes,
            0,
            &SemanticActionRequest {
                request_id: ids.generate(),
                target: owner,
                operation: n("behavior.ensure"),
                expected_revision: Some(0),
                dry_run: false,
                arguments: BTreeMap::new(),
            },
        )
        .unwrap();

    let before_bytes = with_attachment.bytes;
    let pages = adapter
        .encode_document_pages(asset, &kind, &before_bytes)
        .unwrap();
    assert!(
        pages.groups.len() > 1,
        "effect with inline attachment must have attachment page groups"
    );
    let opened = adapter.open_document_pages(asset, &kind, &pages).unwrap();

    let mut after_doc = adapter.decode(&before_bytes).unwrap();
    let AssetData::Effect(effect) = &mut after_doc.data else {
        unreachable!()
    };
    effect.name = "局部增量特效".into();
    effect.seed += 7;
    let after_bytes = after_doc.encode().unwrap();

    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: effect_root_ref(asset),
        operation: n("effect.replace_document"),
        expected_revision: Some(1),
        dry_run: false,
        arguments: BTreeMap::from([(
            n("effect.document"),
            SemanticValue::Text(String::from_utf8(after_bytes.clone()).unwrap()),
        )]),
    };
    let context = ProjectDomainPrepareContext::new(
        project,
        asset,
        ProjectCommandId::from_raw(request.request_id.into_raw()),
        ProjectEditCursor {
            session: ProjectEditSessionId::from_raw(request.request_id.into_raw()),
            seq: 1,
        },
    );
    let changes = adapter
        .prepare_document_page_changes(asset, 1, &opened, &pages, &request, &context)
        .unwrap();
    assert_eq!(changes.splices.len(), 1);
    assert_eq!(changes.splices[0].start, 0);
    assert_eq!(changes.splices[0].remove, 1);
    assert_eq!(changes.splices[0].insert.len(), 1);

    let full = adapter
        .apply_action(asset, &before_bytes, 1, &request)
        .unwrap();
    assert_eq!(changes.result.diff, full.diff);
    assert_eq!(changes.result.reverse_diff, full.reverse_diff);
    assert_eq!(changes.candidate.encode(), after_bytes);
}

#[test]
fn default_effect_fits_the_declared_creation_budget() {
    let bytes = default_effect_document().encode().unwrap();
    let budget = EffectAdapter::new()
        .initial_document_size_upper_bound()
        .unwrap();
    assert!(bytes.len() <= budget, "{} > {budget}", bytes.len());
    assert!(bytes.capacity() <= 2 * budget + 128);
    EffectAdapter::new().validate_document(&bytes).unwrap();
}
