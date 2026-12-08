//! 空间就绪（Spatial Ready）事件处理器与局部目标引用创建逻辑。

use super::*;

impl ProjectController {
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
        let expected_kind = if kind == EditorKind::Prefab {
            db::AssetKind::Prefab
        } else {
            db::AssetKind::Scene
        };
        if !matches!(kind, EditorKind::Scene | EditorKind::Prefab)
            || self.active_document() != Some((asset, kind))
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
            document_revision: None,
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
        self.invalidate_scene_snapshot();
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

    pub fn ensure_spatial_ready_handler(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        let Some((asset, kind @ (EditorKind::Scene | EditorKind::Prefab))) = self.active_document()
        else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前不是 Scene/Prefab 作者资源",
            );
        };
        let host_event = if kind == EditorKind::Prefab {
            "prefab.ready"
        } else {
            "scene.ready"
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
                            cell_project::ProjectCommand::ApplySemanticAction {
                                asset,
                                request: SemanticActionRequest {
                                    request_id: cell_id::SystemIdGenerator.generate(),
                                    target: blueprint_editor::behavior::behavior_owner_ref(
                                        asset.into_raw(),
                                    ),
                                    operation: blueprint_name("behavior.event_handler_ensure"),
                                    arguments: BTreeMap::from([(
                                        blueprint_name("behavior.host_event"),
                                        SemanticValue::Text(
                                            if kind == EditorKind::Prefab {
                                                "prefab.ready"
                                            } else {
                                                "scene.ready"
                                            }
                                            .into(),
                                        ),
                                    )]),
                                    expected_revision: Some(author.document.revision),
                                    dry_run: false,
                                },
                            },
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
            || !matches!(self.active_document(), Some((asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab)) if asset == context.asset)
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
