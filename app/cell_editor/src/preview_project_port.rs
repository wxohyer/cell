//! Adapts the Shell's single ProjectController to read-only preview frontends.
use crate::project_controller::ProjectController;
use asset_preview::{
    image_decode::ImagePreview, material_data::MaterialPreviewData, model_data::ModelPreviewData,
    project_port::PreviewProjectPort,
};
use db::AssetId;
use std::sync::Arc;

impl PreviewProjectPort for ProjectController {
    fn retry_effect_author(&mut self, asset: AssetId) -> Result<(), String> {
        self.retry_effect_author_from_document(asset)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
    fn verify_effect_write(
        &mut self,
        target: asset_preview::effect_author_inspector::EffectVerifyTarget,
    ) -> Result<(), String> {
        let outcome = ProjectController::verify_effect_write(self, target);
        outcome.error_code.map_or(Ok(()), |_| Err(outcome.status))
    }
    fn request_effect_author(
        &mut self,
        asset: Option<AssetId>,
        lease: asset_preview::effect_author_inspector::EffectViewLease,
    ) {
        ProjectController::request_effect_author(self, asset, lease);
    }
    fn effect_author_frame(
        &self,
        asset: AssetId,
    ) -> Option<asset_preview::effect_author_inspector::EffectAuthorFrame<'_>> {
        ProjectController::effect_author_frame(self, asset)
    }
    fn apply_effect_author(
        &mut self,
        request: asset_preview::effect_author_inspector::EffectApplyRequest,
    ) -> Result<(), String> {
        let outcome = ProjectController::apply_effect_author(self, request);
        outcome.error_code.map_or(Ok(()), |_| Err(outcome.status))
    }
    fn take_effect_author_receipt(
        &mut self,
    ) -> Option<(
        asset_preview::effect_author_inspector::EffectAuthorVersion,
        asset_preview::effect_author_inspector::EffectViewLease,
        asset_preview::effect_author_inspector::EffectSubmissionResult,
    )> {
        ProjectController::take_effect_author_receipt(self)
    }

    #[cfg(feature = "pathtrace")]
    fn model_trace_enabled(&mut self) -> Result<Option<bool>, String> {
        ProjectController::model_trace_enabled(self)
    }
    #[cfg(feature = "pathtrace")]
    fn request_model_trace_preview(
        &mut self,
        asset: AssetId,
        parameters: &cell_3d::render_recipe::RenderRecipeParameters,
        pose: &asset_preview::model_data::ModelTracePose,
        generation: u64,
        environment: Option<&Arc<asset_preview::model_lighting::ModelEnvironment>>,
    ) -> bool {
        ProjectController::request_model_trace_preview(
            self,
            asset,
            parameters,
            pose,
            generation,
            environment,
        )
    }
    #[cfg(feature = "pathtrace")]
    fn clear_model_trace_preview(&mut self, asset: AssetId) {
        ProjectController::clear_model_trace_preview(self, asset);
    }
    #[cfg(feature = "pathtrace")]
    fn model_trace_preview_data(
        &self,
        asset: AssetId,
    ) -> Option<Arc<asset_preview::trace_recipe_data::TraceRecipePreviewData>> {
        ProjectController::model_trace_preview_data(self, asset)
    }
    #[cfg(feature = "pathtrace")]
    fn model_trace_preview_error(&self, asset: AssetId) -> Option<&str> {
        ProjectController::model_trace_preview_error(self, asset)
    }
    #[cfg(feature = "pathtrace")]
    fn set_model_trace_external_cpu_bytes(&mut self, bytes: u64) {
        ProjectController::set_model_trace_external_cpu_bytes(self, bytes);
    }
    #[cfg(feature = "pathtrace")]
    fn set_model_trace_cpu_residency(
        &mut self,
        bytes: u64,
        inputs: &[Arc<asset_preview::trace_recipe_data::TraceRecipePreviewData>],
    ) {
        ProjectController::set_model_trace_cpu_residency(self, bytes, inputs);
    }
    #[cfg(feature = "pathtrace")]
    fn request_render_recipe_trace_preview(&mut self, asset: AssetId) -> bool {
        self.request_trace_recipe_preview(asset)
    }
    #[cfg(feature = "pathtrace")]
    fn clear_render_recipe_trace_preview(&mut self, asset: AssetId) {
        self.clear_trace_recipe_preview_for_asset(asset);
    }
    #[cfg(feature = "pathtrace")]
    fn render_recipe_trace_preview_data(
        &self,
        asset: AssetId,
    ) -> Option<Arc<asset_preview::trace_recipe_data::TraceRecipePreviewData>> {
        self.trace_recipe_preview_data(asset)
    }
    #[cfg(feature = "pathtrace")]
    fn render_recipe_trace_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.trace_recipe_preview_error(asset)
    }
    #[cfg(feature = "pathtrace")]
    fn set_render_recipe_trace_external_cpu_bytes(&mut self, bytes: u64) {
        self.set_trace_recipe_external_cpu_bytes(bytes);
    }
    fn request_render_recipe_preview(&mut self, asset: AssetId) -> bool {
        self.request_recipe_preview(asset)
    }
    fn render_recipe_preview_baseline_state(
        &self,
        asset: AssetId,
    ) -> asset_preview::render_recipe_data::RecipePreviewBaselineState {
        self.recipe_preview_baseline_state(asset)
    }
    fn render_recipe_preview_baseline(
        &self,
        asset: AssetId,
    ) -> Option<asset_preview::render_recipe_data::RecipePreviewBaseline> {
        self.recipe_preview_baseline(asset)
    }
    fn render_recipe_preview_data(
        &self,
        asset: AssetId,
    ) -> Option<Arc<asset_preview::render_recipe_data::RecipePreviewData>> {
        self.recipe_preview_data(asset)
    }
    fn render_recipe_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.recipe_preview_error(asset)
    }

    fn retry_render_recipe_author(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        self.retry_recipe_author_from_document(asset)
    }
    fn request_render_recipe_author(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        self.request_recipe_author_from_document(asset)
    }
    fn render_recipe_author_frame(
        &self,
        asset: AssetId,
    ) -> Result<
        Option<asset_preview::render_recipe_inspector::RecipeInspectorFrame<'_>>,
        cell_project::ProjectSessionPortError,
    > {
        Ok(ProjectController::render_recipe_author_frame(self, asset))
    }

    fn image_preview(&self, asset: AssetId) -> Option<&ImagePreview> {
        ProjectController::image_preview(self, asset)
    }
    fn image_preview_error(&self, asset: AssetId) -> Option<&str> {
        ProjectController::image_preview_error(self, asset)
    }
    fn request_model_preview(&mut self, asset: AssetId) -> bool {
        ProjectController::request_model_preview(self, asset)
    }
    fn retry_model_preview(&mut self, asset: AssetId) -> bool {
        ProjectController::retry_model_preview(self, asset)
    }
    fn model_preview_data(&self, asset: AssetId) -> Option<Arc<ModelPreviewData>> {
        ProjectController::model_preview_data(self, asset)
    }
    fn model_preview_error(&self, asset: AssetId) -> Option<&str> {
        ProjectController::model_preview_error(self, asset)
    }
    fn request_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        ProjectController::request_material_preview(self, material, model)
    }
    fn retry_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        ProjectController::retry_material_preview(self, material, model)
    }
    fn material_preview_data(&self, asset: AssetId) -> Option<Arc<MaterialPreviewData>> {
        ProjectController::material_preview_data(self, asset)
    }
    fn material_preview_error(&self, asset: AssetId) -> Option<&str> {
        ProjectController::material_preview_error(self, asset)
    }
    fn material_preview_models(&self) -> Vec<(AssetId, String)> {
        ProjectController::material_preview_models(self)
    }
    fn can_modify_project(&self) -> bool {
        ProjectController::can_modify_project(self)
    }
    fn has_pending_operation(&self) -> bool {
        ProjectController::has_pending_operation(self)
    }
}
