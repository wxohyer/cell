//! 空间就绪（Spatial Ready）事件处理器与局部目标引用创建逻辑。

use super::*;

pub(super) fn ready_command(asset: AssetId, event: &str, revision: u64) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            operation: blueprint_name("behavior.event_handler_ensure"),
            arguments: BTreeMap::from([(
                blueprint_name("behavior.host_event"),
                SemanticValue::Text(event.into()),
            )]),
            expected_revision: Some(revision),
            dry_run: false,
        },
    }
}

/// Keep the original document and view alive through prepare, apply and receipt
/// consumption. Only the view may retire after the command has been accepted.
pub(in crate::project_controller) struct DocumentSpatialSource {
    session: ProjectSessionHandle,
    baseline: cell_project::ProjectDocumentBaseline,
    binding: u64,
    guard: Arc<AtomicU64>,
    generation: u64,
    graph: Option<GraphTarget>,
    event: &'static str,
}

impl DocumentSpatialSource {
    pub(super) async fn apply(
        &self,
    ) -> Result<cell_project::ProjectCommandResult, ProjectSessionPortError> {
        let check = || {
            if self.guard.load(Ordering::Acquire) != self.generation {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::Cancelled,
                    "空间蓝图视图已切换",
                ));
            }
            Ok(())
        };
        check()?;
        let asset = self.baseline.asset();
        let command = ready_command(asset, self.event, self.baseline.document_revision());
        let documents = self.session.document_session().expect("document project");
        let plan = documents
            .prepare_document_command(
                self.baseline,
                cell_id::SystemIdGenerator.generate(),
                command,
            )
            .await?;
        check()?;
        Ok(documents
            .apply_prepared_document_command(plan)
            .await?
            .result)
    }

    fn ready_graph(&self, revision: ProjectRevision) -> Option<GraphTarget> {
        let root = self
            .session
            .document_session()?
            .current_open_document(self.baseline.asset())
            .ok()?;
        if root.baseline.project_revision() != revision {
            return None;
        }
        let scene = root
            .working
            .component(root.working.schema())?
            .downcast_ref::<cell_3d::document::SceneDocument>()?;
        let definition = scene.attachment.as_ref()?.inline_definition()?;
        let handler = definition
            .handlers
            .iter()
            .find(|handler| handler.host_event == self.event && handler.target.is_none())?;
        Some(GraphTarget::Definition {
            definition: definition.id,
            graph: handler.graph,
        })
    }
}

impl ProjectController {
    pub(super) fn document_spatial_source(
        &self,
        asset: AssetId,
        event: &'static str,
    ) -> Result<DocumentSpatialSource, ProjectSessionPortError> {
        let session = self.session.as_ref().expect("open document project");
        let baseline = session
            .document_session()
            .expect("document project")
            .current_open_document(asset)?
            .baseline;
        if Some(baseline.project_revision()) != self.document_revision
            || Some(baseline.project()) != self.current_project_id()
        {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "空间蓝图作者基线已变化",
            ));
        }
        Ok(DocumentSpatialSource {
            session: session.clone(),
            baseline,
            binding: self.session_binding_generation,
            guard: self.blueprint_author.generation.clone(),
            generation: self.blueprint_author.generation.load(Ordering::Acquire),
            graph: self.blueprint_graph_target(),
            event,
        })
    }

    pub(super) fn apply_document_spatial_ready(
        &mut self,
        source: DocumentSpatialSource,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        let current = self.session_binding_generation == source.binding
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source.session))
            && Arc::ptr_eq(&self.blueprint_author.generation, &source.guard)
            && source.guard.load(Ordering::Acquire) == source.generation
            && self.blueprint_key()
                == Some((
                    source.baseline.project(),
                    source.baseline.asset(),
                    source.baseline.project_revision().value(),
                    source.graph,
                ));
        if !current {
            if let Ok(receipt) = result {
                self.confirm_consumed_document_result(source.session, receipt);
            }
            return outcome("原空间蓝图操作已结束");
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => return scene_port_outcome(error),
        };
        let selected = matches!(
            result.status,
            ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Validated
        )
        .then(|| source.ready_graph(result.revision))
        .flatten();
        let outcome = self.apply_task_event(ProjectTaskEvent::CommandCompleted {
            result,
            label: "创建所属资源就绪逻辑".into(),
            effects: CommandCompletionEffects::default(),
        });
        if let Some(graph) = selected {
            self.select_blueprint_graph_target(graph);
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn freeze_spatial_ready_source(
        &self,
        asset: AssetId,
        kind: EditorKind,
    ) -> Result<SpatialReadySource, ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            blueprint_failure(
                ProjectSessionErrorCode::NotFound,
                "Spatial project is closed",
            )
        })?;
        let published = self.document_revision.ok_or_else(|| {
            blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "Spatial revision is absent",
            )
        })?;
        let project = session.manifest().project_id;
        let catalog = session.current_catalog()?;
        let expected_kind = match kind {
            EditorKind::Scene => db::AssetKind::Scene,
            EditorKind::Prefab => db::AssetKind::Prefab,
            EditorKind::Ui => db::AssetKind::Custom("ui".into()),
            EditorKind::Effect => db::AssetKind::Custom("cell.effect".into()),
            _ => {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::InvalidTarget,
                    "资源没有所属蓝图",
                ));
            }
        };
        if self.active_document() != Some((asset, kind))
            || catalog.project_id != project
            || catalog
                .assets
                .get(&asset)
                .is_none_or(|record| record.kind != expected_kind)
        {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::InvalidTarget,
                "Spatial owner identity or kind changed",
            ));
        }
        let source = SpatialReadySource {
            session: session.clone(),
            binding_generation: self.session_binding_generation,
            view_generation: self.blueprint_author.generation.load(Ordering::Acquire),
            view_guard: self.blueprint_author.generation.clone(),
            project,
            asset,
            kind,
            graph: self.blueprint_graph_target(),
            published,
            cursor: session.edit_cursor()?,
            command_id: cell_id::SystemIdGenerator.generate(),
            initialize_empty: false,
        };
        source.validate_before_apply()?;
        Ok(source)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn spatial_ready_source_is_current(&self, source: &SpatialReadySource) -> bool {
        self.session_binding_generation == source.binding_generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &source.session))
            && Arc::ptr_eq(&self.blueprint_author.generation, &source.view_guard)
            && source.view_guard.load(Ordering::Acquire) == source.view_generation
            && self.current_project_id() == Some(source.project)
            && self.active_document() == Some((source.asset, source.kind))
            && self.blueprint_key() == Some(source.key())
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn apply_spatial_ready_completion(
        &mut self,
        completion: SpatialReadyCompletion,
    ) -> ProjectControllerOutcome {
        let SpatialReadyCompletion {
            source,
            result,
            delivery,
        } = completion;
        if self.blueprint_author.spatial_pending == Some(source.command_id) {
            self.blueprint_author.spatial_pending = None;
            self.blueprint_author.pending_edit = false;
        }
        let accepted = match result {
            Ok(accepted)
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                accepted
            }
            Ok(result) => {
                if !self.spatial_ready_source_is_current(&source) {
                    return outcome("Original spatial command was not accepted");
                }
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    format!(
                        "Spatial command was not accepted: {:?}: {:?}",
                        result.status, result.diagnostics
                    ),
                );
            }
            Err(error) => {
                if !self.spatial_ready_source_is_current(&source) {
                    return outcome("Original spatial source retired; no current view was changed");
                }
                return scene_port_outcome(error);
            }
        };
        // Recovery owns the original accepted result even if its display lease retired.
        self.record_session_accepted(source.project, source.session.clone(), &accepted);
        if !self.spatial_ready_source_is_current(&source)
            || accepted.command_id != source.command_id
            || accepted.from != source.cursor
            || accepted.published_revision != source.published
            || source.session.author_cursor().ok().flatten() != Some(accepted.to)
        {
            return outcome("Original spatial command accepted; current display was not changed");
        }
        self.model.can_undo = accepted.history.can_undo;
        self.model.can_redo = accepted.history.can_redo;
        if let Some(item) = self
            .model
            .items
            .iter_mut()
            .find(|item| item.key == source.asset.to_string())
        {
            item.state = eui_components::ProjectExplorerItemState::Dirty;
        }
        if source.kind == EditorKind::Ui {
            self.invalidate_ui_snapshot();
        } else if source.kind == EditorKind::Effect {
            self.invalidate_effect_author_projection();
        } else {
            self.invalidate_scene_snapshot();
        }
        match delivery {
            Some(Ok(snapshot))
                if snapshot.project == source.project
                    && snapshot.asset == source.asset
                    && snapshot.project_revision == source.published
                    && snapshot.edit_cursor == Some(accepted.to) =>
            {
                self.blueprint_author
                    .graph_targets
                    .insert((source.project, source.asset), snapshot.graph);
                let key = (
                    source.project,
                    source.asset,
                    source.published.value(),
                    Some(snapshot.graph),
                );
                let loaded = self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                    key,
                    session: Some(source.session),
                    cursor: Some(accepted.to),
                    result: Ok(snapshot),
                });
                ProjectControllerOutcome {
                    model_changed: true,
                    ..loaded
                }
            }
            _ => {
                self.blueprint_author.attempted = None;
                self.blueprint_author.error =
                    Some("Spatial command accepted; projection needs an authorized refresh".into());
                ProjectControllerOutcome {
                    model_changed: true,
                    ..outcome("Spatial command accepted; projection needs an authorized refresh")
                }
            }
        }
    }

    pub(super) fn initialize_empty_owner_graph(
        &mut self,
        cursor: Option<cell_project::ProjectEditCursor>,
    ) -> Result<ProjectControllerOutcome, ProjectSessionPortError> {
        let Some((asset, _kind)) = self.active_document() else {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::InvalidTarget,
                "所属资源已切换",
            ));
        };
        if self.tasks.is_pending()
            || self.background_read_in_flight()
            || self.session_save_pending()
        {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::Busy,
                "等待当前作者操作完成",
            ));
        }
        let session = self
            .session
            .clone()
            .ok_or_else(|| blueprint_failure(ProjectSessionErrorCode::NotFound, "项目未打开"))?;
        if session.author_cursor()? != cursor {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图读取来源已变化，等待当前作者映像",
            ));
        }
        if session.access_mode()? != ProjectAccessMode::Writable {
            self.blueprint_author.initialize_owner_graph = None;
            let message = "当前项目只读，所属资源尚未创建蓝图";
            self.blueprint_author.error = Some(message.into());
            return Ok(outcome(message));
        }

        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits {
            let mut source = self.freeze_spatial_ready_source(asset, _kind)?;
            if Some(source.cursor) != cursor {
                return Err(blueprint_failure(
                    ProjectSessionErrorCode::RevisionConflict,
                    "蓝图读取来源已变化，等待当前作者映像",
                ));
            }
            source.initialize_empty = true;
            self.blueprint_author.initialize_owner_graph = None;
            let command_id = source.command_id;
            let dispatched = self.dispatch_task(
                move || async move {
                    ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SpatialReady(
                        prepare_spatial_ready_completion(source).await,
                    ))
                },
                "正在创建所属资源蓝图…".into(),
            );
            if dispatched.error_code.is_none() {
                self.blueprint_author.pending_edit = true;
                self.blueprint_author.spatial_pending = Some(command_id);
            }
            return Ok(dispatched);
        }

        let project = session.manifest().project_id;
        let revision = self.document_revision.ok_or_else(|| {
            blueprint_failure(ProjectSessionErrorCode::RevisionConflict, "项目版本未就绪")
        })?;
        self.blueprint_author.initialize_owner_graph = None;
        Ok(self.dispatch_task(
            move || async move {
                let label = "创建所属资源蓝图";
                let result = async {
                    let owner = session
                        .read_author_document(
                            ProjectAuthorDocumentRequest {
                                project,
                                asset,
                                expected_project_revision: revision,
                                max_bytes: 32 * 1024 * 1024,
                            },
                            cell_storage::OperationContext::default(),
                        )
                        .await?;
                    if owner.project != project
                        || owner.asset != asset
                        || owner.project_revision != revision
                        || session.author_cursor()? != cursor
                        || !super::author_graph::decode_owner_graph(
                            &owner.document.domain,
                            &owner.document.bytes,
                            None,
                        )
                        .is_err_and(|error| {
                            super::author_graph::is_missing_owner_attachment(&error)
                        })
                    {
                        return Err(blueprint_failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "所属资源的行为附件已变化",
                        ));
                    }
                    session
                        .execute_command_at_revision(
                            initialize_owner_graph_command(asset, owner.document.revision),
                            label.into(),
                            revision,
                        )
                        .await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: label.into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在创建所属资源蓝图…".into(),
        ))
    }

    pub fn ensure_spatial_ready_handler(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        let Some((asset, kind @ (EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect))) =
            self.active_document()
        else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前不是 Scene/Prefab/Effect 作者资源",
            );
        };
        let host_event = match kind {
            EditorKind::Prefab => "prefab.ready",
            EditorKind::Effect => "effect.ready",
            _ => "scene.ready",
        };
        let existing = self
            .blueprint_snapshot()
            .and_then(|snapshot| snapshot.author_definition.as_ref())
            .and_then(|definition| {
                definition
                    .handlers
                    .iter()
                    .find(|handler| handler.host_event == host_event && handler.target.is_none())
                    .map(|handler| GraphTarget::Definition {
                        definition: definition.id,
                        graph: handler.graph,
                    })
            });
        if let Some(graph) = existing {
            self.select_blueprint_graph_target(graph);
            return outcome("已定位所属资源就绪逻辑");
        }
        if !self.has_project_write_access() {
            return scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "Spatial project is not writable",
            );
        }
        if self.has_pending_author_operation() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "请等待当前作者操作完成");
        }
        let Some(session) = self.session.clone() else {
            return outcome("项目未打开");
        };
        let Some(revision) = self.document_revision else {
            return outcome("项目版本未就绪");
        };
        let project = session.manifest().project_id;
        self.request_owned_blueprint_graph();
        if session.document_session().is_some()
            && matches!(kind, EditorKind::Scene | EditorKind::Prefab)
        {
            let source = match self.document_spatial_source(asset, host_event) {
                Ok(source) => source,
                Err(error) => return scene_port_outcome(error),
            };
            let prior = self.document_recovery.prior_publication(&session);
            return self.dispatch_task(
                move || async move {
                    let result = async {
                        prior.wait(&OperationContext::default()).await?;
                        source.apply().await
                    }
                    .await;
                    ProjectTaskEvent::Blueprint(BlueprintTaskEvent::DocumentSpatialReady {
                        source,
                        result,
                    })
                },
                "正在创建所属资源就绪逻辑…".into(),
            );
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits {
            let source = match self.freeze_spatial_ready_source(asset, kind) {
                Ok(source) => source,
                Err(error) => return scene_port_outcome(error),
            };
            self.blueprint_author.pending_edit = true;
            self.blueprint_author.spatial_pending = Some(source.command_id);
            return self.dispatch_task(
                move || async move {
                    ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SpatialReady(
                        prepare_spatial_ready_completion(source).await,
                    ))
                },
                "Preparing owned spatial ready logic".into(),
            );
        }
        self.dispatch_task(
            move || async move {
                let result = async {
                    let author = session
                        .read_author_document(
                            ProjectAuthorDocumentRequest {
                                project,
                                asset,
                                expected_project_revision: revision,
                                max_bytes: 32 * 1024 * 1024,
                            },
                            cell_storage::OperationContext::default(),
                        )
                        .await?;
                    session
                        .execute_command_at_revision(
                            ready_command(asset, host_event, author.document.revision),
                            "创建所属资源就绪逻辑".into(),
                            revision,
                        )
                        .await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "创建所属资源就绪逻辑".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在创建所属资源就绪逻辑…".into(),
        )
    }
    pub(crate) fn create_spatial_local_reference(
        &mut self,
        context: BlueprintEditContext,
        name: String,
        target: cell_semantics::SemanticRef,
    ) -> ProjectControllerOutcome {
        self.create_spatial_local_reference_at(context, name, target, math::Vec2::new(80., 80.))
    }
    pub(crate) fn create_spatial_local_reference_at(
        &mut self,
        context: BlueprintEditContext,
        name: String,
        target: cell_semantics::SemanticRef,
        position: math::Vec2,
    ) -> ProjectControllerOutcome {
        if self.blueprint_edit_context() != Some(context)
            || !matches!(self.active_document(), Some((asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect)) if asset == context.asset)
            || !self.can_modify_project()
            || self.has_pending_operation()
            || !self.blueprint_snapshot().is_some_and(|s| {
                s.spatial_local_choices
                    .iter()
                    .any(|c| c.reference == target && c.label == name)
            })
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "局部引用选择已过期或不可编辑",
            );
        }
        self.execute_blueprint_command(
            ProjectCommand::ApplySemanticAction {
                asset: context.asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: blueprint_editor::graph_semantic_ref(
                        context.asset.into_raw(),
                        context.graph,
                    ),
                    operation: blueprint_name("behavior.local_reference_create"),
                    arguments: BTreeMap::from([
                        (blueprint_name("behavior.name"), SemanticValue::Text(name)),
                        (
                            blueprint_name("behavior.target"),
                            SemanticValue::Reference(Box::new(target)),
                        ),
                        (
                            blueprint_name("blueprint.position_x"),
                            SemanticValue::Number(f64::from(position.x)),
                        ),
                        (
                            blueprint_name("blueprint.position_y"),
                            SemanticValue::Number(f64::from(position.y)),
                        ),
                    ]),
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                },
            },
            "添加局部目标引用",
        )
    }
}
