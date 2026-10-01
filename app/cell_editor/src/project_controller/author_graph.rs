//! Disposable graph projections read from the complete owning author document.
//! This module never encodes or publishes an asset.
use blueprint_editor::{BlueprintDefinition, BlueprintEditor, DefinitionLimits, GraphTarget};
use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};
use std::sync::Arc;
pub(super) struct AuthorGraphProjection {
    pub graph: GraphTarget,
    pub editor: BlueprintEditor,
    pub definition: Option<Arc<BlueprintDefinition>>,
    pub attachment_slot: Option<blueprint_editor::BehaviorSlotId>,
}

fn error(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "owner graph projection", message)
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
            project_definition(&library.definition, requested)
        }
        "cell.blueprint" => {
            let schema = serde_json::from_slice::<serde_json::Value>(bytes)
                .ok()
                .and_then(|v| v.get("schema_version").and_then(|v| v.as_u64()));
            if schema == Some(4) {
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
                return Ok(projection);
            }
            let adapter = blueprint_editor::BlueprintProjectAdapter::new();
            let (graph, editor) = adapter.decode_graph(bytes, requested).map_err(invalid)?;
            let definition = if matches!(graph, GraphTarget::Definition { .. }) {
                Some(Arc::new(
                    adapter
                        .decode_definition(bytes)
                        .map_err(invalid)?
                        .behavior
                        .definition,
                ))
            } else {
                None
            };
            Ok(AuthorGraphProjection {
                graph,
                editor,
                definition,
                attachment_slot: None,
            })
        }
        "cell.ui" => {
            let document = ui_editor::UiProjectAdapter::layout_authoring()
                .decode_layout(bytes)
                .map_err(invalid)?;
            let definition = document
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .or_else(|| document.behavior.as_ref().map(|b| &b.definition))
                .ok_or_else(|| {
                    error(
                        ProjectSessionErrorCode::NotFound,
                        "UI 没有内联定义；共享图请打开其 Blueprint Library",
                    )
                })?;
            let mut projection = project_definition(definition, requested)?;
            projection.attachment_slot = document.attachment.as_ref().map(|a| a.slot_id);
            Ok(projection)
        }
        "cell.scene" => {
            let document = scene_editor::SceneProjectAdapter::new_behavior()
                .decode(bytes)
                .map_err(invalid)?;
            let definition = document
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .or_else(|| document.behavior.as_ref().map(|b| &b.definition))
                .ok_or_else(|| {
                    error(
                        ProjectSessionErrorCode::NotFound,
                        "Scene 没有内联定义；共享图请打开其 Blueprint Library",
                    )
                })?;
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
            Ok(projection)
        }
        "cell.prefab" => {
            let document = scene_editor::PrefabProjectAdapter::new_behavior()
                .decode(bytes)
                .map_err(invalid)?;
            let definition = document
                .scene
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .or_else(|| document.scene.behavior.as_ref().map(|b| &b.definition))
                .ok_or_else(|| {
                    error(
                        ProjectSessionErrorCode::NotFound,
                        "Prefab 没有内联定义；共享图请打开其 Blueprint Library",
                    )
                })?;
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
            Ok(projection)
        }
        _ => Err(error(
            ProjectSessionErrorCode::Unsupported,
            "所属资源没有蓝图作者定义",
        )),
    }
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
    pub readable_value: bool,
    pub readable_text: bool,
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
        let layout = ui_editor::UiProjectAdapter::layout_authoring()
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
                readable_value: ui_editor::behavior::widget_getter_supported(
                    node,
                    blueprint::HostOperation::UiGetValue,
                ),
                readable_text: ui_editor::behavior::widget_getter_supported(
                    node,
                    blueprint::HostOperation::UiGetText,
                ),
                label: format!("{} · {}", node.name, node.tag),
                reference: ui_editor::widget_ref(asset, node.id),
            })
            .collect());
    }
    let scene = match domain {
        "cell.scene" => scene_editor::SceneProjectAdapter::new_behavior()
            .decode(bytes)
            .map_err(invalid)?,
        "cell.prefab" => {
            scene_editor::PrefabProjectAdapter::new_behavior()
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
            readable_value: false,
            readable_text: false,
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
            if matches!(
                component.kind,
                cell_3d::document::SceneComponentKind::Animator { .. }
            ) {
                choices.push(SpatialLocalChoice {
                    readable_value: false,
                    readable_text: false,
                    label: format!("Animator · {}", entity.name),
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
        let adapter = blueprint_editor::BlueprintProjectAdapter::reuse_authoring();
        let bytes = adapter.create_document(asset).unwrap();
        let document = blueprint_editor::decode_program(&bytes).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let projected = decode_owner_graph("cell.blueprint", &bytes, None).unwrap();
        assert_eq!(projected.attachment_slot, Some(document.attachment.slot_id));
        assert_eq!(
            projected.graph,
            GraphTarget::Definition {
                definition: definition.id,
                graph: document.main_graph,
            }
        );
        let library = blueprint_editor::BlueprintLibraryDocument {
            schema_version: 4,
            definition: definition.clone(),
            requirements: blueprint_editor::LibraryRequirements {
                host_kind: blueprint_editor::LibraryHostKind::Blueprint,
                bindings: Default::default(),
            },
        };
        let bytes = blueprint_editor::library_document::encode_library(&library).unwrap();
        let projected = decode_owner_graph("cell.blueprint_library", &bytes, None).unwrap();
        assert_eq!(projected.definition.as_ref().unwrap().as_ref(), definition);
        assert!(projected.attachment_slot.is_none());
        assert!(
            matches!(projected.graph, GraphTarget::Definition { definition: id, .. } if id == definition.id)
        );
    }

    #[test]
    fn shared_host_does_not_display_a_fabricated_or_copied_author_graph() {
        let asset: db::AssetId = cell_id::SystemIdGenerator.generate();
        let library: db::AssetId = cell_id::SystemIdGenerator.generate();
        let adapter = blueprint_editor::BlueprintProjectAdapter::reuse_authoring();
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
