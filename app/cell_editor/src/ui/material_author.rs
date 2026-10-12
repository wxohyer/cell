//! Material Inspector input adaptation. Scalar Drafts belong to the frontend;
//! author reads and confirmed writes share the existing ProjectController session.
use super::*;
use asset_preview::material_data::MaterialPreviewSource;
use asset_preview::material_inspector::{
    MaterialDefinitionInspectorDecision, MaterialSubmissionResult,
};
impl CellEditor {
    pub(super) fn sync_material_author(&mut self) {
        if let Some((baseline, result)) = self.project_controller.take_material_definition_receipt()
        {
            self.material_inspector.complete(&baseline, result);
        }
        // Legacy commands still consume their definite Core result in the Host.
        let _ = self.project_controller.take_material_author_receipt();
        let lease = self.bind_material_preview_lease();
        self.project_controller
            .bind_material_definition_lease(lease);
        let asset = self
            .project_controller
            .active_document()
            .filter(|(_, kind)| *kind == EditorKind::Material)
            .map(|(asset, _)| asset);
        self.project_controller.request_material_author(asset);
        let mut source =
            asset.and_then(|asset| self.project_controller.author_material_preview_input(asset));
        let mut frame =
            asset.and_then(|asset| self.project_controller.material_definition_frame(asset));
        if let Some(frame) = &mut frame {
            // A disposable Draft reader may temporarily block fresh Author qualification.
            // Retain the original Begin identity only for form comparison; actual pixels
            // require the separate fresh Draft Ready getter. A fresh new owner wins.
            if source.is_none()
                && let Some(baseline) = frame.baseline
                && let Some(original) =
                    self.full_material_form_source(baseline, frame.options_generation)
            {
                source = original;
            }
            // Hidden Inspector sources must not accept edits; author preview remains available.
            frame.base.writable &= self.inspector_owner == InspectorOwner::Editor;
            frame.source = source.as_ref().and_then(|input| match &input.source {
                MaterialPreviewSource::Author(proof) => Some(proof),
                MaterialPreviewSource::Saved(_) | MaterialPreviewSource::Draft { .. } => None,
            });
        }
        self.material_inspector
            .sync(&mut self.declarative, frame)
            .expect("Material Inspector rows must reconcile");
        self.sync_material_overlay();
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
        if let MaterialDefinitionInspectorDecision::Apply(request) = decision {
            let baseline = request.baseline.clone();
            let outcome = self.project_controller.apply_material_definition(*request);
            if outcome.error_code.is_some() {
                self.material_inspector.complete(
                    &baseline,
                    MaterialSubmissionResult::Rejected(outcome.status.clone()),
                );
            }
            self.apply_project_outcome(outcome);
        }
        self.sync_material_overlay();
        true
    }
}
