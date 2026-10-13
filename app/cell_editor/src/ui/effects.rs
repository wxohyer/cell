//! Scene section-plane confirmation enters the same Project command path as other author edits.
use super::*;
impl CellEditor {
    pub(super) fn handle_section_author_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(decision) = self.scene_ui.section_action(&mut self.declarative, action) else {
            return false;
        };
        if let scene_editor_frontend::scene_ui::section::SectionDecision::Apply(request) = decision
        {
            let (project, scene, expected_project_revision, author_revision) = request.version;
            let outcome = self.project_controller.scene_set_section_at_revision(
                scene_editor::SceneEditTarget {
                    project,
                    scene,
                    expected_project_revision,
                },
                author_revision,
                request.entity,
                request.plane,
            );
            if outcome.error_code.is_some() {
                self.scene_ui.reject_section(outcome.status.clone());
            }
            self.apply_project_outcome(outcome);
        }
        true
    }
}
