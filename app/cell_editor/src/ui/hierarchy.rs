//! Tree controls issue identity-bound intents; persistent changes use domain transactions.
use super::*;
use crate::hierarchy_views::{
    HierarchyAction, HierarchyCommand, HierarchyContext, HierarchyKind, HierarchyPlacement,
};
impl CellEditor {
    fn hierarchy_context(&self, kind: HierarchyKind) -> Option<HierarchyContext> {
        match kind {
            HierarchyKind::Scene => {
                let s = self.project_controller.scene_snapshot()?;
                (self.project_controller.active_scene_asset() == Some(s.scene_asset)
                    && self.project_controller.scene_error().is_none())
                .then_some(HierarchyContext {
                    project: s.project,
                    asset: s.scene_asset,
                    project_revision: s.project_revision,
                    document_revision: s.author_revision,
                })
            }
            HierarchyKind::Ui => {
                let s = self.project_controller.ui_snapshot()?;
                s.document.as_ref()?;
                Some(HierarchyContext {
                    project: s.project,
                    asset: s.asset,
                    project_revision: s.project_revision,
                    document_revision: s.document_revision,
                })
            }
            HierarchyKind::Blueprint => {
                self.project_controller
                    .blueprint_edit_context()
                    .map(|c| HierarchyContext {
                        project: c.project,
                        asset: c.asset,
                        project_revision: c.project_revision,
                        document_revision: c.document_revision,
                    })
            }
        }
    }
    pub(super) fn sync_hierarchy_trees(&mut self) {
        for (index, kind) in [
            HierarchyKind::Scene,
            HierarchyKind::Ui,
            HierarchyKind::Blueprint,
        ]
        .into_iter()
        .enumerate()
        {
            let context = self.hierarchy_context(kind);
            let mut roots = None;
            let mut selected = None;
            if let Some(context) = context {
                self.hierarchy_sources[index] = Some((context.project, context.asset));
                match kind {
                    HierarchyKind::Scene => {
                        roots = self
                            .project_controller
                            .scene_snapshot()
                            .map(|s| crate::hierarchy_views::scene_roots(&s.scene));
                        selected = self
                            .project_controller
                            .scene_selected_entity()
                            .map(|id| id.to_string());
                    }
                    HierarchyKind::Ui => {
                        roots = self
                            .project_controller
                            .ui_snapshot()
                            .and_then(|s| s.document.as_ref())
                            .map(crate::hierarchy_views::ui_roots);
                        selected = self
                            .project_controller
                            .ui_selected_node()
                            .map(|id| id.to_string());
                    }
                    HierarchyKind::Blueprint => {
                        roots = self
                            .project_controller
                            .blueprint_snapshot()
                            .map(|s| crate::hierarchy_views::blueprint_roots(&s.document));
                        selected = self
                            .project_controller
                            .blueprint_selected_node()
                            .map(|id| id.to_string());
                    }
                }
            }
            let keep = self.hierarchy_sources[index].is_some_and(|(project, asset)| {
                self.project_controller.current_project_id() == Some(project)
                    && self
                        .project_controller
                        .document_catalog()
                        .is_ok_and(|entries| entries.iter().any(|(id, _, _)| *id == asset))
            });
            if roots.is_none() && keep {
                if let Some(id) = self.hierarchy_views.tree_id(kind) {
                    roots = self.declarative.runtime().scene().with_widget(id, |w| {
                        w.as_any()
                            .downcast_ref::<eui::TreeView>()
                            .unwrap()
                            .roots()
                            .to_vec()
                    });
                }
            }
            let writable = context.is_some()
                && !self.project_controller.has_pending_operation()
                && (kind == HierarchyKind::Blueprint
                    || self.project_controller.can_modify_project());
            self.hierarchy_views.sync(
                self.declarative.runtime_mut().scene_mut(),
                kind,
                context,
                roots.unwrap_or_default(),
                selected.as_deref(),
                writable,
            );
        }
    }
    pub(super) fn process_hierarchy_actions(&mut self) -> bool {
        let actions = self.hierarchy_views.take_actions();
        let changed = !actions.is_empty();
        for action in actions {
            let (kind, context) = match &action {
                HierarchyAction::Select { kind, context, .. }
                | HierarchyAction::TreeDrop { kind, context, .. }
                | HierarchyAction::ContextCommand { kind, context, .. } => (*kind, *context),
                HierarchyAction::LocateCanvas { context, .. } => {
                    (HierarchyKind::Blueprint, *context)
                }
            };
            if self.hierarchy_context(kind) != Some(context) {
                continue;
            }
            self.inspector_owner = InspectorOwner::Editor;
            match action {
                HierarchyAction::Select { key, .. } => {
                    let outcome = match kind {
                        HierarchyKind::Scene => key
                            .and_then(|s| s.parse().ok())
                            .map(|id| self.project_controller.select_scene_entity(id)),
                        HierarchyKind::Ui => Some(match key.and_then(|s| s.parse().ok()) {
                            Some(id) => self.project_controller.ui_select_node(id),
                            None => self.project_controller.ui_clear_selection(),
                        }),
                        HierarchyKind::Blueprint => Some(
                            self.project_controller
                                .blueprint_select_node(key.and_then(|s| s.parse().ok())),
                        ),
                    };
                    if let Some(outcome) = outcome {
                        self.apply_project_outcome(outcome);
                    }
                }
                HierarchyAction::LocateCanvas { key, point, .. } => {
                    if self.editor_area_visible()
                        && self
                            .editor_documents
                            .canvas_point_available(&self.declarative, point)
                        && self.blueprint_views.canvas_hit(point).is_some()
                    {
                        if let Ok(node) = key.parse() {
                            if self
                                .blueprint_views
                                .focus_node(self.declarative.runtime_mut().scene_mut(), node)
                            {
                                let outcome =
                                    self.project_controller.blueprint_select_node(Some(node));
                                self.apply_project_outcome(outcome);
                            }
                        }
                    }
                }
                HierarchyAction::ContextCommand { key, command, .. } => {
                    self.process_hierarchy_context_command(kind, &key, command);
                }
                HierarchyAction::TreeDrop {
                    source,
                    target,
                    placement,
                    ..
                } => {
                    if source == target {
                        continue;
                    }
                    let result = match kind {
                        HierarchyKind::Ui => self.ui_tree_drop(&source, &target, placement),
                        HierarchyKind::Scene => self.scene_tree_drop(&source, &target, placement),
                        HierarchyKind::Blueprint => None,
                    };
                    if let Some(result) = result {
                        self.apply_project_outcome(result);
                    }
                }
            }
        }
        changed
    }
    fn process_hierarchy_context_command(
        &mut self,
        kind: HierarchyKind,
        key: &str,
        command: HierarchyCommand,
    ) {
        match (kind, command) {
            (HierarchyKind::Ui, HierarchyCommand::Copy) => {
                if let Ok(node) = key.parse() {
                    let outcome = self.project_controller.ui_clone_node(node);
                    self.apply_project_outcome(outcome);
                }
            }
            (HierarchyKind::Ui, HierarchyCommand::Cut | HierarchyCommand::Delete) => {
                if let Ok(node) = key.parse() {
                    let outcome = self.project_controller.ui_delete_nodes(vec![node]);
                    self.apply_project_outcome(outcome);
                }
            }
            (HierarchyKind::Scene, HierarchyCommand::Cut | HierarchyCommand::Delete) => {
                if let Ok(entity) = key.parse() {
                    let selection = self.project_controller.select_scene_entity(entity);
                    self.apply_project_outcome(selection);
                    let deletion = self.project_controller.scene_delete_entity();
                    self.apply_project_outcome(deletion);
                }
            }
            (HierarchyKind::Blueprint, HierarchyCommand::Cut | HierarchyCommand::Delete) => {
                if let Ok(node) = key.parse() {
                    if let Some(context) = self.project_controller.blueprint_edit_context() {
                        self.apply_blueprint_action(
                            crate::blueprint_actions::BlueprintEditAction {
                                context,
                                kind: crate::blueprint_actions::BlueprintEditKind::Delete { node },
                            },
                        );
                    }
                }
            }
            (_, HierarchyCommand::Rename) => {
                self.with_workbench_mut(|workbench| {
                    workbench.chrome_mut().status_left =
                        "已选中节点，请在右侧 Inspector 修改名称".into();
                });
                match kind {
                    HierarchyKind::Ui => {
                        if let Ok(node) = key.parse() {
                            let outcome = self.project_controller.ui_select_node(node);
                            self.apply_project_outcome(outcome);
                        }
                    }
                    HierarchyKind::Scene => {
                        if let Ok(entity) = key.parse() {
                            let outcome = self.project_controller.select_scene_entity(entity);
                            self.apply_project_outcome(outcome);
                        }
                    }
                    HierarchyKind::Blueprint => {
                        if let Ok(node) = key.parse() {
                            let outcome = self.project_controller.blueprint_select_node(Some(node));
                            self.apply_project_outcome(outcome);
                        }
                    }
                }
            }
            (HierarchyKind::Scene | HierarchyKind::Blueprint, HierarchyCommand::Copy) => {
                self.with_workbench_mut(|workbench| {
                    workbench.chrome_mut().status_left = "当前编辑器暂不支持节点复制".into();
                });
            }
        }
    }
    fn ui_tree_drop(
        &mut self,
        source: &str,
        target: &str,
        placement: HierarchyPlacement,
    ) -> Option<ProjectControllerOutcome> {
        let source: ui_editor::UiNodeId = source.parse().ok()?;
        let target: ui_editor::UiNodeId = target.parse().ok()?;
        let doc = self.project_controller.ui_snapshot()?.document.as_ref()?;
        if source == doc.root {
            return Some(crate::scene_ui::status("根控件不能移动"));
        }
        let old_parent = doc.parent_of(source)?;
        let parent = if placement == HierarchyPlacement::Inside {
            target
        } else {
            doc.parent_of(target)?
        };
        let children = &doc.node(parent)?.children;
        let mut index = if placement == HierarchyPlacement::Inside {
            children.len()
        } else {
            children.iter().position(|v| v.child == target)?
                + usize::from(placement == HierarchyPlacement::After)
        };
        if old_parent == parent {
            if children.iter().position(|v| v.child == source)? < index {
                index -= 1;
            }
            Some(self.project_controller.ui_reorder_node(source, index))
        } else {
            Some(
                self.project_controller
                    .ui_reparent_node(source, parent, index, true),
            )
        }
    }
    fn scene_tree_drop(
        &mut self,
        source: &str,
        target: &str,
        placement: HierarchyPlacement,
    ) -> Option<ProjectControllerOutcome> {
        let source: cell_3d::document::SceneEntityId = source.parse().ok()?;
        let target: cell_3d::document::SceneEntityId = target.parse().ok()?;
        let doc = &self.project_controller.scene_snapshot()?.scene;
        let old_parent = doc.entities.get(&source)?.parent;
        let parent = if placement == HierarchyPlacement::Inside {
            Some(target)
        } else {
            doc.entities.get(&target)?.parent
        };
        let siblings = match parent {
            Some(id) => &doc.entities.get(&id)?.children,
            None => &doc.roots,
        };
        let mut index = if placement == HierarchyPlacement::Inside {
            siblings.len()
        } else {
            siblings.iter().position(|v| *v == target)?
                + usize::from(placement == HierarchyPlacement::After)
        };
        if old_parent == parent && siblings.iter().position(|v| *v == source)? < index {
            index -= 1;
        }
        Some(
            self.project_controller
                .scene_move_entity(source, parent, index, old_parent == parent),
        )
    }
}
