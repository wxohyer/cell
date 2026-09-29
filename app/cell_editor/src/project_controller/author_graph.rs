//! Disposable graph projections read from the complete owning author document.
//! This module never encodes or publishes an asset.
use blueprint_editor::{BlueprintDefinition, BlueprintEditor, DefinitionLimits, GraphTarget};
use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};
use std::sync::Arc;
pub(super) struct AuthorGraphProjection {
    pub graph: GraphTarget,
    pub editor: BlueprintEditor,
    pub definition: Option<Arc<BlueprintDefinition>>,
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
        "cell.blueprint" => {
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
            })
        }
        "cell.ui" => {
            let document = ui_editor::UiProjectAdapter::layout_authoring()
                .decode_layout(bytes)
                .map_err(invalid)?;
            let behavior = document
                .behavior
                .as_ref()
                .ok_or_else(|| error(ProjectSessionErrorCode::NotFound, "UI 尚未创建行为定义"))?;
            project_definition(&behavior.definition, requested)
        }
        "cell.scene" => {
            let document = scene_editor::SceneProjectAdapter::new_behavior()
                .decode(bytes)
                .map_err(invalid)?;
            let behavior = document.behavior.as_ref().ok_or_else(|| {
                error(ProjectSessionErrorCode::NotFound, "Scene 尚未创建行为定义")
            })?;
            let requested = requested.or_else(|| {
                behavior
                    .definition
                    .handlers
                    .iter()
                    .find(|handler| handler.host_event == "scene.ready" && handler.target.is_none())
                    .map(|handler| GraphTarget::Definition {
                        definition: behavior.definition.id,
                        graph: handler.graph,
                    })
            });
            project_definition(&behavior.definition, requested)
        }
        "cell.prefab" => {
            let document = scene_editor::PrefabProjectAdapter::new_behavior()
                .decode(bytes)
                .map_err(invalid)?;
            let behavior = document.scene.behavior.as_ref().ok_or_else(|| {
                error(ProjectSessionErrorCode::NotFound, "Prefab 尚未创建行为定义")
            })?;
            let requested = requested.or_else(|| {
                behavior
                    .definition
                    .handlers
                    .iter()
                    .find(|handler| {
                        handler.host_event == "prefab.ready" && handler.target.is_none()
                    })
                    .map(|handler| GraphTarget::Definition {
                        definition: behavior.definition.id,
                        graph: handler.graph,
                    })
            });
            project_definition(&behavior.definition, requested)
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
    let graph =
        match requested {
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
            None => definition.graphs.first().map(|g| g.id).ok_or_else(|| {
                error(ProjectSessionErrorCode::NotFound, "行为定义没有可打开的图")
            })?,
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
    })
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
