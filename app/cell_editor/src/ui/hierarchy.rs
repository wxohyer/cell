//! Tree controls issue identity-bound intents; persistent changes use domain transactions.
use super::*;
use crate::hierarchy_views::{
    HierarchyAction, HierarchyContext, HierarchyFrame, HierarchyKind, HierarchyPlacement,
};
impl CellEditor {
    pub(super) fn sync_model_hierarchy(&mut self) {
        let scene = self.declarative.runtime_mut().scene_mut();
        if let Some(model) = self.editor_documents.active_model_mut() {
            self.model_hierarchy.sync(
                scene,
                model.hierarchy_model(),
                model.hierarchy_state(),
                model.hierarchy_empty_status(),
            );
        } else {
            self.model_hierarchy
                .sync(scene, None, &Default::default(), "打开模型以查看节点层级");
        }
    }

    pub(super) fn handle_model_hierarchy_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(intent) = self
            .model_hierarchy
            .action(self.declarative.runtime().scene(), action)
        else {
            return false;
        };
        let Some((asset, EditorKind::Model)) = self.project_controller.active_document() else {
            return false;
        };
        let Some(model) = self.editor_documents.active_model_mut() else {
            return false;
        };
        let visibility = matches!(
            intent,
            asset_preview::model_hierarchy::ModelHierarchyAction::ToggleVisibility(_)
        );
        let select = matches!(
            intent,
            asset_preview::model_hierarchy::ModelHierarchyAction::Select(_)
        );
        if model.handle_hierarchy_action(intent) {
            if visibility {
                model.sync(
                    &mut self.declarative,
                    &mut self.project_controller,
                    asset,
                    true,
                );
            }
            if select
                && model.control_state().tab == asset_preview::model_controls::ControlTab::Material
            {
                self.reveal_model_controls();
            }
            self.sync_model_hierarchy();
            self.sync_model_controls();
        }
        true
    }

    pub(super) fn hierarchy_context(&self, kind: HierarchyKind) -> Option<HierarchyContext> {
        match kind {
            HierarchyKind::Scene => {
                if self.author_surface_is_blueprint() {
                    return None;
                }
                let s = self.project_controller.scene_snapshot()?;
                (self.project_controller.active_scene_asset() == Some(s.scene_asset)
                    && self.project_controller.scene_error().is_none())
                .then_some(HierarchyContext {
                    subdocument: None,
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
                    subdocument: None,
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
                        subdocument: match c.graph {
                            blueprint_editor::GraphTarget::Definition { definition, graph } => {
                                Some((definition.into_raw(), graph.into_raw()))
                            }
                        },
                        project: c.project,
                        asset: c.asset,
                        project_revision: c.project_revision,
                        document_revision: c.document_revision,
                    })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HierarchyTreeCacheKey {
    Full {
        context: HierarchyContext,
        tree_id: eui::WidgetId,
        snapshot_ptr: usize,
        writable: bool,
    },
    /// 蓝图层级树只随图身份和结构版本号变化，纯节点几何移动与写入态切换不重建树。
    Blueprint {
        project: db::ProjectId,
        asset: db::AssetId,
        subdocument: Option<(cell_id::CellId, cell_id::CellId)>,
        structure_revision: u64,
        tree_id: eui::WidgetId,
    },
}

impl CellEditor {
    fn hierarchy_snapshot_ptr(&self, kind: HierarchyKind) -> Option<usize> {
        match kind {
            HierarchyKind::Scene => self
                .project_controller
                .scene_snapshot()
                .map(|s| std::sync::Arc::as_ptr(&s.runtime) as usize),
            HierarchyKind::Ui => self
                .project_controller
                .ui_snapshot()
                .and_then(|s| s.document.as_ref())
                .map(|document| std::ptr::from_ref(document) as usize),
            HierarchyKind::Blueprint => self
                .project_controller
                .blueprint_snapshot()
                .map(|s| std::ptr::from_ref(&s.document) as usize),
        }
    }

    pub(super) fn sync_hierarchy_trees(&mut self) {
        #[cfg(feature = "allocation-diagnostics")]
        let _hierarchy_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::HIERARCHY_REFRESH);
        for (index, kind) in [
            HierarchyKind::Scene,
            HierarchyKind::Ui,
            HierarchyKind::Blueprint,
        ]
        .into_iter()
        .enumerate()
        {
            let context = self.hierarchy_context(kind);
            let writable = context.is_some()
                && !self.project_controller.has_pending_operation()
                && self.project_controller.can_modify_project();
            let mut selected = None;
            let mut selected_keys = Vec::new();
            if context.is_some() {
                match kind {
                    HierarchyKind::Scene => {
                        if self.project_controller.active_scene_asset().is_some() {
                            let selection = self.project_controller.scene_selection();
                            selected = selection.primary().map(|id| id.to_string());
                            selected_keys = selection
                                .entities()
                                .iter()
                                .map(|id| id.to_string())
                                .collect();
                        }
                    }
                    HierarchyKind::Ui => {
                        selected = self
                            .project_controller
                            .ui_selected_node()
                            .map(|id| id.to_string());
                        selected_keys = self
                            .project_controller
                            .ui_selected_nodes()
                            .iter()
                            .map(|id| id.to_string())
                            .collect();
                    }
                    HierarchyKind::Blueprint => {
                        selected = self
                            .project_controller
                            .blueprint_selected_node()
                            .map(|id| id.to_string());
                        selected_keys = self
                            .project_controller
                            .blueprint_selected_nodes()
                            .into_iter()
                            .map(|id| id.to_string())
                            .collect();
                    }
                }
            }
            let cache_key = context.and_then(|context| {
                let tree_id = self.hierarchy_views.tree_id(kind)?;
                if kind == HierarchyKind::Blueprint {
                    Some(HierarchyTreeCacheKey::Blueprint {
                        project: context.project,
                        asset: context.asset,
                        subdocument: context.subdocument,
                        structure_revision: self.project_controller.blueprint_structure_revision(),
                        tree_id,
                    })
                } else {
                    Some(HierarchyTreeCacheKey::Full {
                        context,
                        tree_id,
                        snapshot_ptr: self.hierarchy_snapshot_ptr(kind)?,
                        writable,
                    })
                }
            });
            if cache_key.is_some() && self.hierarchy_tree_cache[index] == cache_key {
                self.hierarchy_views.sync_context_and_selection(
                    self.declarative.runtime_mut().scene_mut(),
                    kind,
                    context,
                    writable,
                    &selected_keys,
                    selected.as_deref(),
                );
                continue;
            }
            let mut roots = None;
            if let Some(context) = context {
                self.hierarchy_sources[index] = Some((context.project, context.asset));
                match kind {
                    HierarchyKind::Scene => {
                        roots = self
                            .project_controller
                            .scene_snapshot()
                            .map(|s| scene_editor_frontend::hierarchy::roots(&s.scene));
                    }
                    HierarchyKind::Ui => {
                        roots = self
                            .project_controller
                            .ui_snapshot()
                            .and_then(|s| s.document.as_ref())
                            .map(|document| {
                                #[cfg(feature = "allocation-diagnostics")]
                                let _roots_phase = crate::allocation_diagnostics::stage(
                                    crate::allocation_diagnostics::HIERARCHY_ROOTS,
                                );
                                ui_editor_frontend::hierarchy::roots(document)
                            });
                    }
                    HierarchyKind::Blueprint => {
                        roots = self.project_controller.blueprint_snapshot().map(|s| {
                            let blueprint_editor::GraphTarget::Definition { graph, .. } = s.graph;
                            blueprint_editor_frontend::hierarchy::canvas_roots_for_graph(
                                &s.document,
                                s.author_definition.as_deref(),
                                Some(graph),
                            )
                        });
                    }
                }
            }
            // 蓝图只认当前作者快照；BusySuspended 不提供可核验的编辑上下文。
            // 其他面板也仅在确实缺根时才查目录，避免每次投影都复制整个目录。
            if roots.is_none()
                && kind != HierarchyKind::Blueprint
                && self.hierarchy_sources[index].is_some_and(|(project, asset)| {
                    self.project_controller.current_project_id() == Some(project)
                        && self
                            .project_controller
                            .document_catalog()
                            .is_ok_and(|entries| entries.iter().any(|(id, _, _)| *id == asset))
                })
                && let Some(id) = self.hierarchy_views.tree_id(kind)
            {
                roots = self.declarative.runtime().scene().with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::TreeView>()
                        .unwrap()
                        .roots()
                        .to_vec()
                });
            }
            let paste_targets = {
                #[cfg(feature = "allocation-diagnostics")]
                let _keys_phase = crate::allocation_diagnostics::stage(
                    crate::allocation_diagnostics::HIERARCHY_KEYS,
                );
                roots
                    .as_ref()
                    .map(|roots| hierarchy_keys(roots))
                    .unwrap_or_default()
            };
            #[cfg(feature = "allocation-diagnostics")]
            let _reconcile_phase = crate::allocation_diagnostics::stage(
                crate::allocation_diagnostics::HIERARCHY_RECONCILE,
            );
            self.hierarchy_views.sync_selection(
                self.declarative.runtime_mut().scene_mut(),
                HierarchyFrame {
                    kind,
                    context,
                    roots: roots.unwrap_or_default(),
                    writable,
                    paste_targets,
                },
                &selected_keys,
                selected.as_deref(),
            );
            if kind == HierarchyKind::Blueprint {
                let mut copy = std::collections::BTreeMap::new();
                let mut duplicate = std::collections::BTreeMap::new();
                if self.project_controller.standalone_blueprint_document()
                    && let Some(snapshot) = self.project_controller.blueprint_snapshot()
                {
                    for node in &snapshot.document.nodes {
                        if !blueprint_editor::can_copy_fragment_node(node) {
                            copy.insert(node.id.to_string(), "节点依赖当前图".into());
                            if !blueprint_editor::can_duplicate_node(node) {
                                duplicate.insert(node.id.to_string(), "不支持生成副本".into());
                            }
                        }
                    }
                }
                let scene = self.declarative.runtime_mut().scene_mut();
                self.hierarchy_views
                    .set_copy_disabled_reasons(scene, kind, context, copy);
                self.hierarchy_views
                    .set_duplicate_disabled_reasons(scene, kind, context, duplicate);
            }
            self.hierarchy_tree_cache[index] = cache_key;
            #[cfg(test)]
            {
                self.hierarchy_tree_rebuilds[index] += 1;
            }
        }
        self.sync_ui_control_reference_tools();
    }
    pub(super) fn process_hierarchy_actions(&mut self) -> bool {
        let actions = self.hierarchy_views.take_actions();
        let changed = !actions.is_empty();
        for action in actions {
            let (kind, context) = match &action {
                HierarchyAction::Select { kind, context, .. }
                | HierarchyAction::SelectMany { kind, context, .. }
                | HierarchyAction::TreeDrop { kind, context, .. }
                | HierarchyAction::ContextCommand { kind, context, .. }
                | HierarchyAction::Rename { kind, context, .. }
                | HierarchyAction::ToggleVisibility { kind, context, .. }
                | HierarchyAction::Activate { kind, context, .. } => (*kind, *context),
                HierarchyAction::LocateCanvas { context, .. } => {
                    (HierarchyKind::Blueprint, *context)
                }
                HierarchyAction::UiControlReference { context, .. } => {
                    (HierarchyKind::Ui, *context)
                }
            };
            if self.hierarchy_context(kind) != Some(context) {
                continue;
            }
            self.inspector_owner = InspectorOwner::Editor;
            match action {
                HierarchyAction::UiControlReference {
                    context,
                    key,
                    target,
                    point,
                    operation,
                } => {
                    self.apply_ui_control_reference(context, key, target, point, operation);
                }
                HierarchyAction::Select { key, .. } => {
                    let selected_ui_node = (kind == HierarchyKind::Ui)
                        .then(|| {
                            key.as_deref()
                                .and_then(|s| s.parse::<ui_editor::UiNodeId>().ok())
                        })
                        .flatten();
                    let selected_blueprint_node = (kind == HierarchyKind::Blueprint)
                        .then(|| {
                            key.as_deref()
                                .and_then(|s| s.parse::<blueprint_editor::NodeId>().ok())
                        })
                        .flatten();
                    let selected_nonempty = match kind {
                        HierarchyKind::Scene => key.is_some(),
                        HierarchyKind::Ui => selected_ui_node.is_some(),
                        HierarchyKind::Blueprint => false,
                    };
                    let outcome = match kind {
                        HierarchyKind::Scene => key
                            .and_then(|s| s.parse().ok())
                            .map(|id| self.project_controller.select_scene_entity(id)),
                        HierarchyKind::Ui => Some(match key.and_then(|s| s.parse().ok()) {
                            Some(id) => self.project_controller.ui_select_node(id),
                            None => self.project_controller.ui_clear_selection(),
                        }),
                        HierarchyKind::Blueprint => {
                            self.select_blueprint_nodes_from_ui(
                                selected_blueprint_node.into_iter().collect(),
                                selected_blueprint_node,
                            );
                            None
                        }
                    };
                    if selected_nonempty {
                        self.show_blueprint_sidebar_view("properties");
                    }
                    if let Some(outcome) = outcome {
                        self.apply_project_outcome(outcome);
                    }
                    if let Some(node) = selected_ui_node {
                        self.focus_ui_node_if_outside_viewport(node);
                    }
                    if let Some(node) = selected_blueprint_node {
                        self.blueprint_views.focus_node_if_outside_viewport(
                            self.declarative.runtime_mut().scene_mut(),
                            node,
                        );
                    }
                }
                HierarchyAction::SelectMany { keys, primary, .. } => {
                    let selected_ui_node = (kind == HierarchyKind::Ui)
                        .then(|| {
                            primary
                                .as_deref()
                                .filter(|key| keys.iter().any(|k| k == key))
                                .or_else(|| keys.last().map(String::as_str))
                                .and_then(|key| key.parse::<ui_editor::UiNodeId>().ok())
                        })
                        .flatten();
                    let selected_blueprint_node = (kind == HierarchyKind::Blueprint)
                        .then(|| {
                            primary
                                .as_deref()
                                .filter(|key| keys.iter().any(|k| k == key))
                                .or_else(|| keys.last().map(String::as_str))
                                .and_then(|key| key.parse::<blueprint_editor::NodeId>().ok())
                        })
                        .flatten();
                    self.select_author_keys(kind, keys, primary);
                    if let Some(node) = selected_ui_node {
                        self.focus_ui_node_if_outside_viewport(node);
                    }
                    if let Some(node) = selected_blueprint_node {
                        self.blueprint_views.focus_node_if_outside_viewport(
                            self.declarative.runtime_mut().scene_mut(),
                            node,
                        );
                    }
                }
                HierarchyAction::LocateCanvas { key, point, .. } => {
                    if self.editor_area_visible()
                        && self
                            .editor_documents
                            .canvas_point_available(&self.declarative, point)
                        && self.blueprint_views.canvas_hit(point).is_some()
                        && let Ok(node) = key.parse()
                        && self
                            .blueprint_views
                            .focus_node(self.declarative.runtime_mut().scene_mut(), node)
                    {
                        let outcome = self.project_controller.blueprint_select_node(Some(node));
                        self.apply_project_outcome(outcome);
                    }
                }
                HierarchyAction::ContextCommand {
                    key, keys, command, ..
                } => {
                    use crate::hierarchy_views::HierarchyCommand as H;
                    let create = match command {
                        H::CreateSceneObject(create) => Some(create),
                        _ => None,
                    };
                    if kind == HierarchyKind::Scene
                        && let Some(create) = create
                    {
                        if !self.project_controller.can_modify_project()
                            || self.project_controller.has_pending_operation()
                        {
                            continue;
                        }
                        let parent = if key.is_empty() {
                            None
                        } else {
                            key.parse().ok()
                        };
                        if !key.is_empty() && parent.is_none() {
                            continue;
                        }
                        let (request, label) = scene_create::create_request(
                            create,
                            parent,
                            cell_3d::document::SceneTransform::default(),
                        );
                        self.inspector_owner = InspectorOwner::Editor;
                        let outcome = self
                            .project_controller
                            .scene_submit_edit(request, label, true);
                        self.apply_project_outcome(outcome);
                    } else {
                        self.hierarchy_basic_command(kind, &keys, &key, command);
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
                            if let Ok(node) = key.parse()
                                && let Some(context) =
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
                HierarchyAction::ToggleVisibility { key, .. } => match kind {
                    HierarchyKind::Scene => {
                        if let Ok(entity) = key.parse::<cell_3d::document::SceneEntityId>()
                            && let Some(active) = self
                                .project_controller
                                .scene_snapshot()
                                .and_then(|s| s.scene.entities.get(&entity))
                                .map(|e| e.active)
                        {
                            let outcome = self.project_controller.scene_submit_edit(
                                scene_editor::SceneEditRequest::SetEntityActive {
                                    entity,
                                    active: !active,
                                },
                                if active {
                                    "隐藏场景对象"
                                } else {
                                    "显示场景对象"
                                },
                                false,
                            );
                            self.apply_project_outcome(outcome);
                        }
                    }
                    HierarchyKind::Ui => {
                        if let Ok(node) = key.parse::<ui_editor::UiNodeId>()
                            && let Some(visible) = self
                                .project_controller
                                .ui_snapshot()
                                .and_then(|s| s.document.as_ref())
                                .and_then(|doc| doc.nodes.get(&node))
                                .map(|n| n.visible)
                        {
                            let outcome = self.project_controller.ui_set_node_property(
                                node,
                                "visible",
                                cell_semantics::SemanticValue::Bool(!visible),
                            );
                            self.apply_project_outcome(outcome);
                        }
                    }
                    HierarchyKind::Blueprint => {}
                },
                HierarchyAction::Activate { key, .. } => {
                    if kind == HierarchyKind::Scene
                        && let Ok(entity) = key.parse::<cell_3d::document::SceneEntityId>()
                    {
                        let outcome = self.project_controller.select_scene_entity(entity);
                        self.apply_project_outcome(outcome);
                        if let Err(error) = self
                            .editor_documents
                            .frame_scene_entities(&mut self.declarative, &[entity])
                        {
                            self.apply_editor_warning(error);
                        }
                    } else if kind == HierarchyKind::Ui
                        && let Ok(node) = key.parse::<ui_editor::UiNodeId>()
                    {
                        let outcome = self.project_controller.ui_select_node(node);
                        self.apply_project_outcome(outcome);
                        self.focus_ui_node_if_outside_viewport(node);
                    } else if kind == HierarchyKind::Blueprint
                        && let Ok(node) = key.parse::<blueprint_editor::NodeId>()
                    {
                        self.select_blueprint_nodes_from_ui(vec![node], Some(node));
                        self.blueprint_views.focus_node_if_outside_viewport(
                            self.declarative.runtime_mut().scene_mut(),
                            node,
                        );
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
    fn focus_ui_node_if_outside_viewport(&mut self, node: ui_editor::UiNodeId) {
        if let Some(views) = self.editor_documents.active_ui_views() {
            views.focus_node_if_outside_viewport(node);
        } else {
            self.author_views.focus_node_if_outside_viewport(node);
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
        match ui_editor_frontend::hierarchy_intent::plan_drop(doc, source, target, placement)? {
            ui_editor_frontend::hierarchy_intent::UiDropDecision::RootCannotMove => {
                Some(crate::scene_ui::warning("根控件不能移动"))
            }
            ui_editor_frontend::hierarchy_intent::UiDropDecision::Move(plan) if plan.reorder => {
                Some(
                    self.project_controller
                        .ui_reorder_node(plan.source, plan.index),
                )
            }
            ui_editor_frontend::hierarchy_intent::UiDropDecision::Move(plan) => {
                Some(self.project_controller.ui_reparent_node(
                    plan.source,
                    plan.parent,
                    plan.index,
                    true,
                ))
            }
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
        let selected = self.project_controller.scene_selected_entities();
        let doc = &self.project_controller.scene_snapshot()?.scene;
        if selected.len() > 1 && selected.contains(&source) {
            let batch = scene_editor_frontend::hierarchy_intent::plan_drop_batch(
                doc, &selected, target, placement,
            )?;
            if batch.sources.len() > 1 {
                return Some(self.project_controller.scene_move_entities(
                    batch.sources,
                    batch.parent,
                    batch.index,
                ));
            }
            let single = batch.sources[0];
            let intent = scene_editor_frontend::hierarchy_intent::plan_drop(
                doc, single, target, placement,
            )?;
            return Some(self.project_controller.scene_move_entity(
                intent.source,
                intent.parent,
                intent.index,
                intent.reorder,
            ));
        }
        let intent =
            scene_editor_frontend::hierarchy_intent::plan_drop(doc, source, target, placement)?;
        Some(self.project_controller.scene_move_entity(
            intent.source,
            intent.parent,
            intent.index,
            intent.reorder,
        ))
    }
}

fn hierarchy_keys(roots: &[eui::TreeNode]) -> std::collections::BTreeSet<String> {
    fn collect(node: &eui::TreeNode, keys: &mut std::collections::BTreeSet<String>) {
        keys.insert(node.key.clone());
        for child in &node.children {
            collect(child, keys);
        }
    }
    let mut keys = std::collections::BTreeSet::new();
    for root in roots {
        collect(root, &mut keys);
    }
    keys
}
