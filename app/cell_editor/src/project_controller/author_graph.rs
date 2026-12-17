//! Disposable graph projections read from the complete owning author document.
//! This module never encodes or publishes an asset.
use blueprint_editor::{BlueprintDefinition, BlueprintEditor, DefinitionLimits, GraphTarget};
use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};
use std::sync::Arc;
pub(crate) type EffectTargets =
    std::collections::BTreeMap<blueprint_editor::BindingId, cell_3d::effects::EffectBehaviorTarget>;

pub(super) struct AuthorGraphProjection {
    pub effect_targets: Arc<EffectTargets>,
    pub graph: GraphTarget,
    pub editor: BlueprintEditor,
    pub definition: Option<Arc<BlueprintDefinition>>,
    pub attachment_slot: Option<blueprint_editor::BehaviorSlotId>,
    /// Readonly object categories from this exact complete owning author body.
    pub library_bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
}

fn error(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "owner graph projection", message)
}
const MISSING_ATTACHMENT: &str = "owner graph missing attachment";

pub(super) fn is_missing_owner_attachment(error: &ProjectSessionPortError) -> bool {
    error.code() == ProjectSessionErrorCode::Unsupported && error.operation() == MISSING_ATTACHMENT
}

fn inline_owner_definition<R, L>(
    attachment: Option<&blueprint_editor::BehaviorAttachment<R, L>>,
    requested: Option<GraphTarget>,
) -> Result<&BlueprintDefinition, ProjectSessionPortError> {
    let attachment = attachment.ok_or_else(|| {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            MISSING_ATTACHMENT,
            "所属资源尚未创建蓝图",
        )
    })?;
    attachment.inline_definition().ok_or_else(|| {
        error(
            if requested.is_some() {
                ProjectSessionErrorCode::InvalidTarget
            } else {
                ProjectSessionErrorCode::Unsupported
            },
            "共享图请打开其 Blueprint Library；宿主仅编辑实例绑定",
        )
    })
}

pub(super) fn decode_owner_graph(
    domain: &str,
    bytes: &[u8],
    requested: Option<GraphTarget>,
) -> Result<AuthorGraphProjection, ProjectSessionPortError> {
    let invalid = |e: cell_project::ProjectCommandError| {
        error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
    };
    match domain {
        "cell.blueprint_library" => {
            let library =
                blueprint_editor::library_document::decode_library(bytes).map_err(invalid)?;
            let mut projection = project_definition(&library.definition, requested)?;
            projection.library_bindings = Some(
                blueprint_editor::library_document::library_binding_context(&library),
            );
            Ok(projection)
        }
        "cell.blueprint" => {
            let document = blueprint_editor::decode_program(bytes).map_err(invalid)?;
            let definition = document.attachment.inline_definition().ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::Unsupported,
                    "共享图请打开其 Blueprint Library；宿主仅编辑实例绑定",
                )
            })?;
            let mut projection = project_definition(
                definition,
                requested.or(Some(GraphTarget::Definition {
                    definition: definition.id,
                    graph: document.main_graph,
                })),
            )?;
            projection.attachment_slot = Some(document.attachment.slot_id);
            projection.library_bindings = Some(
                blueprint_editor::program_document::library_binding_context(&document),
            );
            Ok(projection)
        }
        "cell.ui" => {
            let document = ui_editor::UiProjectAdapter::new()
                .decode_layout(bytes)
                .map_err(invalid)?;
            let definition = inline_owner_definition(document.attachment.as_ref(), requested)?;
            let mut projection = project_definition(definition, requested)?;
            projection.attachment_slot = document.attachment.as_ref().map(|a| a.slot_id);
            projection.library_bindings =
                Some(ui_editor::behavior::library_binding_context(&document));
            Ok(projection)
        }
        "cell.scene" => {
            let document = scene_editor::SceneProjectAdapter::new()
                .decode(bytes)
                .map_err(invalid)?;
            let definition = inline_owner_definition(document.attachment.as_ref(), requested)?;
            let requested = requested.or_else(|| {
                definition
                    .handlers
                    .iter()
                    .find(|handler| handler.host_event == "scene.ready" && handler.target.is_none())
                    .map(|handler| GraphTarget::Definition {
                        definition: definition.id,
                        graph: handler.graph,
                    })
            });
            let mut projection = project_definition(definition, requested)?;
            projection.attachment_slot = document.attachment.as_ref().map(|a| a.slot_id);
            projection.library_bindings =
                Some(scene_editor::library_binding_context(&document, false).map_err(invalid)?);
            Ok(projection)
        }
        "cell.prefab" => {
            let document = scene_editor::PrefabProjectAdapter::new()
                .decode(bytes)
                .map_err(invalid)?;
            let definition =
                inline_owner_definition(document.scene.attachment.as_ref(), requested)?;
            let requested = requested.or_else(|| {
                definition
                    .handlers
                    .iter()
                    .find(|handler| {
                        handler.host_event == "prefab.ready" && handler.target.is_none()
                    })
                    .map(|handler| GraphTarget::Definition {
                        definition: definition.id,
                        graph: handler.graph,
                    })
            });
            let mut projection = project_definition(definition, requested)?;
            projection.attachment_slot = document.scene.attachment.as_ref().map(|a| a.slot_id);
            projection.library_bindings = Some(
                scene_editor::library_binding_context(&document.scene, true).map_err(invalid)?,
            );
            Ok(projection)
        }
        "cell.effect" => {
            let doc = scene_editor::EffectAdapter::new()
                .decode(bytes)
                .map_err(invalid)?;
            let cell_3d::asset::AssetData::Effect(document) = doc.data else {
                return Err(error(
                    ProjectSessionErrorCode::InvalidRequest,
                    "目标资源不是特效文档",
                ));
            };
            project_effect(&document, requested)
        }
        _ => Err(error(
            ProjectSessionErrorCode::Unsupported,
            "所属资源没有蓝图作者定义",
        )),
    }
}
pub(super) fn project_effect(
    document: &cell_3d::effects::EffectAsset,
    requested: Option<GraphTarget>,
) -> Result<AuthorGraphProjection, ProjectSessionPortError> {
    let invalid = |e: cell_project::ProjectCommandError| {
        error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
    };
    let definition = inline_owner_definition(document.attachment.as_ref(), requested)?;
    let requested = requested.or_else(|| {
        definition
            .handlers
            .iter()
            .find(|handler| handler.host_event == "effect.ready" && handler.target.is_none())
            .map(|handler| GraphTarget::Definition {
                definition: definition.id,
                graph: handler.graph,
            })
    });
    let mut projection = project_definition(definition, requested)?;
    projection.attachment_slot = document.attachment.as_ref().map(|a| a.slot_id);
    projection.library_bindings =
        Some(scene_editor::effect_library_binding_context(document).map_err(invalid)?);
    if let Some(attachment) = &document.attachment {
        projection.effect_targets = Arc::new(attachment.slot.targets.clone());
    }
    Ok(projection)
}

fn project_definition(
    definition: &BlueprintDefinition,
    requested: Option<GraphTarget>,
) -> Result<AuthorGraphProjection, ProjectSessionPortError> {
    definition
        .validate(DefinitionLimits::default())
        .map_err(|e| error(ProjectSessionErrorCode::InvalidRequest, format!("{e:?}")))?;
    let graph = match requested {
        Some(GraphTarget::Definition {
            definition: id,
            graph,
        }) if id == definition.id => graph,
        Some(_) => {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "图引用与所属行为定义不一致",
            ));
        }
        None => definition
            .main_event_graph
            .or_else(|| definition.graphs.first().map(|g| g.id))
            .ok_or_else(|| error(ProjectSessionErrorCode::NotFound, "行为定义没有可打开的图"))?,
    };
    let data = definition.graph(graph).ok_or_else(|| {
        error(
            ProjectSessionErrorCode::InvalidTarget,
            "所属行为定义不存在该图",
        )
    })?;
    let editor = BlueprintEditor::from_graph_data(data)
        .map_err(|e| error(ProjectSessionErrorCode::InvalidRequest, format!("{e:?}")))?;
    Ok(AuthorGraphProjection {
        graph: GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        editor,
        definition: Some(Arc::new(definition.clone())),
        attachment_slot: None,
        effect_targets: Arc::default(),
        library_bindings: None,
    })
}

#[cfg(test)]
mod main_event_graph_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn explicit_main_event_canvas_wins_over_first_graph_without_replacing_advanced_selection() {
        let mut ids = SequenceIdGenerator::new(941_000);
        let main = ids.generate();
        let advanced = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        for graph in [advanced, main] {
            definition.graphs.push(blueprint_editor::GraphDefinition {
                id: graph,
                name: graph.to_string(),
                locals: Vec::new(),
                data: blueprint_editor::GraphData::default(),
            });
        }
        definition.main_event_graph = Some(main);
        let main_target = GraphTarget::Definition {
            definition: definition.id,
            graph: main,
        };
        let advanced_target = GraphTarget::Definition {
            definition: definition.id,
            graph: advanced,
        };
        assert_eq!(
            project_definition(&definition, None).unwrap().graph,
            main_target
        );
        assert_eq!(
            project_definition(&definition, Some(advanced_target))
                .unwrap()
                .graph,
            advanced_target
        );
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SpatialLocalChoice {
    pub label: String,
    pub reference: cell_semantics::SemanticRef,
}
pub(super) fn spatial_local_choices(
    domain: &str,
    bytes: &[u8],
    asset: db::AssetId,
) -> Result<Vec<SpatialLocalChoice>, ProjectSessionPortError> {
    let invalid = |e: cell_project::ProjectCommandError| {
        error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
    };
    if domain == "cell.ui" {
        let layout = ui_editor::UiProjectAdapter::new()
            .decode_layout(bytes)
            .map_err(invalid)?;
        if layout.nodes.len() > 8192 {
            return Err(error(
                ProjectSessionErrorCode::BudgetExceeded,
                "宿主控件选择器超出预算",
            ));
        }
        return Ok(layout
            .nodes
            .values()
            .filter(|node| node.resource_instance.is_none())
            .map(|node| SpatialLocalChoice {
                label: format!("{} · {}", node.name, node.tag),
                reference: ui_editor::widget_ref(asset, node.id),
            })
            .collect());
    }
    if domain == "cell.effect" {
        let doc = scene_editor::EffectAdapter::new()
            .decode(bytes)
            .map_err(invalid)?;
        let cell_3d::asset::AssetData::Effect(effect) = doc.data else {
            return Err(error(
                ProjectSessionErrorCode::InvalidRequest,
                "目标资源不是特效文档",
            ));
        };
        return effect_local_choices(&effect, asset);
    }
    let scene = match domain {
        "cell.scene" => scene_editor::SceneProjectAdapter::new()
            .decode(bytes)
            .map_err(invalid)?,
        "cell.prefab" => {
            scene_editor::PrefabProjectAdapter::new()
                .decode(bytes)
                .map_err(invalid)?
                .scene
        }
        _ => return Ok(Vec::new()),
    };
    if scene.entities.len() + scene.components.len() > 8192 {
        return Err(error(
            ProjectSessionErrorCode::BudgetExceeded,
            "局部目标选择器超出预算",
        ));
    }
    let mut choices = Vec::new();
    for entity in scene.entities.values() {
        choices.push(SpatialLocalChoice {
            label: format!("实体 · {}", entity.name),
            reference: if domain == "cell.prefab" {
                scene_editor::prefab_entity_ref(asset, entity.id)
            } else {
                scene_editor::entity_ref(asset, entity.id)
            },
        });
        for component in entity
            .components
            .iter()
            .filter_map(|id| scene.components.get(id))
        {
            let label = match component.kind {
                cell_3d::document::SceneComponentKind::Animator { .. } => Some("Animator"),
                cell_3d::document::SceneComponentKind::AudioSource(_) => Some("声音源"),
                _ => None,
            };
            if let Some(label) = label {
                choices.push(SpatialLocalChoice {
                    label: format!("{label} · {}", entity.name),
                    reference: if domain == "cell.prefab" {
                        scene_editor::prefab_component_ref(asset, entity.id, component.id)
                    } else {
                        scene_editor::component_ref(asset, entity.id, component.id)
                    },
                });
            }
        }
    }
    Ok(choices)
}

#[cfg(test)]
mod reuse_projection_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectDomainAdapter;

    #[test]
    fn program_attachment_and_library_keep_real_graph_and_definition_identity() {
        let asset: db::AssetId = cell_id::SystemIdGenerator.generate();
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let bytes = adapter.create_document(asset).unwrap();
        let document = blueprint_editor::decode_program(&bytes).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let projected = decode_owner_graph("cell.blueprint", &bytes, None).unwrap();
        assert_eq!(projected.attachment_slot, Some(document.attachment.slot_id));
        assert_eq!(
            projected.library_bindings,
            Some(blueprint_editor::program_document::library_binding_context(
                &document
            ))
        );
        assert_eq!(
            projected.graph,
            GraphTarget::Definition {
                definition: definition.id,
                graph: document.main_graph,
            }
        );
        let library = blueprint_editor::BlueprintLibraryDocument::new(
            definition.clone(),
            blueprint_editor::LibraryRequirements {
                host_kind: blueprint_editor::LibraryHostKind::Blueprint,
                bindings: Default::default(),
            },
        );
        let bytes = blueprint_editor::library_document::encode_library(&library).unwrap();
        let projected = decode_owner_graph("cell.blueprint_library", &bytes, None).unwrap();
        assert_eq!(projected.definition.as_ref().unwrap().as_ref(), definition);
        assert!(projected.attachment_slot.is_none());
        assert_eq!(
            projected.library_bindings,
            Some(blueprint_editor::library_document::library_binding_context(
                &library
            ))
        );
        assert!(
            matches!(projected.graph, GraphTarget::Definition { definition: id, .. } if id == definition.id)
        );
    }

    #[test]
    fn public_ui_imports_share_the_original_author_projection_and_binding_field() {
        use blueprint_editor::{
            BindingDeclaration, BindingKind, InterfaceImport, InterfaceKind, PinType,
            PortDeclaration, PublicInterfaceSignature, QualifiedInterface,
        };
        let mut ids = cell_id::SystemIdGenerator;
        let asset: db::AssetId = ids.generate();
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let mut document =
            blueprint_editor::decode_program(&adapter.create_document(asset).unwrap()).unwrap();
        let binding = ids.generate();
        let import = ids.generate();
        let resource: db::AssetId = ids.generate();
        let definition = document.attachment.inline_definition_mut().unwrap();
        definition.bindings.push(BindingDeclaration {
            id: binding,
            name: "UI source".into(),
            kind: BindingKind::Resource,
        });
        definition.imports.push(InterfaceImport {
            id: import,
            name: "Public number".into(),
            binding,
            signature: PublicInterfaceSignature {
                declaration_source: None,
                required_types: vec![],
                required_import_types: vec![],
                required_library_types: vec![],
                qualified: QualifiedInterface {
                    project: ids.generate::<db::ProjectId>().into_raw(),
                    owner_asset: resource.into_raw(),
                    definition: ids.generate(),
                    export: ids.generate(),
                },
                kind: InterfaceKind::Property,
                inputs: vec![],
                outputs: vec![PortDeclaration {
                    id: ids.generate(),
                    name: "value".into(),
                    data_type: PinType::Number,
                }],
            },
        });
        document.attachment.slot.resources.insert(
            binding,
            cell_project::ProjectDomainAssetReference {
                asset: resource,
                expected_kind: Some(db::AssetKind::Custom("ui".into())),
                pinned_revision: None,
            },
        );
        let encoded = blueprint_editor::encode_program(&document).unwrap();
        let projected = decode_owner_graph("cell.blueprint", &encoded, None).unwrap();
        let context = projected.library_bindings.as_ref().unwrap();
        context
            .validate(projected.definition.as_ref().unwrap())
            .unwrap();
        assert!(context.public_ui_imports.contains(&import));
        assert_eq!(
            projected.library_bindings,
            Some(blueprint_editor::program_document::library_binding_context(
                &document
            ))
        );
        assert_eq!(
            blueprint_editor::encode_program(&document).unwrap(),
            encoded,
            "readonly metadata cannot rewrite the author body"
        );
        document
            .attachment
            .slot
            .resources
            .get_mut(&binding)
            .unwrap()
            .expected_kind = Some(db::AssetKind::Blueprint);
        let encoded = blueprint_editor::encode_program(&document).unwrap();
        let projected = decode_owner_graph("cell.blueprint", &encoded, None).unwrap();
        assert!(
            !projected
                .library_bindings
                .unwrap()
                .public_ui_imports
                .contains(&import)
        );
    }

    #[test]
    fn owned_ui_discovery_only_marks_absent_attachments_for_creation() {
        let asset: db::AssetId = cell_id::SystemIdGenerator.generate();
        let library: db::AssetId = cell_id::SystemIdGenerator.generate();
        let adapter = ui_editor::UiProjectAdapter::new();
        let mut layout = adapter
            .decode_layout(&adapter.create_document(asset).unwrap())
            .unwrap();
        let inline = adapter.encode_layout(&layout).unwrap();
        let graph = decode_owner_graph("cell.ui", &inline, None).unwrap().graph;
        let attachment = layout.attachment.as_mut().unwrap();
        attachment.source = blueprint_editor::BehaviorSource::Shared {
            resource: cell_project::ProjectDomainAssetReference {
                asset: library,
                expected_kind: Some(blueprint_editor::library_document::library_asset_kind()),
                pinned_revision: None,
            },
            definition: attachment.source.definition_id(),
        };
        let shared = adapter.encode_layout(&layout).unwrap();
        let shared_error = decode_owner_graph("cell.ui", &shared, None).err().unwrap();
        assert_eq!(shared_error.code(), ProjectSessionErrorCode::Unsupported);
        assert!(!is_missing_owner_attachment(&shared_error));

        layout.attachment = None;
        let absent = adapter.encode_layout(&layout).unwrap();
        for requested in [None, Some(graph)] {
            let missing = decode_owner_graph("cell.ui", &absent, requested)
                .err()
                .unwrap();
            assert!(is_missing_owner_attachment(&missing));
        }
    }

    #[test]
    fn shared_host_does_not_display_a_fabricated_or_copied_author_graph() {
        let asset: db::AssetId = cell_id::SystemIdGenerator.generate();
        let library: db::AssetId = cell_id::SystemIdGenerator.generate();
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let mut document =
            blueprint_editor::decode_program(&adapter.create_document(asset).unwrap()).unwrap();
        let id = document.attachment.source.definition_id();
        document.attachment.source = blueprint_editor::BehaviorSource::Shared {
            resource: cell_project::ProjectDomainAssetReference {
                asset: library,
                expected_kind: Some(blueprint_editor::library_document::library_asset_kind()),
                pinned_revision: None,
            },
            definition: id,
        };
        let bytes = blueprint_editor::encode_program(&document).unwrap();
        let error = decode_owner_graph("cell.blueprint", &bytes, None)
            .err()
            .unwrap();
        assert_eq!(error.code(), ProjectSessionErrorCode::Unsupported);
    }
}

pub(super) fn effect_local_choices(
    effect: &cell_3d::effects::EffectAsset,
    asset: db::AssetId,
) -> Result<Vec<SpatialLocalChoice>, ProjectSessionPortError> {
    if effect.anchors.len() + effect.emitter_count() > 8192 {
        return Err(error(
            ProjectSessionErrorCode::BudgetExceeded,
            "局部目标选择器超出预算",
        ));
    }
    let mut choices = Vec::with_capacity(effect.anchors.len() + effect.emitter_count());
    for anchor in &effect.anchors {
        choices.push(SpatialLocalChoice {
            label: format!("锚点 · {}", anchor.id.as_str()),
            reference: scene_editor::effect_anchor_ref(asset, &anchor.id),
        });
    }
    for emitter in effect.emitters() {
        choices.push(SpatialLocalChoice {
            label: format!("发射器 · {}", emitter.id.as_str()),
            reference: scene_editor::effect_emitter_ref(asset, &emitter.id),
        });
    }
    for sound in effect.sound_objects() {
        choices.push(SpatialLocalChoice {
            label: format!(
                "声音 · {}",
                if sound.name.is_empty() {
                    sound.id.as_str()
                } else {
                    &sound.name
                }
            ),
            reference: scene_editor::effect_sound_ref(asset, &sound.id),
        });
    }
    for system in &effect.systems {
        if system.particles().is_some() {
            choices.push(SpatialLocalChoice {
                label: format!("粒子系统 · {}", system.name),
                reference: scene_editor::effect_particle_system_ref(asset, &system.id),
            });
        } else if let Some(fire) = system.fire() {
            choices.push(SpatialLocalChoice {
                label: format!("烟火模拟 · {}", system.name),
                reference: scene_editor::effect_fire_simulation_ref(asset, &system.id),
            });
            for obj in &fire.objects {
                if matches!(obj.kind, cell_3d::effects::FireObjectKind::Emitter(_)) {
                    choices.push(SpatialLocalChoice {
                        label: format!("烟火发射器 · {}", obj.name),
                        reference: scene_editor::effect_fire_emitter_ref(
                            asset, &system.id, &obj.id,
                        ),
                    });
                }
            }
        }
    }
    Ok(choices)
}
