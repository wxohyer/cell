//! UI 会话投影、游标推进、嵌套内容/属性/字体回执与快照查询。

use super::*;

impl ProjectController {
    pub(in crate::project_controller) fn install_open_document_ui(
        &mut self,
        baseline: cell_project::ProjectDocumentBaseline,
        layout: LayoutDocument,
    ) -> Result<(), ProjectSessionPortError> {
        let source = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
            .ok_or_else(|| failure(ProjectSessionErrorCode::InvalidTarget, "主 UI 会话未安装"))?;
        source.authorize_document_view(baseline)?;
        let author = source.current_open_document(baseline.asset())?;
        if author.baseline != baseline || author.dirty {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "主 UI 作者来源已变化",
            ));
        }
        let snapshot = Arc::new(UiAuthorSnapshot {
            project: baseline.project(),
            asset: baseline.asset(),
            project_revision: baseline.project_revision(),
            document_revision: baseline.document_revision(),
            document: Some(layout),
            dirty: author.dirty,
            #[cfg(feature = "memory-authoring-test")]
            edit_cursor: Some(cell_project::ProjectEditCursor {
                session: baseline.session(),
                seq: baseline.project_revision().value(),
            }),
        });
        self.ui_author.asset = Some(baseline.asset());
        self.ui_author.sync_layout_selection(&snapshot);
        self.ui_author.snapshot = Some(snapshot);
        Ok(())
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn session_ui_projection_ready(
        &self,
        cursor: cell_project::ProjectEditCursor,
    ) -> bool {
        self.ui_author.snapshot.as_ref().is_some_and(|snapshot| {
            Some(snapshot.asset) == self.active_ui_asset() && snapshot.edit_cursor == Some(cursor)
        }) && !self.ui_author.refresh_requested
            && self.ui_author.error.is_none()
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn advance_session_ui_cursor(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        let Some(snapshot) = self.ui_author.snapshot.as_mut() else {
            return;
        };
        if snapshot.edit_cursor != Some(accepted.from)
            || super::production_authoring::author_body_changed(&accepted.changes, snapshot.asset)
        {
            return;
        }
        let next = Arc::make_mut(snapshot);
        next.edit_cursor = Some(accepted.to);
        for change in &accepted.changes {
            if let cell_project::ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && *asset == next.asset
            {
                next.dirty = *dirty;
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn invalidate_session_ui_changes(
        &mut self,
        changes: &[cell_project::ProjectChange],
    ) {
        if self.ui_author.snapshot.as_ref().is_some_and(|snapshot| {
            super::production_authoring::author_body_changed(changes, snapshot.asset)
        }) {
            self.invalidate_ui_snapshot();
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn defer_session_ui_projection(&mut self, asset: AssetId) {
        if self
            .ui_author
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.asset == asset)
        {
            self.invalidate_ui_snapshot();
            self.ui_author.deferred_projection = self
                .ui_request_key()
                .map(UiDeferredProjection::AwaitingActivation);
            self.ui_author.layout_projection_deferred = true;
            if !self.ui_author.layout_projection_active {
                self.ui_author.refresh_requested = false;
                self.ui_author.error = Some("界面待更新".into());
            }
        }
    }

    /// Resume only the retired lease of this active owner. A scalar receipt keeps
    /// its old host body for display, never as a current author/save authority.
    pub(crate) fn resume_deferred_ui_projection(&mut self) -> Option<ProjectControllerOutcome> {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(UiDeferredProjection::AwaitingActivation(key)) =
            self.ui_author.deferred_projection
            && Some(key) == self.ui_request_key()
            && !self.ui_author.refresh_requested
            && self.ui_author.pending.is_none()
        {
            self.ui_author.deferred_projection = Some(UiDeferredProjection::Reading(key));
            self.ui_author.refresh_requested = true;
            self.ui_author.error = Some("正在读取 UI…".into());
            return self.start_ui_refresh();
        }
        None
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn rebase_session_ui_revision(
        &mut self,
        from: ProjectRevision,
        to: ProjectRevision,
    ) {
        if let Some(snapshot) = self.ui_author.snapshot.as_mut()
            && snapshot.project_revision == from
        {
            Arc::make_mut(snapshot).project_revision = to;
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn rebase_session_ui_publication(
        &mut self,
        saved: &cell_project::ProjectSessionSaveResult,
    ) {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return;
        };
        if snapshot.project_revision > saved.command.revision
            || self.current_project_id() != Some(snapshot.project)
        {
            return;
        }
        let asset = snapshot.asset;
        let document_revision = snapshot.document_revision;
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let metadata = publication_handoff_tests::at_ui_metadata(|| {
            self.checked_session_author_metadata(asset, saved.command.revision)
        });
        #[cfg(not(all(test, not(target_arch = "wasm32"))))]
        let metadata = self.checked_session_author_metadata(asset, saved.command.revision);
        match metadata {
            Ok(metadata)
                if metadata.document_revision == document_revision
                    && metadata.cursor.session == saved.saved_through.session
                    && self
                        .ui_author
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.edit_cursor)
                        .is_some_and(|cursor| cursor.session == metadata.cursor.session) =>
            {
                let next = Arc::make_mut(
                    self.ui_author
                        .snapshot
                        .as_mut()
                        .expect("checked UI snapshot"),
                );
                next.project_revision = saved.command.revision;
                next.dirty = metadata.dirty;
                next.edit_cursor = Some(metadata.cursor);
                self.ui_author.publication_read = None;
                if self
                    .ui_author
                    .error
                    .as_ref()
                    .is_some_and(|e| e.starts_with("保存已完成，UI 回显"))
                {
                    self.ui_author.error = None;
                }
            }
            Ok(_) => self.request_ui_publication_read(saved),
            Err(error)
                if matches!(
                    error.code(),
                    ProjectSessionErrorCode::Busy
                        | ProjectSessionErrorCode::RevisionConflict
                        | ProjectSessionErrorCode::Unsupported
                ) =>
            {
                self.request_ui_publication_read(saved)
            }
            Err(error) => {
                self.ui_author.publication_read = None;
                self.ui_author.error = Some(format!("保存已完成，UI 回显读取失败：{error}"));
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn request_ui_publication_read(&mut self, saved: &cell_project::ProjectSessionSaveResult) {
        // Retire the old view lease, not the confirmed author edit or save receipt.
        // Existing bounded UI read admission owns all subsequent IO and identity checks.
        let awaiting_layout = !self.ui_author.layout_projection_active
            && self.ui_author.deferred_projection.is_some_and(|deferred| {
                let (UiDeferredProjection::AwaitingActivation(key)
                | UiDeferredProjection::Reading(key)) = deferred;
                self.ui_request_key() == Some(key)
            });
        self.invalidate_ui_snapshot();
        if let (Some(key), Some(session)) = (self.ui_request_key(), self.session.clone()) {
            self.ui_author.publication_read = Some(UiPublicationRead {
                session,
                binding_generation: self.session_binding_generation,
                key,
                command: saved.command.command_id,
                saved_through: saved.saved_through,
            });
            if awaiting_layout {
                // Publication cannot turn inactive display payload into a current
                // author body. Preserve this exact save handoff, then let Layout
                // activation request its one authorized image through the same lane.
                self.ui_author.deferred_projection =
                    Some(UiDeferredProjection::AwaitingActivation(key));
                self.ui_author.layout_projection_deferred = true;
                self.ui_author.refresh_requested = false;
            }
            self.ui_author.error = Some("保存已完成，UI 回显待读取".into());
        }
    }

    #[cfg(all(feature = "memory-authoring-test", test))]
    pub fn enable_ui_session_edits_for_test(&mut self) {
        self.ui_author.session_edits = true;
        self.invalidate_ui_snapshot();
    }
    pub fn ui_editor_active(&self) -> bool {
        !self.author_surface_suspended && self.active_editor == EditorKind::Ui
    }
    pub fn active_ui_asset(&self) -> Option<AssetId> {
        self.ui_editor_active()
            .then_some(self.ui_author.asset)
            .flatten()
    }
    pub fn ui_snapshot(&self) -> Option<&UiAuthorSnapshot> {
        self.ui_author
            .snapshot
            .as_deref()
            .filter(|s| Some(s.asset) == self.active_ui_asset())
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn ui_property_receipt(&self) -> Option<&ui_editor_frontend::UiPropertyReceipt> {
        self.ui_author.property_receipt.as_ref().filter(|receipt| {
            self.ui_snapshot().is_some_and(|snapshot| {
                snapshot.project == receipt.project
                    && snapshot.asset == receipt.asset
                    && snapshot.document_revision == receipt.after_revision
            })
        })
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn ui_embedded_content_receipt(
        &self,
    ) -> Option<&ui_editor_frontend::UiEmbeddedContentReceipt> {
        self.ui_author
            .embedded_content_receipt
            .as_ref()
            .filter(|receipt| {
                self.ui_snapshot().is_some_and(|snapshot| {
                    snapshot.project == receipt.project
                        && snapshot.asset == receipt.asset
                        && snapshot.edit_cursor == Some(receipt.after_cursor)
                })
            })
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn project_session_ui_embedded_content(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
        lease: cell_project::ProjectAuthorRootLease,
        receipt: &blueprint_editor_frontend::content_receipt::BlueprintContentReceipt,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if snapshot.asset != lease.asset()
            || snapshot.project != lease.project()
            || snapshot.edit_cursor != Some(accepted.from)
        {
            return false;
        }
        let blueprint_editor::GraphTarget::Definition {
            definition: definition_id,
            graph: graph_id,
        } = receipt.after.graph;
        let Some(graph) = snapshot
            .document
            .as_ref()
            .and_then(|document| document.attachment.as_ref())
            .and_then(|attachment| attachment.inline_definition())
            .filter(|definition| definition.id == definition_id)
            .and_then(|definition| definition.graphs.iter().find(|graph| graph.id == graph_id))
        else {
            return false;
        };
        let mut nodes = Vec::with_capacity(receipt.nodes.len());
        for patch in &receipt.nodes {
            let Some(before) = graph.data.nodes.iter().find(|node| node.id == patch.id) else {
                return false;
            };
            if patch
                .title
                .as_ref()
                .is_some_and(|(value, _)| before.title != *value)
                || patch
                    .enabled
                    .is_some_and(|(value, _)| before.enabled != value)
                || patch.property.as_ref().is_some_and(|(value, _)| {
                    !blueprint_editor_frontend::content_receipt::property_image_matches(
                        &before.property,
                        value,
                    )
                })
            {
                return false;
            }
            let mut after = before.clone();
            if let Some((_, value)) = &patch.title {
                after.title = value.clone();
            }
            if let Some((_, value)) = patch.enabled {
                after.enabled = value;
            }
            if let Some((_, value)) = &patch.property {
                after.property = value.clone();
            }
            nodes.push(ui_editor_frontend::UiEmbeddedContentNodePatch {
                before: before.clone(),
                after,
            });
        }
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        let before_revision = snapshot.document_revision;
        let blueprint_editor::BehaviorSource::Inline { definition } = &mut snapshot
            .document
            .as_mut()
            .expect("checked document")
            .attachment
            .as_mut()
            .expect("checked attachment")
            .source
        else {
            unreachable!()
        };
        let graph = definition
            .graphs
            .iter_mut()
            .find(|graph| graph.id == graph_id)
            .expect("checked graph");
        for patch in &nodes {
            *graph
                .data
                .nodes
                .iter_mut()
                .find(|node| node.id == patch.after.id)
                .expect("checked node") = patch.after.clone();
        }
        snapshot.document_revision = lease.author_revision();
        snapshot.project_revision = lease.published_revision();
        snapshot.edit_cursor = Some(lease.cursor());
        snapshot.dirty = lease.dirty();
        self.ui_author.embedded_content_receipt =
            Some(ui_editor_frontend::UiEmbeddedContentReceipt {
                project: lease.project(),
                asset: lease.asset(),
                project_revision: lease.published_revision(),
                before_revision,
                after_revision: lease.author_revision(),
                before_cursor: accepted.from,
                after_cursor: accepted.to,
                definition: definition_id,
                graph: graph_id,
                nodes,
            });
        self.ui_author.property_receipt = None;
        self.ui_author.font_receipt = None;
        self.ui_author.root_lease = Some(lease);
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        self.ui_author.deferred_projection = None;
        self.ui_author.layout_projection_deferred = false;
        true
    }
    #[cfg(test)]
    pub(in crate::project_controller) fn ui_view_generation_for_test(&self) -> u64 {
        self.ui_author.generation.load(Ordering::Acquire)
    }
    /// Return to a retained UI document after a proven unrelated Blueprint/Scene
    /// author edit. The document revision and retained preview stay unchanged;
    /// only the ProjectSession-verified project baseline advances.
    pub(in crate::project_controller) fn try_rebase_retained_ui(
        &mut self,
        asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if self.ui_author.pending.is_some()
            || self.ui_author.error.is_some()
            || self.ui_author.refresh_requested
        {
            return false;
        }
        let target_revision = ProjectRevision::new(current.generation);
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits {
            if snapshot.project != current.project_id || snapshot.asset != asset {
                return false;
            }
            let Some(metadata) = self.current_session_author_metadata(asset, target_revision)
            else {
                // A formally loaded saved-only body may not have a working-set
                // image yet. Reuse only its exact original author lease; never
                // infer unchanged content from the published revision alone.
                let Some(cursor) = snapshot.edit_cursor else {
                    return false;
                };
                let Some(session) = self.session.as_ref() else {
                    return false;
                };
                return snapshot.project_revision == target_revision
                    && self.scene.authoring_error.is_none()
                    && self
                        .scene
                        .authoring_binding
                        .as_ref()
                        .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, session))
                    && session
                        .session_author_image(
                            current.project_id,
                            asset,
                            target_revision,
                            cursor,
                            LayoutBudget::default().max_bytes as u64,
                        )
                        .is_err_and(|error| error.code() == ProjectSessionErrorCode::Unsupported)
                    && session.edit_cursor().is_ok_and(|actual| actual == cursor)
                    && session.current_explorer_snapshot().is_ok_and(|latest| {
                        latest.project_id == current.project_id
                            && latest.generation == current.generation
                            && latest.entries.iter().any(|entry| {
                                entry.key == (ProjectEntryRef::Asset { id: asset })
                                    && entry.kind
                                        == (ProjectEntryKind::Asset {
                                            asset_kind: AssetKind::Custom("ui".into()),
                                        })
                            })
                    });
            };
            if metadata.document_revision != snapshot.document_revision
                || snapshot
                    .edit_cursor
                    .is_none_or(|cursor| cursor.session != metadata.cursor.session)
            {
                return false;
            }
            let next = Arc::make_mut(
                self.ui_author
                    .snapshot
                    .as_mut()
                    .expect("checked UI snapshot"),
            );
            next.project_revision = target_revision;
            next.edit_cursor = Some(metadata.cursor);
            next.dirty = metadata.dirty;
            return true;
        }
        if snapshot.project_revision == target_revision {
            return snapshot.project == current.project_id && snapshot.asset == asset;
        }
        if snapshot.project != current.project_id
            || snapshot.asset != asset
            || snapshot.project_revision.value() > target_revision.value()
        {
            return false;
        }
        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || catalog.assets.get(&asset).is_none_or(|record| {
                record.id != asset || record.kind != AssetKind::Custom("ui".into())
            })
            || changed_assets.iter().any(|changed| {
                catalog.assets.get(changed).is_none_or(|record| {
                    record.id != *changed
                        || !matches!(record.kind, AssetKind::Blueprint | AssetKind::Scene)
                })
            })
            || super::scoped_invalidation::dependent_closure(changed_assets, &catalog.dependencies)
                .contains(&asset)
        {
            return false;
        }
        let old_revision = snapshot.project_revision;
        Arc::make_mut(self.ui_author.snapshot.as_mut().expect("checked snapshot"))
            .project_revision = target_revision;
        self.ui_author.font_receipt = self.ui_author.font_receipt.take().and_then(|mut receipt| {
            if receipt.project == current.project_id
                && receipt.asset == asset
                && receipt.project_revision == old_revision
            {
                receipt.project_revision = target_revision;
                Some(receipt)
            } else {
                None
            }
        });
        true
    }
    pub(crate) fn ui_font_receipt(&self) -> Option<&UiFontReceipt> {
        self.ui_author.font_receipt.as_ref()
    }
    pub fn ui_selected_node(&self) -> Option<UiNodeId> {
        self.active_ui_asset().and(self.ui_author.selected)
    }
    pub fn ui_error(&self) -> Option<&str> {
        self.ui_author.error.as_deref()
    }
    pub fn ui_status(&self) -> String {
        if let Some(error) = self.ui_error() {
            return error.into();
        }
        match self.ui_snapshot() {
            Some(s) => format!(
                "UI · Revision {}{}",
                s.project_revision.value(),
                if s.dirty {
                    " · 未保存"
                } else {
                    " · 已保存"
                }
            ),
            None => "请从 Project 打开 UI 资源".into(),
        }
    }
    pub(super) fn current_ui_snapshot(&self) -> Result<&UiAuthorSnapshot, ProjectControllerOutcome> {
        if self.ui_author.error.is_some() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                self.ui_status(),
            ));
        }
        let s = self.ui_snapshot().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "UI 快照尚未加载")
        })?;
        let session = self.session.as_ref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目")
        })?;
        let current = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if s.project != session.manifest().project_id
            || current.project_id != s.project
            || current.generation != s.project_revision.value()
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 快照已过期，请刷新",
            ));
        }
        Ok(s)
    }
}
