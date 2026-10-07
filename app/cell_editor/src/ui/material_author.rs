//! Material Inspector input adaptation. Scalar Drafts belong to the frontend;
//! author reads and confirmed writes share the existing ProjectController session.
use super::*;
use asset_preview::material_inspector::{MaterialInspectorDecision, MaterialSubmissionResult};
impl CellEditor {
    pub(super) fn sync_material_author(&mut self) {
        if let Some((version, result)) = self.project_controller.take_material_author_receipt() {
            self.material_inspector.complete(version, result);
        }
        let asset = (self.inspector_owner == InspectorOwner::Editor)
            .then(|| self.project_controller.active_document())
            .flatten()
            .filter(|(_, kind)| *kind == EditorKind::Material)
            .map(|(asset, _)| asset);
        self.project_controller.request_material_author(asset);
        let frame = asset.and_then(|asset| self.project_controller.material_author_frame(asset));
        self.material_inspector
            .sync(&mut self.declarative, frame)
            .expect("Material Inspector rows must reconcile");
        if let Some(asset) = asset {
            self.editor_documents.set_material_author_feedback(
                asset,
                Some("预览使用保存版本；参数确认后由项目保存发布。".into()),
            );
        }
    }
    pub(super) fn select_material_inspector_tab(&mut self) {
        if self.inspector_owner == InspectorOwner::Editor
            && self
                .project_controller
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::Material)
            && let Some(id) = self.declarative.output().id("scene-properties-tabs")
        {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::TabView>()
                        .unwrap()
                        .set_active_key("material");
                });
        }
    }
    pub(super) fn handle_material_author_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(decision) = self
            .material_inspector
            .action(&mut self.declarative, action)
        else {
            return false;
        };
        if let MaterialInspectorDecision::Apply(request) = decision {
            let version = request.version;
            let outcome = self.project_controller.apply_material_author(request);
            if outcome.error_code.is_some() {
                self.material_inspector.complete(
                    version,
                    MaterialSubmissionResult::Rejected(outcome.status.clone()),
                );
            }
            self.apply_project_outcome(outcome);
        }
        true
    }
}
