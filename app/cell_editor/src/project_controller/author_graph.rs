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
            project_definition(&behavior.definition, requested)
        }
        "cell.prefab" => {
            let document = scene_editor::PrefabProjectAdapter::new_behavior()
                .decode(bytes)
                .map_err(invalid)?;
            let behavior = document.scene.behavior.as_ref().ok_or_else(|| {
                error(ProjectSessionErrorCode::NotFound, "Prefab 尚未创建行为定义")
            })?;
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
