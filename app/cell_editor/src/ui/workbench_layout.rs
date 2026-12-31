//! Project-local workbench presentation, stored separately from author content.
use super::*;
use cell_project::{
    ProjectSessionHandle, ProjectSessionPortError,
    task_host::{ProjectTaskDispatch, ProjectTaskHost},
};
use eui_components::WorkbenchLayoutState;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredLayout {
    version: u32,
    layout: WorkbenchLayoutState,
}

fn decode(bytes: &[u8]) -> Result<WorkbenchLayoutState, String> {
    let stored: StoredLayout = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let layout = stored.layout;
    let dimensions = [
        layout.primary_side_bar_size,
        layout.secondary_side_bar_size,
        layout.panel_size,
        layout.centered_editor_width,
    ];
    if stored.version != 1
        || dimensions
            .iter()
            .any(|size| !size.is_finite() || *size <= 0.)
    {
        return Err("工作台布局版本或尺寸无效".into());
    }
    Ok(layout)
}

type LayoutRead = (u64, Result<Option<Vec<u8>>, ProjectSessionPortError>);

#[derive(Default)]
struct LayoutRestore {
    baseline: Option<WorkbenchLayoutState>,
    stored: Option<WorkbenchLayoutState>,
}

impl LayoutRestore {
    fn take_merged(
        &mut self,
        current: Option<&WorkbenchLayoutState>,
    ) -> Option<WorkbenchLayoutState> {
        let baseline = self.baseline.as_ref()?;
        let current = current?;
        let stored = self.stored.take()?;
        // Spell out every field so a new layout setting must participate in the merge.
        macro_rules! merge {
            ($($field:ident),+ $(,)?) => {
                WorkbenchLayoutState {
                    $($field: if baseline.$field == current.$field {
                        stored.$field
                    } else {
                        current.$field
                    }),+
                }
            };
        }
        Some(merge!(
            primary_side,
            panel_position,
            title_bar_visible,
            activity_bar_visible,
            primary_side_bar_visible,
            secondary_side_bar_visible,
            secondary_side_bar_maximized,
            panel_visible,
            panel_maximized,
            status_bar_visible,
            layout_controls_visible,
            centered_layout,
            primary_side_bar_size,
            secondary_side_bar_size,
            panel_size,
            centered_editor_width,
        ))
    }
}

#[derive(Default)]
struct LayoutWrites {
    confirmed: Option<WorkbenchLayoutState>,
    pending: Option<(u64, WorkbenchLayoutState)>,
    failed: Option<(WorkbenchLayoutState, u8)>,
}

impl LayoutWrites {
    fn should_queue(&self, layout: &WorkbenchLayoutState, closing: bool) -> bool {
        if let Some((_, pending)) = &self.pending {
            if pending == layout {
                return false;
            }
        } else if self.confirmed.as_ref() == Some(layout) {
            return false;
        }
        // The initial write and one automatic retry may run during editing.
        // A final close attempt may retry the same still-unsaved layout once.
        let limit = if closing { 3 } else { 2 };
        !self
            .failed
            .as_ref()
            .is_some_and(|(failed, attempts)| failed == layout && *attempts >= limit)
    }

    fn queued(&mut self, generation: u64, layout: WorkbenchLayoutState) {
        if self
            .failed
            .as_ref()
            .is_some_and(|(failed, _)| failed != &layout)
        {
            self.failed = None;
        }
        // An earlier coalesced write may already have reached storage.
        self.confirmed = None;
        self.pending = Some((generation, layout));
    }

    fn record_failure(&mut self, layout: WorkbenchLayoutState) {
        let attempts = self
            .failed
            .as_ref()
            .filter(|(failed, _)| failed == &layout)
            .map_or(1, |(_, attempts)| attempts.saturating_add(1));
        self.failed = Some((layout, attempts));
    }

    fn complete(&mut self, generation: u64, success: bool) {
        if self.pending.as_ref().map(|(pending, _)| *pending) != Some(generation) {
            return;
        }
        let (_, layout) = self.pending.take().unwrap();
        if success {
            if self
                .failed
                .as_ref()
                .is_some_and(|(failed, _)| failed == &layout)
            {
                self.failed = None;
            }
            self.confirmed = Some(layout);
        } else {
            self.record_failure(layout);
        }
    }
}

#[derive(Default)]
pub(super) struct LayoutPreferences {
    initial: Option<WorkbenchLayoutState>,
    restore: LayoutRestore,
    writes: LayoutWrites,
    binding: Option<u64>,
    reading: bool,
    pub(super) tasks: ProjectTaskHost<LayoutRead>,
}

impl CellEditor {
    fn workbench_layout_snapshot(&self) -> Option<WorkbenchLayoutState> {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (!workbench.is_resizing()).then(|| workbench.snapshot())
            })
            .flatten()
    }

    pub(super) fn reset_workbench_layout(&mut self) {
        if let Some(default) = self.workbench_layout.initial.clone() {
            self.with_workbench_mut(|workbench| workbench.restore(&default));
        } else {
            self.workbench_layout.initial = self.workbench_layout_snapshot();
        }
        self.workbench_layout.binding = None;
        self.workbench_layout.restore = LayoutRestore::default();
        self.workbench_layout.writes = LayoutWrites::default();
        self.workbench_layout.reading = false;
    }

    pub(super) fn capture_workbench_layout_baseline(&mut self) {
        self.workbench_layout.restore.baseline = self.workbench_layout_snapshot();
    }

    pub(super) fn poll_workbench_layout(&mut self) {
        let generation = self.project_controller.application_session_generation();
        if let Some(completed) = self.workbench_layout.tasks.poll() {
            match completed {
                Ok((original, result))
                    if original == generation
                        && self.workbench_layout.binding == Some(original) =>
                {
                    self.workbench_layout.reading = false;
                    let layout = result
                        .map_err(|error| error.to_string())
                        .and_then(|bytes| bytes.as_deref().map(decode).transpose());
                    match layout {
                        Ok(Some(layout)) => {
                            self.workbench_layout.writes.confirmed = Some(layout.clone());
                            self.workbench_layout.restore.stored = Some(layout);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            self.show_layout_warning(format!("项目布局读取失败：{error}"))
                        }
                    }
                }
                Err(error) if self.workbench_layout.reading => {
                    self.workbench_layout.reading = false;
                    self.show_layout_warning(format!("项目布局读取失败：{error}"));
                }
                _ => {}
            }
        }
        if self.workbench_layout.binding == Some(generation)
            && self.application_run_ui.graph_trial_canvas.is_none()
            && self.workbench_layout.restore.stored.is_some()
        {
            let current = self.workbench_layout_snapshot();
            if let Some(layout) = self.workbench_layout.restore.take_merged(current.as_ref()) {
                self.apply_stored_workbench_layout(&layout);
            }
        }
        if self.workbench_layout.binding == Some(generation)
            || self.workbench_layout.tasks.is_pending()
        {
            return;
        }
        let Some(session) = self.project_controller.workbench_layout_source() else {
            return;
        };
        if self.workbench_layout.restore.baseline.is_none() {
            self.capture_workbench_layout_baseline();
        }
        let Some(baseline) = self.workbench_layout.restore.baseline.clone() else {
            return;
        };
        self.workbench_layout.writes.confirmed = Some(baseline);
        self.workbench_layout.binding = Some(generation);
        let read = self
            .workbench_layout
            .tasks
            .dispatch(move || read_layout(session, generation));
        match read {
            Ok(ProjectTaskDispatch::Pending) => self.workbench_layout.reading = true,
            Ok(ProjectTaskDispatch::Busy) => self.workbench_layout.binding = None,
            Err(error) => self.show_layout_warning(format!("项目布局读取失败：{error}")),
        }
    }

    pub(super) fn persist_workbench_layout(&mut self, closing: bool) {
        self.collect_workbench_layout_write();
        if self.workbench_layout.binding
            != Some(self.project_controller.application_session_generation())
            || self.workbench_layout.reading
            || self.workbench_layout.restore.stored.is_some()
            || self.application_run_ui.graph_trial_canvas.is_some()
            || !self
                .project_controller
                .project_write_access_for_presentation()
        {
            return;
        }
        let Some(layout) = self.workbench_layout_snapshot() else {
            return;
        };
        if !self.workbench_layout.writes.should_queue(&layout, closing) {
            return;
        }
        let bytes = serde_json::to_vec_pretty(&StoredLayout {
            version: 1,
            layout: layout.clone(),
        });
        let queued = bytes
            .map_err(|error| error.to_string())
            .and_then(|bytes| self.project_controller.queue_workbench_layout(bytes));
        match queued {
            Ok(generation) => self.workbench_layout.writes.queued(generation, layout),
            Err(error) => {
                self.workbench_layout.writes.record_failure(layout);
                self.show_layout_warning(format!("项目布局保存失败：{error}"));
            }
        }
    }

    fn collect_workbench_layout_write(&mut self) {
        if let Some((generation, success)) =
            self.project_controller.take_workbench_layout_completion()
        {
            self.workbench_layout.writes.complete(generation, success);
        }
    }

    pub(super) fn flush_workbench_layout_on_close(&mut self) -> bool {
        self.poll_workbench_layout();
        if self.workbench_layout.reading
            && self
                .project_controller
                .project_write_access_for_presentation()
            && self.application_run_ui.graph_trial_canvas.is_none()
            && self
                .workbench_layout_snapshot()
                .as_ref()
                .zip(self.workbench_layout.restore.baseline.as_ref())
                .is_some_and(|(current, baseline)| current != baseline)
        {
            self.show_layout_warning("正在合并已保存的项目布局，请稍后关闭窗口".into());
            return false;
        }
        self.persist_workbench_layout(false);
        #[cfg(not(target_arch = "wasm32"))]
        if self.workbench_layout.writes.pending.is_some() {
            self.project_controller
                .flush_workspace_preferences_for_close();
        }
        self.persist_workbench_layout(true);
        self.project_controller.request_workspace_preference_flush();
        #[cfg(not(target_arch = "wasm32"))]
        if self.workbench_layout.writes.pending.is_some() {
            self.project_controller
                .flush_workspace_preferences_for_close();
            self.collect_workbench_layout_write();
        }
        true
    }

    fn apply_stored_workbench_layout(&mut self, layout: &WorkbenchLayoutState) {
        self.with_workbench_mut(|workbench| workbench.restore(layout));
        self.project_panel_collapsed = !layout.panel_visible;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_browser,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap()
                    .set_maximized(layout.panel_maximized);
            },
        );
    }

    fn show_layout_warning(&mut self, message: String) {
        self.show_project_message(
            "workbench-layout",
            message,
            eui::MessageKind::Warning,
            false,
        );
    }
}

async fn read_layout(session: ProjectSessionHandle, generation: u64) -> LayoutRead {
    let read = session
        .document_session()
        .expect("source must be a document project")
        .read_project_preference(crate::project_controller::WORKBENCH_LAYOUT_KEY)
        .await;
    (generation, read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_preference_round_trips_and_rejects_invalid_configuration() {
        let layout = WorkbenchLayoutState {
            primary_side: eui_components::WorkbenchSide::Right,
            panel_position: eui_components::WorkbenchPanelPosition::Left,
            panel_size: 365.,
            secondary_side_bar_visible: false,
            centered_layout: true,
            ..Default::default()
        };
        let stored = StoredLayout {
            version: 1,
            layout: layout.clone(),
        };
        assert_eq!(
            decode(&serde_json::to_vec(&stored).unwrap()).unwrap(),
            layout
        );
        for (version, width) in [(1, -1.), (2, 300.)] {
            let mut stored = StoredLayout {
                version,
                layout: layout.clone(),
            };
            stored.layout.primary_side_bar_size = width;
            assert!(decode(&serde_json::to_vec(&stored).unwrap()).is_err());
        }
    }

    #[test]
    fn late_layout_waits_for_splitter_then_preserves_only_committed_changes() {
        let baseline = WorkbenchLayoutState::default();
        let stored = WorkbenchLayoutState {
            primary_side: eui_components::WorkbenchSide::Right,
            centered_layout: true,
            panel_size: 365.,
            ..baseline.clone()
        };
        for released_size in [baseline.panel_size, 290.] {
            let mut restore = LayoutRestore {
                baseline: Some(baseline.clone()),
                stored: Some(stored.clone()),
            };
            // A captured splitter publishes no committed snapshot, even if it has moved.
            assert_eq!(restore.take_merged(None), None);
            let current = WorkbenchLayoutState {
                panel_size: released_size,
                ..baseline.clone()
            };
            let merged = restore.take_merged(Some(&current)).unwrap();
            let expected = if released_size == baseline.panel_size {
                stored.clone() // Escape
            } else {
                WorkbenchLayoutState {
                    panel_size: released_size,
                    ..stored.clone()
                }
            };
            assert_eq!(merged, expected);
            assert_eq!(restore.take_merged(Some(&current)), None);
        }
    }

    #[test]
    fn returning_to_confirmed_layout_supersedes_outstanding_write() {
        let first = WorkbenchLayoutState::default();
        let second = WorkbenchLayoutState {
            centered_layout: true,
            ..first.clone()
        };
        let mut writes = LayoutWrites {
            confirmed: Some(first.clone()),
            ..Default::default()
        };
        writes.queued(1, second);
        assert!(writes.should_queue(&first, false));
        writes.queued(2, first.clone());
        writes.complete(1, true);
        assert_eq!(writes.confirmed, None);
        writes.complete(2, true);
        assert!(!writes.should_queue(&first, false));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn failed_layout_save_retries_on_close_and_restores_on_reopen() {
        use super::super::blueprint_tests::settle;
        use eui_winit::PlatformKind;
        use std::fs;
        use std::time::{Duration, Instant};

        fn wait_for_layout(app: &mut CellEditor) {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                app.poll_workbench_layout();
                if app.workbench_layout.binding
                    == Some(app.project_controller.application_session_generation())
                    && !app.workbench_layout.reading
                {
                    return;
                }
                assert!(
                    Instant::now() < deadline,
                    "project layout read did not settle"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Layout.cell");
        let open = || ProjectSelection::NativePath(root.to_string_lossy().into_owned());
        let editor = || {
            let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
                PlatformKind::Windows,
            ));
            app.project_controller
                .set_user_state_root_for_test(temp.path().join("state"));
            app
        };
        let mut app = editor();
        let created = app.project_controller.create_project(open());
        settle(&mut app, Some(created));
        wait_for_layout(&mut app);
        assert!(app.flush_workbench_layout_on_close());

        // A directory at the preference filename rejects replacement, even as root.
        let file = root.join(".cell/editor/workbench-layout.json");
        if file.is_file() {
            fs::remove_file(&file).unwrap();
        }
        fs::create_dir_all(&file).unwrap();
        let centered = !app.workbench_layout_snapshot().unwrap().centered_layout;
        app.with_workbench_mut(|workbench| workbench.set_centered_layout(centered));
        for _ in 0..2 {
            app.persist_workbench_layout(false);
            assert!(app.workbench_layout.writes.pending.is_some());
            assert!(
                app.project_controller
                    .flush_workspace_preferences_for_close()
            );
        }
        app.persist_workbench_layout(false);
        assert!(app.workbench_layout.writes.pending.is_none());
        assert_eq!(app.workbench_layout.writes.failed.as_ref().unwrap().1, 2);
        fs::remove_dir(&file).unwrap();
        assert!(app.can_close_host_window());
        assert_eq!(
            decode(&fs::read(&file).unwrap()).unwrap().centered_layout,
            centered
        );
        drop(app);

        let mut reopened = editor();
        let opened = reopened.project_controller.open_project(open());
        settle(&mut reopened, Some(opened));
        wait_for_layout(&mut reopened);
        assert_eq!(
            reopened
                .workbench_layout_snapshot()
                .unwrap()
                .centered_layout,
            centered
        );
    }
}
