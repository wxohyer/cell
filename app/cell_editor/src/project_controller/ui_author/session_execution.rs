//! UI 会话命令执行、接收字段增量投影、几何重绑与保存事务。

use super::*;

impl ProjectController {
    pub(super) fn execute_ui_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits {
            return match command {
                ProjectCommand::ApplySemanticAction { .. } => {
                    self.execute_ui_session_edit(command, label)
                }
                ProjectCommand::CommitWorkingCopy { .. } => self.save_ui_session_edits(label),
                _ => scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "会话模式暂不支持此 UI 命令",
                ),
            };
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_ui_snapshot() {
            Ok(s) => s.project_revision,
            Err(e) => return e,
        };
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        // Document projects publish through the same SaveAll ticket as Blueprint.
        // Keep target validation above and the project-session scoped save path intact.
        if session.document_session().is_some()
            && matches!(command, ProjectCommand::CommitWorkingCopy { asset, .. } if asset == key.asset)
        {
            return self.dispatch_document_save(session, Some(key.asset));
        }
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Ui,
            key.project,
            key.asset,
            self.application_session_generation(),
            None,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let result =
            self.dispatch_task(
                move || async move {
                    if let Some(trace) = trace {
                        drop(trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ));
                    }
                    let _round_trip = trace.and_then(|trace| {
                        trace.span(
                            cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                        )
                    });
                    let result = async {
                        let check = || {
                            if generation.load(Ordering::Acquire) == key.generation {
                                Ok(())
                            } else {
                                Err(failure(
                                    ProjectSessionErrorCode::Cancelled,
                                    "UI 资源已切换，取消未发布操作",
                                ))
                            }
                        };
                        check()?;
                        let prepared = session
                            .prepare_command(command, label.clone(), revision)
                            .await?;
                        if let Some(trace) = &mut trace {
                            trace.prepared(prepared.preview().command_id);
                        }
                        check()?;
                        session.apply_prepared(prepared).await
                    }
                    .await;
                    if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                        trace.command = Some(result.command_id);
                        if result.status == cell_project::ProjectCommandStatus::Applied {
                            trace.revision = Some(result.revision);
                        }
                    }
                    ProjectTaskEvent::Ui(UiTaskEvent::Edited { key, label, result })
                        .observed(trace, busy)
                },
                "正在更新 UI…".into(),
            );
        if result.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(result.status.clone());
        }
        result
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn project_session_ui_receipt(
        &mut self,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(key) = self.ui_request_key() else {
            return Ok(false);
        };
        let projected = self.project_accepted_ui_fields(key, session, accepted)?;
        if projected {
            // The compatibility font acknowledgement belongs to the direct
            // Inspector submission. History delivery uses the cursor-bound
            // property receipt and cannot acknowledge an old submitted field.
            self.ui_author.font_receipt = None;
        }
        Ok(projected)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn mark_session_ui_receipt_pending(&mut self) {
        if self.ui_author.snapshot.is_some() {
            self.ui_author.error = Some("作者编辑已接受，完整变更待读取".into());
            self.ui_author.refresh_requested = false;
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn rebind_session_ui_geometry(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_mut() else {
            return false;
        };
        if snapshot.project != lease.project()
            || snapshot.asset != lease.asset()
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return false;
        }
        let Some(snapshot) = Arc::get_mut(snapshot) else {
            return false;
        };
        let before_revision = snapshot.document_revision;
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: lease.project(),
            asset: lease.asset(),
            project_revision: lease.published_revision(),
            before_revision,
            after_revision: lease.author_revision(),
            before_cursor: accepted.from,
            after_cursor: accepted.to,
            nodes: Vec::new(),
        });
        self.ui_author.root_lease = Some(lease);
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.ui_author.deferred_projection = None;
        self.ui_author.layout_projection_deferred = false;
        true
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn project_accepted_ui_fields(
        &mut self,
        key: UiRequestKey,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return Ok(false);
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return Ok(false);
        }
        if accepted.from == accepted.to && accepted.changes.is_empty() {
            self.ui_author.error = None;
            self.ui_author.refresh_requested = false;
            return Ok(true);
        }
        let mut record_diff = None;
        let mut targets = BTreeSet::new();
        let mut enabled_changes = BTreeMap::new();
        let mut revision = None;
        let mut dirty = None;
        for change in &accepted.changes {
            match change {
                cell_project::ProjectChange::Semantic {
                    asset,
                    diff,
                    before_author_revision,
                    after_author_revision,
                } if *asset == key.asset
                    && *before_author_revision == Some(snapshot.document_revision) =>
                {
                    if revision.replace(*after_author_revision).is_some() {
                        return Ok(false);
                    }
                    if diff.changes.iter().any(|c|matches!(c,cell_semantics::SemanticChange::PropertyChanged{property,..} if property.as_str()=="ui.authoring_record")){
                        record_diff=Some(diff);
                        continue;
                    }
                    for change in &diff.changes {
                        let target = match change {
                            cell_semantics::SemanticChange::PropertyChanged {
                                target,
                                property,
                                ..
                            } if matches!(
                                property.as_str(),
                                "ui.text" | "ui.name" | "ui.visible" | "ui.attributes"
                            ) =>
                            {
                                target
                            }
                            cell_semantics::SemanticChange::NodeEnabledChanged {
                                target,
                                before,
                                after,
                            } if before != after => target,
                            cell_semantics::SemanticChange::NodeUpdated { before, after }
                                if ordinary_ui_node_update(before, after) =>
                            {
                                &after.reference
                            }
                            _ => return Ok(false),
                        };
                        let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                            &target.identity
                        else {
                            return Ok(false);
                        };
                        if *document != key.asset.into_raw() {
                            return Ok(false);
                        }
                        let Some(node) = path
                            .as_str()
                            .strip_prefix("ui/widget/")
                            .and_then(|id| id.parse::<UiNodeId>().ok())
                        else {
                            return Ok(false);
                        };
                        if *target != ui_editor::widget_ref(key.asset, node) {
                            return Ok(false);
                        }
                        if let cell_semantics::SemanticChange::NodeEnabledChanged {
                            before,
                            after,
                            ..
                        } = change
                        {
                            if enabled_changes.insert(node, (*before, *after)).is_some()
                                || snapshot
                                    .document
                                    .as_ref()
                                    .and_then(|doc| doc.nodes.get(&node))
                                    .is_none_or(|old| old.visible != *before)
                            {
                                return Ok(false);
                            }
                        }
                        targets.insert(node);
                    }
                }
                cell_project::ProjectChange::WorkingCopyChanged {
                    asset,
                    dirty: value,
                } if *asset == key.asset => dirty = Some(*value),
                _ => return Ok(false),
            }
        }
        let Some(Some(revision)) = revision else {
            return Ok(false);
        };
        if (targets.is_empty() && record_diff.is_none()) || targets.len() > 256 {
            return Ok(false);
        }
        let lease = session.session_author_root_lease(
            key.project,
            key.asset,
            accepted.published_revision,
            accepted.to,
            LayoutBudget::default().max_bytes as u64,
        )?;
        if lease.author_revision() != revision || dirty.is_some_and(|v| v != lease.dirty()) {
            return Ok(false);
        }
        let Some(component) = lease.read_component(
            session,
            ui_editor::owning_working::UI_OWNING_WORKING_COMPONENT,
        )?
        else {
            return Ok(self.project_legacy_ui_font(key, accepted, lease));
        };
        let Some(layout) = ui_editor::owning_working::UiWorkingLayout::from_component(component)
        else {
            return Ok(false);
        };
        let Some(document) = snapshot.document.as_ref() else {
            return Ok(false);
        };
        if let Some(diff) = record_diff {
            let Some(update) = layout.layout_read_patch(document, diff) else {
                return Ok(false);
            };
            let property_patches = update
                .property_rows()
                .map(|rows| {
                    rows.map(|after| {
                        Some(ui_editor_frontend::UiPropertyNodePatch {
                            before: document.nodes.get(&after.id)?.clone(),
                            after: after.clone(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()
                })
                .unwrap_or(Some(Vec::new()));
            let Some(patches) = property_patches else {
                return Ok(false);
            };
            let property_only = update.property_rows().is_some();
            let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
                return Ok(false);
            };
            let before_revision = snapshot.document_revision;
            update.apply(snapshot.document.as_mut().expect("verified layout source"));
            snapshot.document_revision = revision;
            snapshot.project_revision = accepted.published_revision;
            snapshot.edit_cursor = Some(accepted.to);
            snapshot.dirty = lease.dirty();
            self.ui_author.property_receipt =
                property_only.then_some(ui_editor_frontend::UiPropertyReceipt {
                    project: key.project,
                    asset: key.asset,
                    project_revision: accepted.published_revision,
                    before_revision,
                    after_revision: revision,
                    before_cursor: accepted.from,
                    after_cursor: accepted.to,
                    nodes: patches,
                });
            self.ui_author.font_receipt = None;
            self.ui_author.embedded_content_receipt = None;
            self.ui_author.root_lease = Some(lease.clone());
            self.ui_author.error = None;
            self.ui_author.refresh_requested = false;
            if self
                .ui_author
                .select_created
                .as_ref()
                .is_some_and(|selection| selection.key == key)
            {
                self.ui_author.select_created = Some(UiCreatedSelection {
                    key,
                    applied: Some((
                        accepted.published_revision,
                        added_ui_nodes(&accepted.changes, key.asset),
                    )),
                });
            }
            let current = self
                .ui_author
                .snapshot
                .as_ref()
                .expect("installed UI projection")
                .clone();
            self.ui_author.sync_layout_selection(&current);
            self.rebind_session_blueprint_ui_fields(accepted, lease);
            return Ok(true);
        }
        let font_patch = accepted.changes.iter().find_map(|change| match change {
            cell_project::ProjectChange::Semantic { asset, diff, .. } if *asset == key.asset => {
                ui_editor::LabelFontPatch::prepare(key.asset, document, diff).ok()
            }
            _ => None,
        });
        if layout.root() != document.root || layout.stylesheet() != document.stylesheet {
            return Ok(false);
        }
        let mut patches = Vec::with_capacity(targets.len());
        for node in targets {
            let (Some(before), Some(after)) = (document.nodes.get(&node), layout.node(node)) else {
                return Ok(false);
            };
            if enabled_changes
                .get(&node)
                .is_some_and(|(a, b)| before.visible != *a || after.visible != *b)
            {
                return Ok(false);
            }
            if before.tag != after.tag
                || before.children != after.children
                || before.resource_instance != after.resource_instance
            {
                return Ok(false);
            }
            patches.push(ui_editor_frontend::UiPropertyNodePatch {
                before: before.clone(),
                after: after.clone(),
            });
        }
        let before_revision = snapshot.document_revision;
        // Only the current disposable cache is mutable. An externally retained
        // immutable snapshot is never patched or deep-cloned on this hot path.
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return Ok(false);
        };
        let Some(document) = snapshot.document.as_mut() else {
            return Ok(false);
        };
        for patch in &patches {
            document.nodes.insert(patch.after.id, patch.after.clone());
        }
        snapshot.document_revision = revision;
        snapshot.project_revision = accepted.published_revision;
        snapshot.edit_cursor = Some(accepted.to);
        snapshot.dirty = dirty.unwrap_or(lease.dirty());
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: accepted.published_revision,
            before_revision,
            after_revision: revision,
            before_cursor: accepted.from,
            after_cursor: accepted.to,
            nodes: patches,
        });
        self.ui_author.root_lease = Some(lease.clone());
        self.ui_author.font_receipt = font_patch.map(|patch| UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: accepted.published_revision,
            before_revision,
            after_revision: revision,
            patch,
        });
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.rebind_session_blueprint_ui_fields(accepted, lease);
        Ok(true)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn project_legacy_ui_font(
        &mut self,
        key: UiRequestKey,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        let Some(document) = snapshot.document.as_ref() else {
            return false;
        };
        let patch = accepted.changes.iter().find_map(|change| match change {
            cell_project::ProjectChange::Semantic { asset, diff, .. } if *asset == key.asset => {
                ui_editor::LabelFontPatch::prepare(key.asset, document, diff).ok()
            }
            _ => None,
        });
        let Some(patch) = patch else { return false };
        let before_node = document.nodes[&patch.target].clone();
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        let before_revision = snapshot.document_revision;
        if patch
            .apply(snapshot.document.as_mut().expect("checked document"))
            .is_err()
        {
            return false;
        }
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        let after_node =
            snapshot.document.as_ref().expect("checked document").nodes[&patch.target].clone();
        self.ui_author.font_receipt = Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: lease.published_revision(),
            before_revision,
            after_revision: lease.author_revision(),
            patch,
        });
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: lease.published_revision(),
            before_revision,
            after_revision: lease.author_revision(),
            before_cursor: accepted.from,
            after_cursor: accepted.to,
            nodes: vec![ui_editor_frontend::UiPropertyNodePatch {
                before: before_node,
                after: after_node,
            }],
        });
        self.ui_author.root_lease = Some(lease.clone());
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.rebind_session_blueprint_ui_fields(accepted, lease);
        true
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn execute_ui_session_edit(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let revision = snapshot.project_revision;
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Ui,
            key.project,
            key.asset,
            self.application_session_generation(),
            None,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let command_id = cell_id::SystemIdGenerator.generate();
        if let Some(trace) = &mut trace {
            trace.link(command_id);
        }
        let outcome = self.dispatch_task(
            move || async move {
                if let Some(trace) = trace {
                    drop(
                        trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ),
                    );
                }
                let _round_trip = trace.and_then(|trace| {
                    trace.span(
                        cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                    )
                });
                let result = if generation.load(Ordering::Acquire) != key.generation {
                    Err(failure(
                        ProjectSessionErrorCode::Cancelled,
                        "UI 资源已切换，未发出的编辑已取消",
                    ))
                } else {
                    session
                        .accept_session_edit_receipt(
                            command_id,
                            command,
                            label.clone(),
                            revision,
                            cursor,
                        )
                        .await
                };
                if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                    trace.command = Some(result.command_id);
                    if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession {
                        trace.revision = Some(revision);
                        trace.cursor = Some(result.to);
                    }
                }
                // Acceptance is delivered before any projection work. The UI
                // consumes it once, then obtains a separately authorized root
                // lease and bounded field slices; projection failure never
                // changes this result or reissues this command.
                ProjectTaskEvent::Ui(UiTaskEvent::SessionReceipt {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
                .observed(trace, busy)
            },
            "正在接受 UI 编辑…".into(),
        );
        if outcome.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(outcome.status.clone());
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn save_ui_session_edits(
        &mut self,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let revision = snapshot.project_revision;
        let key = self.ui_request_key().expect("validated UI target");
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.dispatch_session_save(
            move || async move {
                let result = session
                    .save_document_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        key.asset,
                        label.clone(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::Ui(UiTaskEvent::SessionSaved {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
            },
            "正在保存 UI 会话…".into(),
        )
    }
}
