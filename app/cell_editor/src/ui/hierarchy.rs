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
            let paste_targets = context
                .filter(|_| kind == HierarchyKind::Ui)
                .map(|context| self.ui_hierarchy_paste_targets(context))
                .unwrap_or_default();
            self.hierarchy_views.sync(
                self.declarative.runtime_mut().scene_mut(),
                kind,
                context,
                roots.unwrap_or_default(),
                selected.as_deref(),
                writable,
                paste_targets,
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
                HierarchyAction::Rename { kind, context, .. } => (*kind, *context),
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
                    if command == HierarchyCommand::Rename {
                        self.hierarchy_views.begin_rename(
                            self.declarative.runtime_mut().scene_mut(),
                            kind,
                            context,
                            &key,
                        );
                    } else {
                        self.process_hierarchy_context_command(kind, &key, command);
                    }
                }
                HierarchyAction::Rename { key, name, .. } => {
                    self.hierarchy_views
                        .finish_rename(self.declarative.runtime_mut().scene_mut(), kind);
                    if name.is_empty() {
                        continue;
                    }
                    match kind {
                        HierarchyKind::Scene => {
                            if let Ok(entity) = key.parse() {
                                let outcome =
                                    self.project_controller.scene_rename_entity(entity, name);
                                self.apply_project_outcome(outcome);
                            }
                        }
                        HierarchyKind::Ui => {
                            if let Ok(node) = key.parse::<ui_editor::UiNodeId>() {
                                let selection = self.project_controller.ui_select_node(node);
                                self.apply_project_outcome(selection);
                                let outcome = self.project_controller.ui_set_property(
                                    "name",
                                    cell_semantics::SemanticValue::Text(name),
                                );
                                self.apply_project_outcome(outcome);
                            }
                        }
                        HierarchyKind::Blueprint => {
                            if let Ok(node) = key.parse() {
                                if let Some(context) =
                                    self.project_controller.blueprint_edit_context()
                                {
                                    self.apply_blueprint_action(
                                        crate::blueprint_actions::BlueprintEditAction {
                                            context,
                                            kind: crate::blueprint_actions::BlueprintEditKind::SetProperty {
                                                node,
                                                name: "blueprint.title".into(),
                                                value: cell_semantics::SemanticValue::Text(name),
                                            },
                                        },
                                    );
                                }
                            }
                        }
                    }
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
                    if let Some(context) = self.hierarchy_context(HierarchyKind::Ui) {
                        self.ui_hierarchy_clipboard = Some(UiHierarchyClipboard {
                            project: context.project,
                            asset: context.asset,
                            source: node,
                        });
                        self.with_workbench_mut(|workbench| {
                            workbench.chrome_mut().status_left = "已复制 UI 节点".into();
                        });
                    }
                }
            }
            (HierarchyKind::Ui, HierarchyCommand::Paste) => {
                if let (Ok(parent), Some(clipboard)) = (key.parse(), self.ui_hierarchy_clipboard) {
                    let outcome = self
                        .project_controller
                        .ui_paste_node(clipboard.source, parent);
                    self.apply_project_outcome(outcome);
                }
            }
            (HierarchyKind::Ui, HierarchyCommand::Cut | HierarchyCommand::Delete) => {
                if let Ok(node) = key.parse() {
                    if command == HierarchyCommand::Cut {
                        if let Some(context) = self.hierarchy_context(HierarchyKind::Ui) {
                            self.ui_hierarchy_clipboard = Some(UiHierarchyClipboard {
                                project: context.project,
                                asset: context.asset,
                                source: node,
                            });
                        }
                    }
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
            (HierarchyKind::Blueprint, HierarchyCommand::Copy) => {
                if let Ok(node) = key.parse() {
                    if let (Some(context), Some(source)) = (
                        self.project_controller.blueprint_edit_context(),
                        self.project_controller
                            .blueprint_snapshot()
                            .and_then(|snapshot| snapshot.document.node(node).cloned()),
                    ) {
                        self.apply_blueprint_action(
                            crate::blueprint_actions::BlueprintEditAction {
                                context,
                                kind: crate::blueprint_actions::BlueprintEditKind::Clone {
                                    node,
                                    position: source.position + math::Vec2::new(32., 32.),
                                },
                            },
                        );
                    }
                }
            }
            (_, HierarchyCommand::Rename) => {}
            (HierarchyKind::Scene, HierarchyCommand::Copy) => {
                if let Ok(entity) = key.parse() {
                    let outcome = self.project_controller.scene_duplicate_entity(entity);
                    self.apply_project_outcome(outcome);
                }
            }
            (_, HierarchyCommand::Paste) => {}
        }
    }

    fn ui_hierarchy_paste_targets(
        &self,
        context: HierarchyContext,
    ) -> std::collections::BTreeSet<String> {
        let Some(clipboard) = self.ui_hierarchy_clipboard else {
            return Default::default();
        };
        if clipboard.project != context.project || clipboard.asset != context.asset {
            return Default::default();
        }
        let Some(document) = self
            .project_controller
            .ui_snapshot()
            .and_then(|snapshot| snapshot.document.as_ref())
        else {
            return Default::default();
        };
        if !document.nodes.contains_key(&clipboard.source) {
            return Default::default();
        }
        let registry = eui::WidgetFactoryRegistry::default();
        document
            .nodes
            .values()
            .filter(|node| document.default_slot(node.id, &registry).is_ok())
            .map(|node| node.id.to_string())
            .collect()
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
