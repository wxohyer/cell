//! Current UI control references. View intents use the same owner-document Commands.
use super::*;
use crate::blueprint_actions::BlueprintEditContext;
use crate::hierarchy_views::{
    HierarchyContext, HierarchyReferenceTarget, UiControlReferenceOperation,
};
use blueprint_editor_frontend::blueprint_surface::{CanvasGeometry, WidgetGetterOperation};
use cell_id::IdGeneratorExt;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use ui_editor_frontend::author_view::UiAuthorSurface;

fn hierarchy_graph_context(context: BlueprintEditContext) -> HierarchyContext {
    HierarchyContext {
        project: context.project,
        asset: context.asset,
        project_revision: context.project_revision,
        document_revision: context.document_revision,
        subdocument: match context.graph {
            blueprint_editor::GraphTarget::Definition { definition, graph } => {
                Some((definition.into_raw(), graph.into_raw()))
            }
        },
    }
}
fn reference_target(geometry: CanvasGeometry) -> HierarchyReferenceTarget {
    HierarchyReferenceTarget {
        context: hierarchy_graph_context(geometry.context),
        widget: geometry.widget,
        bounds: geometry.bounds,
        origin: geometry.origin,
        scale: geometry.scale,
        lease: geometry.lease,
    }
}

impl CellEditor {
    fn current_ui_reference_geometry(&self) -> Option<CanvasGeometry> {
        if self.ui_author_surface() != Some(UiAuthorSurface::Logic)
            || !self.editor_area_visible()
            || self.ui_behavior_test_active()
            || !self.project_controller.can_modify_project()
            || self.project_controller.has_pending_operation()
            || matches!(
                self.author_start_gate(),
                super::application_run::AuthorStartGate::DraftActive
            )
        {
            return None;
        }
        let context = self.project_controller.blueprint_edit_context()?;
        let ui = self.project_controller.ui_snapshot()?;
        if ui
            .document
            .as_ref()?
            .attachment
            .as_ref()
            .is_some_and(|attachment| attachment.inline_definition().is_none())
        {
            // Shared code receives declared abstract bindings through its host Slot.
            // It must never absorb another resource's private Widget identity.
            return None;
        }
        if self.project_controller.active_document() != Some((ui.asset, EditorKind::Ui))
            || context.project != ui.project
            || context.asset != ui.asset
            || context.project_revision != ui.project_revision
            || context.document_revision != ui.document_revision
        {
            return None;
        }
        let geometry = self.blueprint_views.canvas_geometry()?;
        (geometry.context == context
            && geometry.bounds.width() > 0.
            && geometry.bounds.height() > 0.)
            .then_some(geometry)
    }
    /// Called after the author/graph and hierarchy projections have been synchronized.
    pub(super) fn sync_ui_control_reference_tools(&mut self) {
        let geometry = self.current_ui_reference_geometry();
        let source = self.hierarchy_context(crate::hierarchy_views::HierarchyKind::Ui);
        let mut controls = BTreeMap::new();
        let mut references = BTreeMap::new();
        if let Some(geometry) = geometry {
            if let Some(snapshot) = self.project_controller.ui_snapshot()
                && let Some(document) = &snapshot.document
            {
                for node in document
                    .nodes
                    .values()
                    .filter(|node| node.resource_instance.is_none())
                {
                    controls.insert(
                        node.id.to_string(),
                        (
                            ui_editor::behavior::widget_getter_supported(
                                node,
                                ::blueprint::HostOperation::UiGetValue,
                            ),
                            ui_editor::behavior::widget_getter_supported(
                                node,
                                ::blueprint::HostOperation::UiGetText,
                            ),
                        ),
                    );
                }
                let slot = document
                    .attachment
                    .as_ref()
                    .map(|attachment| &attachment.slot);
                if let Some(slot) = slot
                    && let Some(graph) = self.project_controller.blueprint_snapshot()
                {
                    for node in &graph.document.nodes {
                        if node.template != blueprint_editor::NodeTemplate::GetBinding {
                            continue;
                        }
                        if let blueprint_editor::NodeProperty::Binding(Some(binding)) =
                            node.property
                        {
                            if !graph.author_definition.as_ref().is_some_and(|definition| {
                                definition.bindings.iter().any(|declaration| {
                                    declaration.id == binding
                                        && declaration.kind
                                            == blueprint_editor::BindingKind::LocalTarget
                                })
                            }) {
                                continue;
                            }
                            let capabilities = slot
                                .targets
                                .get(&binding)
                                .and_then(|target| controls.get(&target.node().to_string()))
                                .copied()
                                .unwrap_or_default();
                            references.insert(node.id, capabilities);
                        }
                    }
                }
            }
            self.blueprint_views
                .set_widget_reference_capabilities(Some(geometry.context), references);
        } else {
            self.blueprint_views
                .set_widget_reference_capabilities(None, BTreeMap::new());
        }
        // Names and missing-reference feedback remain visible in read-only/blocked author views.
        if let Some(ui) = self.project_controller.ui_snapshot()
            && let Some(graph) = self.project_controller.blueprint_snapshot()
            && self.ui_author_surface() == Some(UiAuthorSurface::Logic)
            && ui.project == graph.project
            && ui.asset == graph.asset
            && ui.document_revision == graph.document_revision
            && let Some(document) = &ui.document
            && let Some(slot) = document
                .attachment
                .as_ref()
                .map(|attachment| &attachment.slot)
        {
            let context = BlueprintEditContext {
                project: graph.project,
                asset: graph.asset,
                graph: graph.graph,
                project_revision: graph.project_revision,
                document_revision: graph.document_revision,
            };
            let labels = graph
                .document
                .nodes
                .iter()
                .filter_map(|node| {
                    if node.template != blueprint_editor::NodeTemplate::GetBinding {
                        return None;
                    }
                    let blueprint_editor::NodeProperty::Binding(Some(binding)) = node.property
                    else {
                        return None;
                    };
                    if !graph.author_definition.as_ref().is_some_and(|definition| {
                        definition.bindings.iter().any(|declaration| {
                            declaration.id == binding
                                && declaration.kind == blueprint_editor::BindingKind::LocalTarget
                        })
                    }) {
                        return None;
                    }
                    let label = slot
                        .targets
                        .get(&binding)
                        .and_then(|target| document.nodes.get(&target.node()))
                        .map(|target| (format!("控件：{}", target.name), false))
                        .unwrap_or_else(|| ("控件未绑定 · 撤销删除可恢复".into(), true));
                    Some((node.id, label))
                })
                .collect();
            self.blueprint_views
                .set_widget_reference_labels(Some(context), labels);
        } else if let Some(context) = self.project_controller.blueprint_edit_context()
            && let Some(graph) = self.project_controller.blueprint_snapshot()
            && graph.asset == context.asset
            && graph.document_revision == context.document_revision
            && let Some(effect) = self
                .editor_documents
                .active_effect()
                .and_then(|view| view.particle_preview_asset())
        {
            // The node title is author-editable. Show the current clip separately
            // when it differs, e.g. after replacing a WAV on an existing object.
            let sounds: BTreeMap<_, _> = effect
                .sound_objects()
                .filter_map(|s| {
                    Some((
                        s.id,
                        self.project_controller.effect_sound_label(s.clip.asset)?,
                    ))
                })
                .collect();
            let labels = graph
                .document
                .nodes
                .iter()
                .filter_map(|node| {
                    let blueprint_editor::NodeProperty::Binding(Some(binding)) = node.property
                    else {
                        return None;
                    };
                    let cell_3d::effects::EffectBehaviorTarget::Sound { id } =
                        graph.effect_targets.get(&binding)?
                    else {
                        return None;
                    };
                    let name = *sounds.get(id)?;
                    (node.title != name).then(|| (node.id, (format!("声音：{name}"), false)))
                })
                .collect();
            self.blueprint_views
                .set_widget_reference_labels(Some(context), labels);
        } else {
            self.blueprint_views
                .set_widget_reference_labels(None, BTreeMap::new());
        }
        self.hierarchy_views.set_control_reference_target(
            self.declarative.runtime_mut().scene_mut(),
            source,
            geometry.map(reference_target),
            controls,
        );
    }

    pub(super) fn apply_ui_control_reference(
        &mut self,
        source: HierarchyContext,
        key: String,
        target: HierarchyReferenceTarget,
        point: Option<Vec2>,
        operation: UiControlReferenceOperation,
    ) {
        let result = (|| -> Result<ProjectControllerOutcome, String> {
            if self.hierarchy_context(crate::hierarchy_views::HierarchyKind::Ui) != Some(source) {
                return Err("控件来源已过期，请从当前界面重新添加".into());
            }
            let geometry = self
                .current_ui_reference_geometry()
                .ok_or("请在当前界面的可编辑内嵌逻辑中添加控件引用")?;
            if reference_target(geometry) != target
                || source.project != target.context.project
                || source.asset != target.context.asset
            {
                return Err("控件和蓝图不属于同一界面，或落点视图已变化".into());
            }
            let point = point.unwrap_or((geometry.bounds.min + geometry.bounds.max) * 0.5);
            if !self
                .editor_documents
                .canvas_point_available(&self.declarative, point)
                || self
                    .declarative
                    .runtime()
                    .scene()
                    .overlay_manager()
                    .topmost_blocking(point)
                    .is_some()
            {
                return Err("蓝图画布被遮挡，请关闭弹层后重新添加".into());
            }
            let position = geometry
                .screen_to_document(point)
                .ok_or("请将控件放到当前蓝图画布内")?;
            let id: ui_editor::UiNodeId = key.parse().map_err(|_| "控件身份无效")?;
            let document = self
                .project_controller
                .ui_snapshot()
                .and_then(|snapshot| snapshot.document.as_ref())
                .ok_or("当前界面尚未就绪")?;
            let node = document.nodes.get(&id).ok_or("控件已被删除")?;
            if node.resource_instance.is_some() {
                return Err("资源实例的私有控件不能作为当前界面的控件引用".into());
            }
            let semantic_target = ui_editor::widget_ref(source.asset, id);
            let context = geometry.context;
            if operation == UiControlReferenceOperation::Reference {
                let name = format!("{} · {}", node.name, node.tag);
                if !self
                    .project_controller
                    .blueprint_snapshot()
                    .is_some_and(|snapshot| {
                        snapshot.spatial_local_choices.iter().any(|choice| {
                            choice.reference == semantic_target && choice.label == name
                        })
                    })
                {
                    return Err("局部引用选择已过期或不可编辑".into());
                }
                // Use the same owner-document behavior command as Agent/getter
                // authoring, including the controller's formal Session route.
                // The retired spatial helper still has a durable-only path;
                // UI control references must not publish or force-save Root.
                return Ok(self.project_controller.apply_behavior_author_request(
                    context,
                    SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: blueprint_editor::graph_semantic_ref(
                            context.asset.into_raw(),
                            context.graph,
                        ),
                        operation: "behavior.local_reference_create".parse().unwrap(),
                        arguments: BTreeMap::from([
                            ("behavior.name".parse().unwrap(), SemanticValue::Text(name)),
                            (
                                "behavior.target".parse().unwrap(),
                                SemanticValue::Reference(Box::new(semantic_target)),
                            ),
                            (
                                "blueprint.position_x".parse().unwrap(),
                                SemanticValue::Number(f64::from(position.x)),
                            ),
                            (
                                "blueprint.position_y".parse().unwrap(),
                                SemanticValue::Number(f64::from(position.y)),
                            ),
                        ]),
                        expected_revision: Some(context.document_revision),
                        dry_run: false,
                    },
                    "添加局部目标引用",
                ));
            }
            let host_operation = if operation == UiControlReferenceOperation::GetValue {
                ::blueprint::HostOperation::UiGetValue
            } else {
                ::blueprint::HostOperation::UiGetText
            };
            if !ui_editor::behavior::widget_getter_supported(node, host_operation) {
                return Err("此控件不支持该读取，密码值与私有资源控件不可读取".into());
            }
            let mut arguments = BTreeMap::from([
                (
                    "behavior.operation".parse().unwrap(),
                    SemanticValue::Text(host_operation.identifier().into()),
                ),
                (
                    "behavior.target".parse().unwrap(),
                    SemanticValue::Reference(Box::new(semantic_target)),
                ),
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(f64::from(position.x)),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(f64::from(position.y)),
                ),
            ]);
            Ok(self.project_controller.apply_behavior_author_request(
                context,
                SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: blueprint_editor::graph_semantic_ref(
                        context.asset.into_raw(),
                        context.graph,
                    ),
                    operation: "behavior.host_node_create".parse().unwrap(),
                    arguments: std::mem::take(&mut arguments),
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                },
                "添加控件读取",
            ))
        })();
        match result {
            Ok(outcome) => self.apply_project_outcome(outcome),
            Err(error) => self.apply_editor_warning(error),
        }
    }

    /// Called once by the shell after the retained node menus have issued their intents.
    pub(super) fn process_ui_widget_getter_requests(&mut self) -> bool {
        let requests = self.blueprint_views.take_widget_getter_requests();
        let changed = !requests.is_empty();
        for request in requests {
            let result = (|| -> Result<ProjectControllerOutcome, String> {
                let geometry = self
                    .current_ui_reference_geometry()
                    .ok_or("当前控件引用不在可编辑界面逻辑中")?;
                if geometry.context != request.context || geometry != request.geometry {
                    return Err("控件引用菜单已过期，请重新打开".into());
                }
                let graph = self
                    .project_controller
                    .blueprint_snapshot()
                    .ok_or("蓝图尚未就绪")?;
                let node = graph
                    .document
                    .node(request.node)
                    .ok_or("控件引用节点已被删除")?;
                let blueprint_editor::NodeProperty::Binding(Some(binding)) = node.property else {
                    return Err("此节点不是有效控件引用".into());
                };
                if node.template != blueprint_editor::NodeTemplate::GetBinding {
                    return Err("此节点不是控件引用".into());
                }
                let blueprint_editor::GraphTarget::Definition { definition, .. } =
                    request.context.graph;
                let operation = if request.operation == WidgetGetterOperation::Value {
                    "ui.get_value"
                } else {
                    "ui.get_text"
                };
                let position = node.position + Vec2::new(node.size.x + 60., 0.);
                Ok(self.project_controller.apply_behavior_author_request(
                    request.context,
                    SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: blueprint_editor::graph_semantic_ref(
                            request.context.asset.into_raw(),
                            request.context.graph,
                        ),
                        operation: "behavior.host_node_create".parse().unwrap(),
                        arguments: BTreeMap::from([
                            (
                                "behavior.operation".parse().unwrap(),
                                SemanticValue::Text(operation.into()),
                            ),
                            (
                                "behavior.binding".parse().unwrap(),
                                SemanticValue::Reference(Box::new(
                                    blueprint_editor::behavior::member_ref(
                                        request.context.asset.into_raw(),
                                        definition,
                                        "bindings",
                                        binding,
                                    ),
                                )),
                            ),
                            (
                                "behavior.source_node".parse().unwrap(),
                                SemanticValue::Reference(Box::new(
                                    blueprint_editor::node_semantic_ref(
                                        request.context.asset.into_raw(),
                                        request.context.graph,
                                        request.node,
                                    ),
                                )),
                            ),
                            (
                                "blueprint.position_x".parse().unwrap(),
                                SemanticValue::Number(f64::from(position.x)),
                            ),
                            (
                                "blueprint.position_y".parse().unwrap(),
                                SemanticValue::Number(f64::from(position.y)),
                            ),
                        ]),
                        expected_revision: Some(request.context.document_revision),
                        dry_run: false,
                    },
                    "从控件引用添加读取",
                ))
            })();
            match result {
                Ok(outcome) => self.apply_project_outcome(outcome),
                Err(error) => self.apply_editor_warning(error),
            }
        }
        changed
    }
}

#[cfg(all(test, unix, not(target_arch = "wasm32")))]
#[path = "ui_control_refs_tests.rs"]
mod tests;
