//! UI 节点选择、布局/控件增删改、剪贴板复制粘贴、事件处理器绑定与资源作者请求。

use super::*;

impl ProjectController {
    pub fn ui_clear_selection(&mut self) -> ProjectControllerOutcome {
        if self.author_surface_suspended() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 作者表面当前未激活",
            );
        }
        self.ui_author.set_explicit_selection(None, Vec::new());
        outcome("已清除 UI 选择")
    }
    pub fn ui_select_node(&mut self, node: UiNodeId) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if !snapshot
            .document
            .as_ref()
            .is_some_and(|d| d.nodes.contains_key(&node))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 节点不属于当前文档",
            );
        }
        self.ui_author
            .set_explicit_selection(Some(node), vec![node]);
        outcome("已选择 UI 节点")
    }
    pub fn ui_selected_nodes(&self) -> &[UiNodeId] {
        if self.active_ui_asset().is_some() {
            &self.ui_author.selected_nodes
        } else {
            &[]
        }
    }
    pub fn ui_select_nodes(
        &mut self,
        primary: Option<UiNodeId>,
        mut nodes: Vec<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        nodes.sort();
        nodes.dedup();
        if primary.is_some_and(|id| !nodes.contains(&id))
            || primary.is_none() != nodes.is_empty()
            || !snapshot
                .document
                .as_ref()
                .is_some_and(|doc| nodes.iter().all(|id| doc.nodes.contains_key(id)))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 选择与当前文档不一致",
            );
        }
        self.ui_author.set_explicit_selection(primary, nodes);
        outcome("已更新 UI 选择")
    }
    #[cfg(test)]
    pub(super) fn ui_node_reference(&self, node: UiNodeId) -> Option<SemanticValue> {
        Some(SemanticValue::Reference(Box::new(
            SemanticRef::document_path(
                name("ui.widget"),
                self.active_ui_asset()?.into_raw(),
                SemanticPath::new(format!("ui/widget/{node}")).ok()?,
            ),
        )))
    }
    pub fn ui_set_layouts(
        &mut self,
        edits: Vec<(UiNodeId, StoredSlot)>,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::layout_set(
            self.active_ui_asset(),
            edits,
        ))
    }
    pub fn ui_delete_nodes(&mut self, nodes: Vec<UiNodeId>) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::delete_nodes(
            self.active_ui_asset(),
            nodes,
        ))
    }
    pub(super) fn ui_apply_plan(
        &mut self,
        plan: Result<UiAuthorCommandPlan, UiAuthorPlanError>,
    ) -> ProjectControllerOutcome {
        match plan {
            Ok(plan) if self.active_ui_asset() == Some(plan.asset) => {
                self.ui_action(plan.operation, Some(plan.target), plan.arguments)
            }
            Ok(_) => scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 命令目标资源已改变",
            ),
            Err(error) => scene_controller_error(error.code, error.message),
        }
    }
    /// Existing handlers navigate without author writes; missing handlers use
    /// the same atomic owner-document behavior command as Agent authoring.
    pub fn ui_ensure_event_handler(
        &mut self,
        intent: &ui_editor_frontend::author_view::UiEventHandlerIntent,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        if snapshot.project != intent.project
            || snapshot.asset != intent.asset
            || snapshot.project_revision != intent.project_revision
            || snapshot.document_revision != intent.revision
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "事件入口的所属资源或原版本已变化",
            );
        }
        let Some(document) = &snapshot.document else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "当前 UI 作者映像尚未就绪",
            );
        };
        if document.root != intent.root
            || intent
                .target
                .is_some_and(|target| !document.nodes.contains_key(&target))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "事件入口目标不属于当前界面",
            );
        }
        if intent.action == ui_editor_frontend::author_view::UiEventHandlerAction::Ensure
            && document
                .attachment
                .as_ref()
                .is_some_and(|a| a.inline_definition().is_none())
        {
            return ProjectControllerOutcome {
                status: "读取共享事件来源".into(),
                ..Default::default()
            };
        }
        use ui_editor_frontend::author_view::UiEventHandlerAction;
        if intent.action != UiEventHandlerAction::Ensure {
            let definition = document
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition());
            let Some(definition) = definition else {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    "共享来源的事件属于蓝图库；请打开来源配置，不删除其他实例的处理器",
                );
            };
            let (target, operation, arguments) = match &intent.action {
                UiEventHandlerAction::Unbind => {
                    let Some((_, entry)) = ui_editor::behavior::event_handler_entry(
                        document,
                        &intent.host_event,
                        intent.target,
                    ) else {
                        return scene_controller_error(
                            ProjectSessionErrorCode::InvalidTarget,
                            "事件绑定已变化",
                        );
                    };
                    let slot = document.attachment.as_ref().map(|a| &a.slot).unwrap();
                    let handler = definition
                        .handlers
                        .iter()
                        .find(|h| {
                            h.entry == entry
                                && h.host_event == intent.host_event
                                && match (h.target, intent.target) {
                                    (None, None) => true,
                                    (Some(binding), Some(node)) => slot
                                        .targets
                                        .get(&binding)
                                        .is_some_and(|target| target.node() == node),
                                    _ => false,
                                }
                        })
                        .unwrap();
                    (
                        blueprint_editor::behavior::member_ref(
                            intent.asset.into_raw(),
                            definition.id,
                            "handlers",
                            handler.id,
                        ),
                        "behavior.handler_remove",
                        BTreeMap::new(),
                    )
                }
                UiEventHandlerAction::Bind(handler)
                | UiEventHandlerAction::BindEntry { event: handler, .. } => {
                    let mut args = BTreeMap::from([
                        (
                            name("behavior.host_event"),
                            SemanticValue::Text(intent.host_event.clone()),
                        ),
                        (
                            name("behavior.handler"),
                            SemanticValue::Reference(Box::new(handler.clone())),
                        ),
                    ]);
                    if let UiEventHandlerAction::BindEntry { event, entry } = &intent.action {
                        args.remove(&name("behavior.handler"));
                        args.insert(
                            name("behavior.event"),
                            SemanticValue::Reference(Box::new(event.clone())),
                        );
                        args.insert(
                            name("behavior.entry"),
                            SemanticValue::Reference(Box::new(entry.clone())),
                        );
                    }
                    if let Some(node) = intent.target {
                        args.insert(
                            name("behavior.target"),
                            SemanticValue::Reference(Box::new(SemanticRef::document_path(
                                name("ui.widget"),
                                intent.asset.into_raw(),
                                SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
                            ))),
                        );
                    }
                    (
                        blueprint_editor::behavior::behavior_owner_ref(intent.asset.into_raw()),
                        "behavior.event_handler_bind",
                        args,
                    )
                }
                UiEventHandlerAction::Ensure => unreachable!(),
            };
            return self.execute_ui_command(
                ProjectCommand::ApplySemanticAction {
                    asset: intent.asset,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target,
                        operation: name(operation),
                        arguments,
                        expected_revision: Some(intent.revision),
                        dry_run: false,
                    },
                },
                "修改 UI 事件绑定",
            );
        }
        if ui_editor::behavior::event_handler_graph(document, &intent.host_event, intent.target)
            .is_some()
        {
            return ProjectControllerOutcome {
                status: "打开已有事件处理逻辑".into(),
                ..Default::default()
            };
        }
        let mut arguments = BTreeMap::from([(
            name("behavior.host_event"),
            SemanticValue::Text(intent.host_event.clone()),
        )]);
        if let Some(target) = intent.target {
            if let Some(widget) = document.nodes.get(&target) {
                let label = match intent.host_event.as_str() {
                    "ui.activate" => "点击 Click",
                    "ui.value_changed" => "值变化 ValueChanged",
                    "ui.submitted" => "提交 Submitted",
                    _ => intent.host_event.as_str(),
                };
                let default_name = format!("{}-{}", widget.tag.to_ascii_lowercase(), widget.id);
                let widget_name = if widget.name == default_name {
                    &widget.tag
                } else {
                    &widget.name
                };
                arguments.insert(
                    name("behavior.name"),
                    SemanticValue::Text(format!("{label} ({widget_name})")),
                );
            }
            arguments.insert(
                name("behavior.target"),
                SemanticValue::Reference(Box::new(SemanticRef::document_path(
                    name("ui.widget"),
                    intent.asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{target}")).expect("UI widget path"),
                ))),
            );
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: intent.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::behavior::behavior_owner_ref(intent.asset.into_raw()),
                operation: name("behavior.event_handler_ensure"),
                arguments,
                expected_revision: Some(intent.revision),
                dry_run: false,
            },
        };
        self.execute_ui_command(command, "创建 UI 事件处理逻辑")
    }
    pub(crate) fn ui_resource_author_context(&self) -> Option<UiResourceAuthorContext> {
        self.ui_resource_author_context_result().ok().flatten()
    }
    pub(crate) fn ui_resource_author_context_result(
        &self,
    ) -> Result<Option<UiResourceAuthorContext>, ProjectSessionPortError> {
        let Some(snapshot) = self.ui_snapshot() else {
            return Ok(None);
        };
        let Some(document) = snapshot.document.as_ref() else {
            return Ok(None);
        };
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        session.authorize_asset_views(
            snapshot.project,
            &[snapshot.asset],
            snapshot.project_revision,
        )?;
        let node = self.ui_selected_node().unwrap_or(document.root);
        if !document.nodes.contains_key(&node) {
            return Ok(None);
        }
        let edit_cursor = session.author_cursor()?;
        Ok(Some(UiResourceAuthorContext {
            project: snapshot.project,
            asset: snapshot.asset,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
            session_generation: self.application_session_generation(),
            node,
            edit_cursor,
        }))
    }

    /// Source reads are independent of the run-start Draft/read gate. The
    /// formal query port still authorizes every asset and preserves this lease.
    pub(crate) fn ui_resource_author_source(
        &self,
        context: UiResourceAuthorContext,
    ) -> Result<ProjectSessionHandle, String> {
        if self.ui_resource_author_context() != Some(context) {
            return Err("UI 资源读取的作者来源已过期".into());
        }
        let session = self.session.as_ref().ok_or("项目已关闭")?;
        session
            .authorize_asset_views(context.project, &[context.asset], context.project_revision)
            .map_err(|error| error.to_string())?;
        if self.application_session_generation() != context.session_generation {
            return Err("UI 资源读取的项目或会话已变化".into());
        }
        Ok(session.clone())
    }

    pub(crate) fn apply_ui_resource_author_request(
        &mut self,
        context: UiResourceAuthorContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.ui_resource_author_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 资源组合表单来源已过期，请重新读取",
            );
        }
        let owns_target = matches!(&request.target.identity,
            cell_semantics::SemanticIdentity::DocumentPath { document, .. }
                if *document == context.asset.into_raw());
        if !owns_target
            || !matches!(
                request.operation.as_str(),
                "ui.resource_instance_create"
                    | "ui.resource_instance_rebind"
                    | "ui.constructor_property_set"
                    | "ui.public_slot_declare"
                    | "ui.public_slot_remove"
                    | "ui.slot_content_attach"
                    | "ui.slot_content_detach"
            )
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "资源组合表单操作或完整作者目标身份无效",
            );
        }
        if !self.has_project_write_access() {
            return scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "UI resource project is not writable",
            );
        }
        if self.has_pending_author_operation() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目未就绪或没有写权限");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        let Some(key) = self.ui_request_key() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI resource view is absent",
            );
        };
        #[cfg(feature = "memory-authoring-test")]
        let memory = self.ui_author.session_edits;
        #[cfg(not(feature = "memory-authoring-test"))]
        let memory = false;
        if memory && context.edit_cursor.is_none() {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI resource author cursor is absent",
            );
        }
        let source = UiResourceSubmitSource {
            context,
            session,
            key,
            guard: self.ui_author.generation.clone(),
            binding_generation: self.session_binding_generation,
            request,
            command_id: memory.then(|| cell_id::SystemIdGenerator.generate()),
            label: label.to_owned(),
        };
        self.ui_author.resource_receipt = None;
        self.ui_author.resource_pending = Some(source.clone());
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        self.dispatch_task(
            move || async move {
                let mut apply_started = false;
                #[cfg(feature = "memory-authoring-test")]
                let session_result = if memory {
                    Some(
                        async {
                            source.validate()?;
                            let prepared = source
                                .session
                                .prepare_session_edit(
                                    source.command_id.expect("frozen Session command ID"),
                                    ProjectCommand::ApplySemanticAction {
                                        asset: context.asset,
                                        request: source.request.clone(),
                                    },
                                    source.label.clone(),
                                    context.project_revision,
                                    context.edit_cursor.expect("validated full author cursor"),
                                )
                                .await?;
                            source.validate()?;
                            apply_started = true;
                            source.session.apply_prepared_session_edit(prepared).await
                        }
                        .await,
                    )
                } else {
                    None
                };
                #[cfg(feature = "memory-authoring-test")]
                if let Some(result) = session_result {
                    let delivery = match &result {
                        Ok(accepted)
                            if accepted.status
                                == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                        {
                            Some(
                                source
                                    .session
                                    .session_author_image(
                                        key.project,
                                        key.asset,
                                        context.project_revision,
                                        accepted.to,
                                        LayoutBudget::default().max_bytes as u64,
                                    )
                                    .and_then(|image| {
                                        if image.project != key.project
                                            || image.asset != key.asset
                                            || image.published_revision != context.project_revision
                                            || image.cursor != accepted.to
                                        {
                                            return Err(failure(
                                                ProjectSessionErrorCode::InvalidTarget,
                                                "UI resource author image identity changed",
                                            ));
                                        }
                                        decode_ui_author_snapshot(
                                            key.project,
                                            key.asset,
                                            context.project_revision,
                                            image.document,
                                            Some(accepted.to),
                                        )
                                    }),
                            )
                        }
                        _ => None,
                    };
                    return ProjectTaskEvent::Ui(UiTaskEvent::ResourceEdited {
                        source: Box::new(source),
                        result: UiResourceSubmitResult::Session(result),
                        delivery,
                        apply_started,
                    });
                }
                let result = async {
                    source.validate()?;
                    let prepared = source
                        .session
                        .prepare_command(
                            ProjectCommand::ApplySemanticAction {
                                asset: context.asset,
                                request: source.request.clone(),
                            },
                            source.label.clone(),
                            context.project_revision,
                        )
                        .await?;
                    source.validate()?;
                    apply_started = true;
                    source.session.apply_prepared(prepared).await
                }
                .await;
                ProjectTaskEvent::Ui(UiTaskEvent::ResourceEdited {
                    source: Box::new(source),
                    result: UiResourceSubmitResult::Published(result),
                    delivery: None,
                    apply_started,
                })
            },
            "正在校验 UI 资源组合…".into(),
        )
    }

    pub(crate) fn ui_resource_submission_resolution(
        &self,
        context: UiResourceAuthorContext,
        request: &SemanticActionRequest,
        session: &ProjectSessionHandle,
    ) -> Option<Result<bool, String>> {
        let receipt = self.ui_author.resource_receipt.as_ref()?;
        (receipt.source.context == context
            && ProjectSessionHandle::ptr_eq(&receipt.source.session, session)
            && same_resource_request(&receipt.source.request, request))
        .then(|| receipt.resolution.clone())
    }

    pub(super) fn apply_ui_resource_submit_result(
        &mut self,
        source: UiResourceSubmitSource,
        result: UiResourceSubmitResult,
        delivery: Option<Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>>,
        apply_started: bool,
    ) -> ProjectControllerOutcome {
        let own_pending = self
            .ui_author
            .resource_pending
            .as_ref()
            .is_some_and(|pending| {
                pending.context == source.context
                    && ProjectSessionHandle::ptr_eq(&pending.session, &source.session)
                    && same_resource_request(&pending.request, &source.request)
            });
        if own_pending {
            self.ui_author.resource_pending = None;
            if self.ui_author.pending == Some(source.key) {
                self.ui_author.pending = None;
            }
        }
        let same_binding = self.session_binding_generation == source.binding_generation
            && self.application_session_generation() == source.context.session_generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source.session));
        let resolution = match &result {
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(Ok(accepted))
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                if source.command_id != Some(accepted.command_id)
                    || Some(accepted.from) != source.context.edit_cursor
                    || accepted.published_revision != source.context.project_revision
                {
                    Err("Accepted UI resource receipt does not match its frozen request".into())
                } else {
                    Ok(true)
                }
            }
            UiResourceSubmitResult::Published(Ok(result)) => {
                Ok(result.status == cell_project::ProjectCommandStatus::Applied)
            }
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(Ok(_)) => Ok(false),
            UiResourceSubmitResult::Published(Err(error)) => {
                if apply_started {
                    Err(error.to_string())
                } else {
                    Ok(false)
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(Err(error)) => {
                if apply_started {
                    Err(error.to_string())
                } else {
                    Ok(false)
                }
            }
        };
        self.ui_author.resource_receipt = Some(UiResourceSubmitReceipt {
            source: source.clone(),
            resolution,
        });
        match result {
            #[cfg(feature = "memory-authoring-test")]
            UiResourceSubmitResult::Session(result) => {
                if !same_binding {
                    if let Ok(accepted) = &result
                        && accepted.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession
                    {
                        self.record_session_accepted(
                            source.context.project,
                            source.session,
                            accepted,
                        );
                    }
                    return outcome(
                        "Original UI resource result consumed; current source was not changed",
                    );
                }
                self.apply_ui_event(UiTaskEvent::SessionEdited {
                    key: source.key,
                    session: source.session,
                    label: source.label,
                    result,
                    delivery,
                })
            }
            UiResourceSubmitResult::Published(result) => {
                if !same_binding {
                    return outcome(
                        "Original published UI resource result consumed; current source was not changed",
                    );
                }
                match result {
                    Ok(result) => self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result,
                        label: source.label,
                        effects: CommandCompletionEffects::default(),
                    }),
                    Err(error) => scene_port_outcome(error),
                }
            }
        }
    }

    #[cfg(test)]
    pub fn ui_behavior_graph(
        &self,
        host_event: &str,
        target: Option<UiNodeId>,
    ) -> Option<blueprint_editor::GraphTarget> {
        let snapshot = self.current_ui_snapshot().ok()?;
        let document = snapshot.document.as_ref()?;
        ui_editor::behavior::event_handler_graph(document, host_event, target)
    }

    pub fn ui_behavior_entry(
        &self,
        host_event: &str,
        target: Option<ui_editor::UiNodeId>,
    ) -> Option<(u64, blueprint_editor::GraphTarget, blueprint_editor::NodeId)> {
        let snapshot = self.current_ui_snapshot().ok()?;
        let document = snapshot.document.as_ref()?;
        let (graph, node) = ui_editor::behavior::event_handler_entry(document, host_event, target)?;
        Some((snapshot.document_revision, graph, node))
    }

    pub fn ui_create_widget(
        &mut self,
        tag: &str,
        parent: Option<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let kind = match tag {
            "AnchorPanel" => "anchor_panel",
            "OverlayPanel" => "overlay_panel",
            "Canvas" => "canvas",
            "Panel" => "panel",
            "VBox" => "vbox",
            "HBox" => "hbox",
            "Label" => "label",
            "Button" => "button",
            "TextInput" => "text_input",
            "Slider" => "slider",
            v => v,
        };
        self.ui_action(
            "ui.widget_create",
            parent,
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text(kind.into()))]),
        )
    }

    pub(crate) fn ui_create_widget_from_palette(
        &mut self,
        tag: &str,
        parent: UiNodeId,
    ) -> ProjectControllerOutcome {
        let result = self.ui_create_widget(tag, Some(parent));
        self.select_created_after(result)
    }

    pub(super) fn select_created_after(
        &mut self,
        result: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if result.error_code.is_none() {
            self.ui_author.select_created = self
                .ui_author
                .pending
                .map(|key| UiCreatedSelection { key, applied: None });
        }
        result
    }

    pub fn ui_clone_node(&mut self, node: UiNodeId) -> ProjectControllerOutcome {
        self.ui_action("ui.widget_clone", Some(node), BTreeMap::new())
    }
    /// Copy only the current authorized snapshot; no command or history is produced.
    pub fn ui_copy_fragment(&self, nodes: &[UiNodeId]) -> Result<String, String> {
        let snapshot = self.current_ui_snapshot().map_err(|error| error.status)?;
        let document = snapshot
            .document
            .as_ref()
            .ok_or("当前 UI 作者映像尚未就绪")?;
        cell_ui_eui::with_author_registry(|registry| {
            let budget = LayoutBudget::default();
            document
                .copy_fragment(nodes, registry, budget)
                .and_then(|fragment| fragment.encode(registry, budget))
                .map_err(|error| error.to_string())
        })
    }
    /// Parent defaults to a selected container, the primary selection's parent, or root.
    pub fn ui_paste_fragment(
        &mut self,
        payload: String,
        parent: Option<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        let Some(document) = snapshot.document.as_ref() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "当前 UI 作者映像尚未就绪",
            );
        };
        let parent = parent
            .or_else(|| {
                self.ui_selected_node().map(|selected| {
                    let container = cell_ui_eui::with_author_registry(|registry| {
                        document
                            .nodes
                            .get(&selected)
                            .and_then(|node| registry.descriptor(&node.tag))
                            .is_some_and(|descriptor| {
                                descriptor.child_policy != eui::WidgetChildPolicy::None
                            })
                    });
                    if container {
                        selected
                    } else {
                        document.parent_of(selected).unwrap_or(document.root)
                    }
                })
            })
            .unwrap_or(document.root);
        let result = self.ui_action(
            "ui.widget_paste",
            Some(parent),
            BTreeMap::from([(name("ui.fragment"), SemanticValue::Text(payload))]),
        );
        self.select_created_after(result)
    }
    pub fn ui_duplicate_nodes(&mut self, nodes: Vec<UiNodeId>) -> ProjectControllerOutcome {
        let root = self
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .map(|d| d.root);
        let result = self.ui_apply_plan(UiAuthorCommandPlan::duplicate_nodes(
            self.active_ui_asset(),
            root,
            nodes,
        ));
        self.select_created_after(result)
    }
    pub fn ui_duplicate_nodes_with_slots(
        &mut self,
        edits: Vec<(UiNodeId, StoredSlot)>,
    ) -> ProjectControllerOutcome {
        let root = self
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .map(|d| d.root);
        let result = self.ui_apply_plan(UiAuthorCommandPlan::duplicate_nodes_with_slots(
            self.active_ui_asset(),
            root,
            edits,
        ));
        self.select_created_after(result)
    }
    #[cfg(test)]
    pub fn ui_paste_node(
        &mut self,
        source: UiNodeId,
        parent: UiNodeId,
    ) -> ProjectControllerOutcome {
        let Some(source) = self.ui_node_reference(source) else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 剪贴板来源已失效",
            );
        };
        self.ui_action(
            "ui.widget_paste",
            Some(parent),
            BTreeMap::from([(name("ui.source"), source)]),
        )
    }
    pub fn ui_reorder_node(&mut self, node: UiNodeId, index: usize) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::reorder(
            self.active_ui_asset(),
            node,
            index,
        ))
    }
    pub fn ui_reparent_node(
        &mut self,
        node: UiNodeId,
        parent: UiNodeId,
        index: usize,
        reset_layout: bool,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::reparent(
            self.active_ui_asset(),
            node,
            parent,
            index,
            reset_layout,
        ))
    }
    pub fn ui_delete_selected(&mut self) -> ProjectControllerOutcome {
        self.ui_delete_nodes(self.ui_selected_nodes().to_vec())
    }

    pub fn ui_set_layout(&mut self, slot: StoredSlot) -> ProjectControllerOutcome {
        let Some(node) = self.ui_selected_node() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择 UI 节点",
            );
        };
        let value = match ui_editor::UiProjectAdapter::slot_value(&slot) {
            Ok(value) => value,
            Err(e) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    e.to_string(),
                );
            }
        };
        self.ui_action(
            "ui.layout_set",
            Some(node),
            BTreeMap::from([(name("ui.slot"), value)]),
        )
    }
    pub fn ui_set_properties(
        &mut self,
        edits: Vec<ui_editor::author_commands::UiPropertyEdit>,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::properties_set(
            self.active_ui_asset(),
            edits,
        ))
    }

    pub(crate) fn ui_create_plot_curve(
        &mut self,
        context: Option<UiResourceAuthorContext>,
        curve: ui_editor::plot_authoring::PendingPlotCurve,
    ) -> ProjectControllerOutcome {
        if let Some(context) = context
            && (self.ui_resource_author_context() != Some(context) || context.node != curve.target)
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "函数目录的作者来源已变化，请重新读取",
            );
        }
        let Some(asset) = self.active_ui_asset() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "未打开 UI 资源",
            );
        };
        self.ui_apply_plan(UiAuthorCommandPlan::plot_curve_create(asset, curve))
    }
    pub fn ui_set_plot_curve(
        &mut self,
        curve: ui_editor::plot_authoring::PlotCurveBinding,
    ) -> ProjectControllerOutcome {
        let Some(asset) = self.active_ui_asset() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "未打开 UI 资源",
            );
        };
        self.ui_apply_plan(UiAuthorCommandPlan::plot_curve_set(asset, curve))
    }
    pub(crate) fn ui_set_plot_curve_from_context(
        &mut self,
        context: UiResourceAuthorContext,
        curve: ui_editor::plot_authoring::PlotCurveBinding,
    ) -> ProjectControllerOutcome {
        if self.ui_resource_author_context() != Some(context) || context.node != curve.target {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "函数目录的作者来源已变化，请重新读取",
            );
        }
        self.ui_set_plot_curve(curve)
    }

    pub fn ui_remove_plot_curve(
        &mut self,
        node: UiNodeId,
        series: ui_editor::plot_authoring::PlotSeriesId,
    ) -> ProjectControllerOutcome {
        let Some(asset) = self.active_ui_asset() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "未打开 UI 资源",
            );
        };
        self.ui_apply_plan(Ok(UiAuthorCommandPlan::plot_curve_remove(
            asset, node, series,
        )))
    }

    pub fn ui_set_property(
        &mut self,
        property: &str,
        value: SemanticValue,
    ) -> ProjectControllerOutcome {
        let Some(node) = self.ui_selected_node() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择 UI 节点",
            );
        };
        self.ui_set_node_property(node, property, value)
    }

    pub fn ui_set_node_property(
        &mut self,
        node: UiNodeId,
        property: &str,
        value: SemanticValue,
    ) -> ProjectControllerOutcome {
        self.ui_action(
            "ui.property_set",
            Some(node),
            BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text(property.into()),
                ),
                (name("ui.property_value"), value),
            ]),
        )
    }
    pub(super) fn ui_action(
        &mut self,
        operation: &str,
        node: Option<UiNodeId>,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        let Some(d) = &s.document else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "当前 UI 作者映像尚未就绪",
            );
        };
        let node = node.unwrap_or(d.root);
        if !d.nodes.contains_key(&node) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 节点不属于当前资源",
            );
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: s.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: SemanticRef::document_path(
                    name("ui.widget"),
                    s.asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{node}")).expect("UI path"),
                ),
                operation: name(operation),
                arguments,
                expected_revision: Some(s.document_revision),
                dry_run: false,
            },
        };
        self.execute_ui_command(command, "编辑 UI")
    }
    pub fn ui_save(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(UiDeferredProjection::AwaitingActivation(key)) =
            self.ui_author.deferred_projection
            && Some(key) == self.ui_request_key()
        {
            if let Err(error) = self.ensure_bound_authoring() {
                return scene_port_outcome(error);
            }
            let owner = self.ui_request_key();
            if self.ui_author.session_edits
                && owner.is_some_and(|key| {
                    self.blueprint_snapshot().is_some_and(|snapshot| {
                        snapshot.project == key.project && snapshot.asset == key.asset
                    })
                })
            {
                // The accepted graph receipt has the complete current owner lease.
                // Its existing document-save lane publishes that UI asset once;
                // the retained Layout body must not supply an old save cursor.
                return self.save_blueprint_session_edits("保存 UI");
            }
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "请切回布局更新界面后保存",
            );
        }
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };

        if !s.dirty {
            return outcome("UI 已保存");
        }
        self.execute_ui_command(
            ProjectCommand::CommitWorkingCopy {
                asset: s.asset,
                message: "Save UI layout".into(),
            },
            "保存 UI",
        )
    }
}
