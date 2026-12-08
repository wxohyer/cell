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
pub(super) struct LayoutPreferences {
    initial: Option<WorkbenchLayoutState>,
    last: Option<WorkbenchLayoutState>,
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
        self.workbench_layout.last = None;
        self.workbench_layout.reading = false;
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
                        Ok(Some(layout))
                            if self.workbench_layout_snapshot() == self.workbench_layout.last =>
                        {
                            self.apply_stored_workbench_layout(&layout);
                            self.workbench_layout.last = self.workbench_layout_snapshot();
                        }
                        Ok(_) => {}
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
            || self.workbench_layout.tasks.is_pending()
        {
            return;
        }
        let Some(session) = self.project_controller.workbench_layout_source() else {
            return;
        };
        self.workbench_layout.last = self.workbench_layout_snapshot();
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
        if self.workbench_layout.binding
            != Some(self.project_controller.application_session_generation())
            || (self.workbench_layout.reading && !closing)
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
        if self.workbench_layout.last.as_ref() == Some(&layout) {
            return;
        }
        let bytes = serde_json::to_vec_pretty(&StoredLayout {
            version: 1,
            layout: layout.clone(),
        });
        let queued = bytes
            .map_err(|error| error.to_string())
            .and_then(|bytes| self.project_controller.queue_workbench_layout(bytes));
        // Write admission/completion owns the retry and diagnostics. Repaint must
        // not resubmit the same snapshot every frame after a failure.
        self.workbench_layout.last = Some(layout);
        if let Err(error) = queued {
            self.show_layout_warning(format!("项目布局保存失败：{error}"));
        }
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
}
