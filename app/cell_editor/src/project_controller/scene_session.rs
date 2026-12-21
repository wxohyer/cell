//! 场景快照校验、失效与状态重置、会话编辑执行、保存事务与增量刷新调度。

use super::*;

impl ProjectController {
    pub(super) fn current_scene_snapshot(
        &self,
    ) -> Result<&SceneResourceSnapshot, ProjectControllerOutcome> {
        let asset = self.active_scene_asset().ok_or_else(|| {
            scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前编辑器没有打开 Scene",
            )
        })?;
        let session = self.session.as_ref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目")
        })?;
        if let Some(error) = &self.scene.error {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                format!("场景输入尚未就绪：{error}"),
            ));
        }
        let snapshot = self.scene.snapshot.as_deref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "场景快照尚未加载")
        })?;
        let current = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if snapshot.project != session.manifest().project_id
            || snapshot.scene_asset != asset
            || current.project_id != snapshot.project
            || current.generation != snapshot.project_revision.value()
            || snapshot.provenance.as_ref().is_some_and(|source| {
                source.root_domain
                    != if self.workbench.active_editor == EditorKind::Prefab {
                        "cell.prefab"
                    } else {
                        "cell.scene"
                    }
            })
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "场景快照已过期，请刷新后编辑",
            ));
        }
        Ok(snapshot)
    }

    pub(super) fn reject_stale_scene_input(
        &mut self,
        error: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if self.active_scene_asset().is_some() && self.scene.error.is_none() {
            self.invalidate_scene_snapshot();
            self.scene.error = Some(error.status.clone());
            self.start_scene_refresh();
        }
        error
    }

    pub(super) fn scene_request_key(&self) -> Option<SceneRequestKey> {
        Some(SceneRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            scene: self.active_scene_asset()?,
            generation: self.scene.generation.load(Ordering::Acquire),
        })
    }

    pub(super) fn scene_request_is_current(&self, key: SceneRequestKey) -> bool {
        self.scene_request_key() == Some(key)
    }

    pub(super) fn reset_scene_state(&mut self) {
        self.verified_author_revisions.clear();
        self.invalidate_blueprint_work();
        self.workbench.active_document = None;
        self.workbench.author_surface_suspended = false;
        self.workbench.document_metadata.clear();
        self.document_revision = None;
        self.previews.images.reset();
        self.previews.asset_thumbnails.reset();
        self.previews.material_previews.reset();
        self.previews.author_material_previews.reset();
        self.previews.material_draft_previews.reset();
        self.previews.model_previews.reset();
        #[cfg(feature = "pathtrace")]
        self.previews.model_traces.reset();
        self.authoring.blueprint_author = BlueprintControllerState::default();
        self.reset_ui_state();
        self.cancel_scene_load();
        // Keep the old token alive and invalidated for any completion still held by a caller.
        self.scene.generation.fetch_add(1, Ordering::AcqRel);
        self.scene = SceneControllerState {
            generation: self.scene.generation.clone(),
            ..Default::default()
        };
    }

    pub(super) fn invalidate_scene_snapshot(&mut self) {
        self.invalidate_ui_snapshot();
        self.invalidate_scene_snapshot_only();
    }

    pub(super) fn invalidate_scene_snapshot_only(&mut self) {
        self.cancel_scene_load();
        if let Some((_, read)) = &self.scene.pending_read {
            read.cancel();
        }
        self.scene.generation.fetch_add(1, Ordering::AcqRel);
        self.scene.refresh_requested =
            self.active_scene_asset().is_some() && self.session.is_some();
        self.scene.error = self.scene.refresh_requested.then(|| "正在更新场景…".into());
    }

    pub(in crate::project_controller) fn try_apply_document_scene_result(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Some(source) = session.document_session() else {
            return false;
        };
        let accepted = result.status == cell_project::ProjectCommandStatus::AcceptedInSession
            || result.status == cell_project::ProjectCommandStatus::Applied;
        if !accepted {
            return false;
        }
        let Some(key) = self.scene_request_key() else {
            return false;
        };
        let Some(snapshot) = self.scene.snapshot.as_ref() else {
            return false;
        };
        if snapshot.project != key.project
            || snapshot.scene_asset != key.scene
            || result.diff.from_revision != snapshot.project_revision
            || result.diff.to_revision != result.revision
        {
            return false;
        }
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
                ..
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != key.scene
            || *dirty_asset != key.scene
            || *before != snapshot.author_revision
            || *after == *before
        {
            return false;
        }
        let Ok(author) = source.current_open_document(key.scene) else {
            return false;
        };
        if author.baseline.project() != key.project
            || author.baseline.asset() != key.scene
            || author.baseline.project_revision() != result.revision
            || author.baseline.document_revision() != *after
            || author.dirty != *dirty
        {
            return false;
        }
        let Some(new_refs) =
            scene_editor::project_working_references(key.scene, author.working.as_ref())
        else {
            return false;
        };
        let old_refs = scene_editor::referenced_assets(&snapshot.scene);
        if new_refs
            .iter()
            .any(|reference| !old_refs.contains(reference))
        {
            return false;
        }
        let Some(scene) = scene_editor::project_working_scene(key.scene, author.working.as_ref())
            .map(std::borrow::Cow::into_owned)
        else {
            return false;
        };
        let cursor = session.author_cursor().ok().flatten();
        let Ok(updated) = snapshot.with_accepted_scene_document(
            scene,
            result.revision,
            *after,
            *dirty,
            cursor,
            scene_editor::SceneSnapshotLimits::default().projection,
        ) else {
            return false;
        };
        let updated = Arc::new(updated);
        self.cancel_scene_load();
        self.scene
            .selection
            .retain_existing(|entity| updated.scene.entities.contains_key(&entity));
        self.scene
            .cached_snapshots
            .insert(updated.scene_asset, updated.clone());
        self.scene.snapshot = Some(updated);
        self.scene.refresh_requested = false;
        self.scene.error = None;
        true
    }

    pub(super) fn select_browser_asset(
        &mut self,
        entry: &ProjectBrowserEntryRef,
    ) -> ProjectControllerOutcome {
        let snapshot =
            match self.resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    self.scene.browser_selection = None;
                    self.scene.selected_prefab = None;
                    return error;
                }
            };
        if matches!(&snapshot.kind, ProjectEntryKind::Asset { asset_kind } if is_raster_asset(asset_kind))
        {
            return self.open_asset(entry, false);
        }
        if matches!(&snapshot.kind, ProjectEntryKind::Asset { asset_kind }
            if self.workbench.editor_registry.route_asset(asset_kind, snapshot.relative_path.as_ref().map_or("", |path| path.as_str())).kind == EditorKind::Model)
        {
            return self.open_asset(entry, false);
        }
        if matches!(&snapshot.kind, ProjectEntryKind::Asset { asset_kind } if matches!(self.workbench.editor_registry.route(asset_kind).kind, EditorKind::Scene | EditorKind::Ui | EditorKind::Blueprint))
        {
            return self.open_asset(entry, true);
        }
        self.scene.browser_selection = match &snapshot.key {
            ProjectEntryRef::Asset { id } => Some(*id),
            _ => None,
        };
        self.scene.selected_prefab = match (snapshot.key, snapshot.kind) {
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Prefab,
                },
            ) => Some(id),
            _ => None,
        };
        outcome(format!("已选择 {}", entry.entry_key))
    }


    pub(crate) fn scene_submit_edit(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(request, label, select_created)
    }

    pub(super) fn execute_scene_edit(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        let request = match self.normalize_prefab_edit(request) {
            Ok(request) => request,
            Err(error) => return error,
        };
        if self.scene.pending_payload
            && self.tasks.is_pending()
            && !self.author_read_requested()
            && self.scene.queued_edit.is_none()
        {
            return self.queue_scene_edit(request, label, select_created);
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再编辑场景",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot.project_revision,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        let key = self.scene_request_key().expect("validated Scene identity");
        let session = self.session.as_ref().unwrap().clone();
        // Document projects publish through the same SaveAll ticket as Blueprint.
        // Keep target validation above and the project-session scoped save path intact.
        if session.document_session().is_some() && matches!(request, SceneEditRequest::Save { .. })
        {
            return self.dispatch_document_save(session, Some(key.scene));
        }
        let generation = self.scene.generation.clone();
        let label = label.to_owned();
        let pending_label = label.clone();
        self.scene.pending = Some(key);
        self.scene.error = Some(format!("{pending_label}…"));
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let cancelled = || {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Cancelled,
                            "Scene edit",
                            "Scene selection changed before the edit was published",
                        )
                    };
                    if generation.load(Ordering::Acquire) != key.generation {
                        return Err(cancelled());
                    }
                    let prepared = scene_editor::prepare_scene_edit(
                        session.as_ref(),
                        SceneEditTarget {
                            project: key.project,
                            scene: key.scene,
                            expected_project_revision: revision,
                        },
                        request,
                        &label,
                        &mut cell_id::SystemIdGenerator,
                        OperationContext::default(),
                    )
                    .await?;
                    if generation.load(Ordering::Acquire) != key.generation {
                        return Err(cancelled());
                    }
                    match prepared {
                        Some(prepared) => session.apply_prepared(prepared).await.map(Some),
                        None => Ok(None),
                    }
                }
                .await;
                ProjectTaskEvent::SceneEditCompleted {
                    key,
                    label,
                    select_created,
                    result,
                }
            },
            format!("{pending_label}…"),
        );
        if result.error_code.is_some() {
            self.scene.pending = None;
            self.scene.error = Some(result.status.clone());
        }
        result
    }




    /// At most one coalesced snapshot request waits behind the shared project task host.
    pub(super) fn start_scene_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        if self.scene.queued_edit.is_some() {
            return None;
        }
        if self.background_read_in_flight() {
            return None;
        }
        if let Some(result) = self.start_blueprint_refresh() {
            return Some(result);
        }
        if let Some(result) = self.start_ui_refresh() {
            return Some(result);
        }
        if (!self.scene.refresh_requested
            && (self.scene.load_plan.is_none() || self.scene.payload_loading_suspended))
            || self.tasks.is_pending()
        {
            return None;
        }
        let Some(key) = self.scene_request_key() else {
            self.cancel_scene_load();
            self.scene.refresh_requested = false;
            return None;
        };
        let session = self.session.as_ref().unwrap().clone();
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == key.project => current,
            Ok(_) => {
                self.scene.refresh_requested = false;
                self.scene.error = Some("项目快照身份不一致".into());
                return Some(scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "项目快照身份不一致",
                ));
            }
            Err(error) => {
                self.scene.refresh_requested = false;
                self.scene.error = Some(error.to_string());
                return Some(scene_port_outcome(error));
            }
        };
        // Validate against the authoritative full snapshot, never the paged Browser projection.
        let contains = |asset: AssetId, kind: AssetKind| {
            current.entries.iter().any(|entry| {
                entry.key == ProjectEntryRef::Asset { id: asset }
                    && entry.kind
                        == ProjectEntryKind::Asset {
                            asset_kind: kind.clone(),
                        }
            })
        };
        if self
            .scene
            .selected_prefab
            .is_some_and(|prefab| !contains(prefab, AssetKind::Prefab))
        {
            self.scene.selected_prefab = None;
        }
        let root_kind = if self.active_document() == Some((key.scene, EditorKind::Prefab)) {
            AssetKind::Prefab
        } else {
            AssetKind::Scene
        };
        if !contains(key.scene, root_kind) {
            self.scene.refresh_requested = false;
            self.scene.asset = None;
            self.scene.selection.clear();
            self.scene.error = Some("打开的 Scene 已不存在，请明确打开另一个 Scene".into());
            return Some(scene_controller_error(
                ProjectSessionErrorCode::NotFound,
                "打开的 Scene 已不存在",
            ));
        }
        let revision = cell_project::ProjectRevision::new(current.generation);
        let demand = self
            .scene
            .display_demand
            .unwrap_or(cell_3d::display::ResourceDemand::UNLIT);
        Some(self.dispatch_scene_load(key, session, revision, demand))
    }
}
