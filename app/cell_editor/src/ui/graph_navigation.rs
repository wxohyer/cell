//! Graph directory is view navigation, leased to the current author projection.
use super::*;
use crate::project_controller::BlueprintAuthorSnapshot;

fn graph_key(
    snapshot: &BlueprintAuthorSnapshot,
    definition: blueprint_editor::DefinitionId,
    graph: blueprint_editor::GraphId,
) -> String {
    format!(
        "{}:{}:{:?}:{}:{:?}:{}:{}",
        snapshot.project,
        snapshot.asset,
        snapshot.project_revision,
        snapshot.document_revision,
        snapshot.graph,
        definition,
        graph
    )
}

impl CellEditor {
    pub(super) fn sync_graph_directory(&mut self) {
        let snapshot = self.project_controller.blueprint_snapshot();
        let definition = snapshot.and_then(|s| s.author_definition.as_ref());
        let mut options: Vec<_> = snapshot
            .zip(definition)
            .map(|(snapshot, definition)| {
                definition
                    .graphs
                    .iter()
                    .map(|graph| {
                        eui::SelectOption::new(
                            graph_key(snapshot, definition.id, graph.id),
                            format!(
                                "{} · {} 节点 / {} 连线",
                                graph.name,
                                graph.data.nodes.len(),
                                graph.data.connections.len()
                            ),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some((snapshot, definition)) = snapshot.zip(definition)
            && self.project_controller.can_modify_project()
            && definition.main_event_graph.is_none()
            && let blueprint_editor::GraphTarget::Definition { graph, .. } = snapshot.graph
            && blueprint_editor::main_event_graph::plan_main_event_graph_with_task_wrappers(
                definition, graph, true,
            )
            .is_ok()
        {
            options.push(eui::SelectOption::new(
                format!("normalize:{}", graph_key(snapshot, definition.id, graph)),
                "归并事件到当前图并保留任务作用域（修改作品）",
            ));
        }
        let selected = snapshot.zip(definition).and_then(|(snapshot, definition)| {
            definition
                .graphs
                .iter()
                .find(|graph| {
                    snapshot.graph
                        == blueprint_editor::GraphTarget::Definition {
                            definition: definition.id,
                            graph: graph.id,
                        }
                })
                .map(|graph| graph_key(snapshot, definition.id, graph.id))
        });
        let empty = snapshot
            .zip(definition)
            .is_some_and(|(snapshot, definition)| {
                definition.graphs.iter().any(|graph| {
                    snapshot.graph
                        == blueprint_editor::GraphTarget::Definition {
                            definition: definition.id,
                            graph: graph.id,
                        }
                        && graph.data.nodes.is_empty()
                })
            });
        let caption = format!("图目录 · {} 张图", definition.map_or(0, |d| d.graphs.len()));
        let hint = if empty {
            "当前图为空，可从图目录打开已有逻辑。"
        } else {
            "从图目录选择要查看的逻辑。"
        };
        if let Some(id) = self.declarative.output().id("blueprint-graph-select") {
            // Avoid rebuilding an open popup when the projection has not changed.
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let select = widget
                        .as_any_mut()
                        .downcast_mut::<eui::Select>()
                        .expect("graph select");
                    if select.options() != options.as_slice() {
                        select.set_option_items(options.clone());
                    }
                    select.set_value(selected.as_deref());
                    select.set_enabled(!options.is_empty());
                    select.set_show_search(true);
                });
        }
        for (name, value) in [
            ("blueprint-graph-caption", caption.as_str()),
            ("blueprint-graph-hint", hint),
        ] {
            if let Some(id) = self.declarative.output().id(name) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .expect("graph label")
                            .set_text(value);
                    });
            }
        }
    }

    pub(super) fn process_graph_directory_action(&mut self, action: &eui::UiAction) -> bool {
        if self.declarative.output().id("blueprint-graph-select") != Some(action.source) {
            return false;
        }
        if action.kind != eui::UiActionKind::SelectionChanged {
            return true;
        }
        let eui::UiActionValue::Selection {
            key: Some(eui::UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return true;
        };
        let conversion = key.strip_prefix("normalize:");
        let lookup = conversion.unwrap_or(key);
        let target = self
            .project_controller
            .blueprint_snapshot()
            .and_then(|snapshot| {
                if self.project_controller.current_project_id() != Some(snapshot.project)
                    || self
                        .project_controller
                        .active_document()
                        .map(|(asset, _)| asset)
                        != Some(snapshot.asset)
                    || !self.author_surface_is_blueprint()
                {
                    return None;
                }
                let definition = snapshot.author_definition.as_ref()?;
                definition
                    .graphs
                    .iter()
                    .find(|graph| graph_key(snapshot, definition.id, graph.id) == lookup)
                    .map(|graph| blueprint_editor::GraphTarget::Definition {
                        definition: definition.id,
                        graph: graph.id,
                    })
            });
        let Some(target) = target else {
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left = "图目录目标已变化，请重新选择".into()
            });
            return true;
        };
        self.blueprint_inspector_rows
            .cancel_focused_draft(&mut self.declarative, &self.blueprint_views);
        self.blueprint_views
            .cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        if conversion.is_some() {
            let Some(context) = self.project_controller.blueprint_edit_context() else {
                return true;
            };
            let blueprint_editor::GraphTarget::Definition { definition, graph } = target else {
                return true;
            };
            let request = cell_semantics::SemanticActionRequest {
                request_id: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
                target: blueprint_editor::behavior::definition_ref(
                    context.asset.into_raw(),
                    definition,
                ),
                operation: "behavior.main_event_graph_normalize".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([
                    (
                        "behavior.graph".parse().unwrap(),
                        cell_semantics::SemanticValue::Reference(Box::new(
                            blueprint_editor::graph_semantic_ref(
                                context.asset.into_raw(),
                                blueprint_editor::GraphTarget::Definition { definition, graph },
                            ),
                        )),
                    ),
                    (
                        "behavior.wrap_tasks".parse().unwrap(),
                        cell_semantics::SemanticValue::Bool(true),
                    ),
                ]),
                expected_revision: Some(context.document_revision),
                dry_run: false,
            };
            let outcome = self.project_controller.apply_behavior_author_request(
                context,
                request,
                "将所属资源事件归并到选定主图",
            );
            self.apply_project_outcome(outcome);
            self.refresh_scene_ui();
            return true;
        }
        self.project_controller
            .select_blueprint_graph_target(target);
        self.basic_edits.retire_view_offers();
        self.refresh_scene_ui();
        true
    }
}
