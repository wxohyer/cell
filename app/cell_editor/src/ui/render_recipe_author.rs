//! Recipe field events adapt to the shared Project author command path.
use super::*;
use asset_preview::render_recipe_inspector::{
    RecipeInspectorDecision, RecipeSubmissionResult, RecipeViewLease,
};
#[derive(Default)]
pub(super) struct RecipeAuthorUi {
    pub(super) owner: Option<(db::ProjectId, db::AssetId, Option<WidgetId>)>,
    pub(super) generation: u64,
}
impl CellEditor {
    pub(super) fn sync_recipe_author(&mut self) {
        if let Some((version, lease, result)) =
            self.project_controller.take_render_recipe_author_receipt()
        {
            self.recipe_inspector.complete(version, lease, result);
        }
        let owner = self
            .project_controller
            .current_project_id()
            .zip(
                self.project_controller
                    .active_document()
                    .filter(|(_, kind)| *kind == EditorKind::RenderRecipe),
            )
            .map(|(project, (asset, _))| {
                (
                    project,
                    asset,
                    self.editor_documents.render_recipe_view_identity(asset),
                )
            });
        if self.recipe_author_ui.owner != owner {
            self.recipe_author_ui.owner = owner;
            self.recipe_author_ui.generation = self
                .recipe_author_ui
                .generation
                .checked_add(1)
                .expect("recipe view generation exhausted");
        }
        let lease = RecipeViewLease {
            session_generation: self.project_controller.application_session_generation(),
            view_generation: self.recipe_author_ui.generation,
        };
        self.project_controller
            .request_render_recipe_author(owner.map(|(_, asset, _)| asset), lease);
        let mut frame = owner
            .and_then(|(_, asset, _)| self.project_controller.render_recipe_author_frame(asset));
        if let Some(frame) = &mut frame {
            frame.writable &= self.inspector_owner == InspectorOwner::Editor;
        }
        self.recipe_inspector
            .sync(&mut self.declarative, frame)
            .expect("Recipe Inspector rows reconcile");
        self.sync_recipe_candidate();
    }
    pub(super) fn sync_recipe_candidate(&mut self) {
        let candidate = self.recipe_inspector.preview_candidate();
        let options = candidate
            .as_ref()
            .and_then(|candidate| {
                self.project_controller
                    .render_recipe_author_frame(candidate.version.asset)
            })
            .map(|frame| frame.options_generation)
            .unwrap_or(0);
        self.project_controller
            .set_recipe_preview_candidate(candidate, options);
        if let Some(candidate) = self.recipe_inspector.preview_candidate() {
            self.editor_documents.set_recipe_candidate(
                &mut self.declarative,
                candidate.version.asset,
                &candidate,
            );
        }
    }
    pub(super) fn select_recipe_inspector_tab(&mut self) {
        if self.inspector_owner == InspectorOwner::Editor
            && self
                .project_controller
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::RenderRecipe)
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
                        .set_active_key("render-recipe")
                });
        }
    }
    pub(super) fn handle_recipe_author_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(decision) = self.recipe_inspector.action(&mut self.declarative, action) else {
            return false;
        };
        if let RecipeInspectorDecision::Apply(request) = decision {
            let version = request.version;
            let lease = request.lease;
            let outcome = self.project_controller.apply_render_recipe_author(*request);
            if outcome.error_code.is_some() {
                self.recipe_inspector.complete(
                    version,
                    lease,
                    RecipeSubmissionResult::Rejected(outcome.status.clone()),
                );
            }
            self.apply_project_outcome(outcome);
        }
        self.sync_recipe_candidate();
        true
    }
}
