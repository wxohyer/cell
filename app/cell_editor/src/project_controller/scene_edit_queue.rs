//! Scene presentation and one explicitly confirmed edit waiting for disposable IO.
//! The queued request retains its original owner/revisions; only ProjectSession may apply it.
use super::*;

pub(super) struct QueuedSceneEdit {
    key: SceneRequestKey,
    revision: cell_project::ProjectRevision,
    author_revision: u64,
    selected: Option<SceneEntityId>,
    request: SceneEditRequest,
    label: String,
    select_created: bool,
}

impl ProjectController {
    /// Presentation capability, not authorization. Preparation rechecks live permissions.
    pub(crate) fn scene_write_access(&self) -> bool {
        if self.background_read_in_flight() {
            return self.project_write_access_for_presentation();
        }
        self.session.as_ref().is_some_and(|session| {
            presentation_write_access(
                session.access_mode(),
                self.tasks.is_pending(),
                self.scene.presentation_write_access,
            )
        })
    }

    pub(crate) fn scene_edit_ready(&self) -> bool {
        self.scene_editor_active()
            && self.scene.error.is_none()
            && !self.has_pending_author_operation()
            && self.scene_write_access()
    }

    pub(crate) fn scene_residency_loading(&self) -> bool {
        self.scene.pending_payload || self.scene.load_plan.is_some()
    }

    pub(super) fn queue_scene_edit(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        if !self.scene_edit_ready() || self.scene.queued_edit.is_some() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "场景暂不可编辑");
        }
        let Some(key) = self.scene_request_key() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "场景已改变");
        };
        let Some(snapshot) = self
            .scene
            .snapshot
            .as_ref()
            .filter(|s| s.project == key.project && s.scene_asset == key.scene)
        else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "场景快照尚未就绪",
            );
        };
        let Some((pending, read)) = self.scene.pending_read.as_ref() else {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "等待项目操作完成");
        };
        if *pending != key {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "等待旧场景读取退出");
        }
        self.scene.queued_edit = Some(QueuedSceneEdit {
            key,
            revision: snapshot.project_revision,
            author_revision: snapshot.author_revision,
            selected: self.scene.selection.primary(),
            request,
            label: label.to_owned(),
            select_created,
        });
        // Do NOT release the task slot or drop a running future. The receipt must be drained
        // before preparation starts; a write result is never cancelled or blindly replayed.
        read.cancel();
        outcome(format!("{label} · 正在结束资源读取…"))
    }

    pub(super) fn start_queued_scene_edit(
        &mut self,
        completed: &ProjectControllerOutcome,
    ) -> Option<ProjectControllerOutcome> {
        if self.tasks.is_pending() {
            return None;
        }
        let queued = self.scene.queued_edit.take()?;
        if completed.error_code.is_some() {
            return Some(ProjectControllerOutcome {
                discard_submitted_edit: true,
                ..completed.clone()
            });
        }
        let same_basis = self.scene_request_is_current(queued.key)
            && self.scene_editor_active()
            && self.scene.selection.primary() == queued.selected
            && self.scene.error.is_none()
            && self.scene.snapshot.as_ref().is_some_and(|s| {
                s.project == queued.key.project
                    && s.scene_asset == queued.key.scene
                    && s.project_revision == queued.revision
                    && s.author_revision == queued.author_revision
            });
        if !same_basis {
            return Some(ProjectControllerOutcome {
                discard_submitted_edit: true,
                ..scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "等待期间场景、选择或版本已改变，未提交旧输入",
                )
            });
        }
        self.cancel_scene_load();
        // The cancelled payload receipt requested a descriptor refresh. It did not mutate
        // author data; the unchanged generation above proves this is our disposable read.
        self.scene.refresh_requested = false;
        let mut result =
            self.execute_scene_edit(queued.request, &queued.label, queued.select_created);
        // execute_scene_edit checks the live Session revision against the retained snapshot;
        // it cannot replace the queued baseline with an unrelated newer version.
        if result.error_code.is_some() {
            result.discard_submitted_edit = true;
        }
        Some(result)
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn hold_scene_payload_for_test(&mut self) -> std::sync::mpsc::Sender<()> {
        assert!(!self.has_pending_operation());
        let key = self.scene_request_key().unwrap();
        let snapshot = self.scene.snapshot.clone().unwrap();
        self.scene.presentation_write_access = self.has_project_write_access();
        let mut read = ReadTaskControl::default();
        read.begin(cell_storage::OperationPriority::High);
        self.scene.pending_read = Some((key, read));
        self.scene.pending = Some(key);
        self.scene.pending_payload = true;
        let (sender, receiver) = std::sync::mpsc::channel();
        assert!(matches!(
            self.tasks.dispatch(move || async move {
                let _ = receiver.recv();
                ProjectTaskEvent::SceneSnapshotLoaded {
                    key,
                    result: Ok(snapshot),
                }
            }),
            Ok(ProjectTaskDispatch::Pending)
        ));
        sender
    }
}

// This fallback is deliberately narrower than caching permissions in general. A live
// read-only answer or any real failure wins; Busy without an owned task also fails closed.
fn presentation_write_access(
    access: Result<ProjectAccessMode, ProjectSessionPortError>,
    task_pending: bool,
    previous: bool,
) -> bool {
    match access {
        Ok(mode) => mode == ProjectAccessMode::Writable,
        Err(error) if error.code() == ProjectSessionErrorCode::Busy && task_pending => previous,
        Err(_) => false,
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;

    fn failure(
        code: ProjectSessionErrorCode,
    ) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            code,
            "access test",
            "injected",
        ))
    }

    #[test]
    fn web_resource_busy_preserves_only_the_owned_task_presentation() {
        assert!(presentation_write_access(
            failure(ProjectSessionErrorCode::Busy),
            true,
            true
        ));
        assert!(!presentation_write_access(
            failure(ProjectSessionErrorCode::Busy),
            true,
            false
        ));
        assert!(!presentation_write_access(
            failure(ProjectSessionErrorCode::Busy),
            false,
            true
        ));
    }

    #[test]
    fn real_readonly_and_permission_failures_override_cached_access() {
        assert!(!presentation_write_access(
            Ok(ProjectAccessMode::ReadOnly),
            true,
            true
        ));
        for code in [
            ProjectSessionErrorCode::PermissionDenied,
            ProjectSessionErrorCode::FaultedSession,
        ] {
            assert!(!presentation_write_access(failure(code), true, true));
        }
    }

    #[test]
    fn a_live_writable_answer_does_not_inherit_stale_readonly_presentation() {
        assert!(presentation_write_access(
            Ok(ProjectAccessMode::Writable),
            false,
            false
        ));
        assert!(presentation_write_access(
            Ok(ProjectAccessMode::Writable),
            true,
            false
        ));
    }
}
