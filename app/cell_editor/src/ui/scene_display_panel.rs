//! Personal display-panel layout. It never changes a document or author history.
use super::*;
use cell_project::task_host::ProjectTaskHost;
use eui_components::FloatingToolPanelState;
use serde::{Deserialize, Serialize};
const SCHEMA_ID: &str = "cell.scene_display_panel";
const KEY: &str = "cell-baseline-1.scene-display-panel.v1";
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preference {
    format_generation: String,
    schema_id: String,
    schema: u32,
    panel: FloatingToolPanelState,
    expanded: bool,
}
impl Default for Preference {
    fn default() -> Self {
        Self {
            format_generation: "cell-baseline-1".into(),
            schema_id: SCHEMA_ID.into(),
            schema: 1,
            panel: scene_editor_frontend::scene_display::default_panel_state(),
            expanded: false,
        }
    }
}
impl Preference {
    fn validate(&self) -> bool {
        self.format_generation == "cell-baseline-1"
            && self.schema_id == SCHEMA_ID
            && self.schema == 1
            && self.panel.validate().is_ok()
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        (bytes.len() <= 16 * 1024)
            .then(|| serde_json::from_slice::<Self>(bytes))
            .and_then(Result::ok)
            .filter(Self::validate)
    }
}
#[derive(Default)]
pub(super) struct Preferences {
    pub tasks: ProjectTaskHost<(db::ProjectId, u64, Result<Option<Vec<u8>>, String>)>,
    project: Option<db::ProjectId>,
    serial: u64,
    needs_read: bool,
    state: Preference,
    applied: Option<(db::ProjectId, db::AssetId)>,
}
impl CellEditor {
    pub(super) fn poll_display_panel_preferences(&mut self) {
        let Some(project) = self.project_controller.current_project_id() else {
            self.display_panel_preferences.project = None;
            self.display_panel_preferences.applied = None;
            return;
        };
        if self.display_panel_preferences.project != Some(project) {
            self.display_panel_preferences.project = Some(project);
            self.display_panel_preferences.state = Preference::default();
            self.display_panel_preferences.applied = None;
            self.display_panel_preferences.serial += 1;
            self.display_panel_preferences.needs_read = true;
        }
        if let Some(Ok((owner, serial, result))) = self.display_panel_preferences.tasks.poll() {
            if owner == project && serial == self.display_panel_preferences.serial {
                match result {
                    Ok(Some(bytes)) => {
                        let decoded = Preference::decode(&bytes);
                        if let Some(state) = decoded {
                            self.display_panel_preferences.state = state;
                            self.display_panel_preferences.applied = None;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        self.with_workbench_mut(|w| {
                            w.chrome_mut().status_left = format!("显示面板偏好读取失败：{error}")
                        });
                    }
                }
            }
        }
        if self.display_panel_preferences.needs_read
            && !self.display_panel_preferences.tasks.is_pending()
        {
            if let Some(provider) = self.project_controller.workspace_preference_provider() {
                let serial = self.display_panel_preferences.serial;
                if self
                    .display_panel_preferences
                    .tasks
                    .dispatch(move || async move {
                        (
                            project,
                            serial,
                            provider
                                .read_user_state(project, KEY)
                                .await
                                .map_err(|e| e.to_string()),
                        )
                    })
                    .is_ok_and(|result| {
                        matches!(
                            result,
                            cell_project::task_host::ProjectTaskDispatch::Pending
                        )
                    })
                {
                    self.display_panel_preferences.needs_read = false;
                }
            }
        }
        let Some((asset, EditorKind::Scene)) = self.project_controller.active_document() else {
            return;
        };
        let Some(ids) = self.editor_documents.active_scene_ids() else {
            return;
        };
        if self.display_panel_preferences.applied != Some((project, asset)) {
            let state = self.display_panel_preferences.state.clone();
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(ids.tools, |w| {
                    if let Some(panel) = w
                        .as_any_mut()
                        .downcast_mut::<eui_components::ViewportTools>()
                        .and_then(|t| t.secondary_panel_mut(ids.display_panel))
                    {
                        let _ = panel.restore(&state.panel);
                    }
                });
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(ids.display_collapse, |w| {
                    if let Some(c) = w.as_any_mut().downcast_mut::<eui::Collapse>() {
                        c.set_expanded("display", state.expanded);
                    }
                });
            self.display_panel_preferences.applied = Some((project, asset));
        } else {
            let expanded = self
                .declarative
                .runtime()
                .scene()
                .with_widget(ids.display_collapse, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Collapse>()
                        .and_then(|c| c.item("display"))
                        .is_some_and(|i| i.is_expanded())
                })
                .unwrap_or(false);
            if expanded != self.display_panel_preferences.state.expanded {
                self.display_panel_preferences.state.expanded = expanded;
                self.persist_display_panel_preferences();
            }
        }
    }
    fn persist_display_panel_preferences(&mut self) {
        let Some(project) = self.display_panel_preferences.project else {
            return;
        };
        if let Some(ids) = self.editor_documents.active_scene_ids() {
            if let Some(state) = self
                .declarative
                .runtime()
                .scene()
                .with_widget(ids.tools, |w| {
                    w.as_any()
                        .downcast_ref::<eui_components::ViewportTools>()
                        .and_then(|t| t.secondary_panel(ids.display_panel))
                        .map(|p| p.snapshot())
                })
                .flatten()
            {
                self.display_panel_preferences.state.panel = state;
            }
        }
        self.display_panel_preferences.serial += 1; // Retire an older asynchronous restore.
        if !self.display_panel_preferences.state.validate() {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&self.display_panel_preferences.state) {
            if let Some(outcome) = self
                .project_controller
                .persist_workspace_preference(project, KEY, bytes)
            {
                self.apply_project_outcome(outcome);
            }
        }
    }
    pub(super) fn display_panel_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(ids) = self.editor_documents.active_scene_ids() else {
            return false;
        };
        let Some(intent) =
            eui_components::FloatingToolPanelAction::from_ui(action, ids.display_panel)
        else {
            return false;
        };
        if matches!(
            intent,
            eui_components::FloatingToolPanelAction::Committed(_)
        ) {
            self.persist_display_panel_preferences();
        }
        true
    }
    pub(super) fn display_panel_command(&mut self, command: &str) -> bool {
        if !matches!(command, "scene-display-toggle" | "scene-display-reset") {
            return false;
        }
        let Some(ids) = self.editor_documents.active_scene_ids() else {
            return true;
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.tools, |w| {
                if let Some(panel) = w
                    .as_any_mut()
                    .downcast_mut::<eui_components::ViewportTools>()
                    .and_then(|t| t.secondary_panel_mut(ids.display_panel))
                {
                    if command == "scene-display-reset" {
                        let _ = panel
                            .restore(&scene_editor_frontend::scene_display::default_panel_state());
                    } else {
                        panel.set_visible(!panel.snapshot().visible);
                    }
                }
            });
        self.persist_display_panel_preferences();
        true
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;
    #[test]
    fn preference_current_roundtrip_rejects_old_missing_wrong_and_future_identity() {
        let current = Preference::default();
        assert!(current.validate());
        let bytes = serde_json::to_vec(&current).unwrap();
        assert_eq!(Preference::decode(&bytes), Some(current));
        let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for (field, value) in [
            ("format_generation", None),
            ("format_generation", Some(serde_json::json!("old"))),
            ("schema_id", None),
            ("schema_id", Some(serde_json::json!("cell.ui"))),
            ("schema", Some(serde_json::json!(99))),
        ] {
            let mut candidate = original.clone();
            match value {
                Some(value) => {
                    candidate[field] = value;
                }
                None => {
                    candidate.as_object_mut().unwrap().remove(field);
                }
            }
            assert!(Preference::decode(&serde_json::to_vec(&candidate).unwrap()).is_none());
        }
        assert!(Preference::decode(&vec![b' '; 16 * 1024 + 1]).is_none());
    }
}
