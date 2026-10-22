//! Narrow host reads for disposable Model, Material and Effect documents.
//! The host retains the single ProjectSession and author-command authority.
use crate::{
    image_decode::ImagePreview, material_data::MaterialPreviewData, model_data::ModelPreviewData,
};
use db::AssetId;
use std::sync::Arc;

pub trait PreviewProjectPort {
    /// Authorized project setting. None means transiently unavailable; never an enable grant.
    fn model_trace_enabled(&mut self) -> Result<Option<bool>, String> {
        Ok(Some(false))
    }
    #[cfg(feature = "pathtrace")]
    fn request_model_trace_preview(
        &mut self,
        _asset: AssetId,
        _parameters: &cell_3d::render_recipe::RenderRecipeParameters,
        _pose: &crate::model_data::ModelTracePose,
        _generation: u64,
    ) -> bool {
        false
    }
    #[cfg(feature = "pathtrace")]
    fn clear_model_trace_preview(&mut self, _asset: AssetId) {}
    #[cfg(feature = "pathtrace")]
    fn model_trace_preview_data(
        &self,
        _asset: AssetId,
    ) -> Option<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
        None
    }
    #[cfg(feature = "pathtrace")]
    fn model_trace_preview_error(&self, _asset: AssetId) -> Option<&str> {
        None
    }
    #[cfg(feature = "pathtrace")]
    fn set_model_trace_external_cpu_bytes(&mut self, _bytes: u64) {}
    #[cfg(feature = "pathtrace")]
    fn set_model_trace_cpu_residency(
        &mut self,
        bytes: u64,
        _inputs: &[Arc<crate::trace_recipe_data::TraceRecipePreviewData>],
    ) {
        self.set_model_trace_external_cpu_bytes(bytes);
    }
    fn retry_effect_author(&mut self, _asset: AssetId) -> Result<(), String> {
        Err("当前 Host 未提供 Effect 作者读取".into())
    }
    fn verify_effect_write(&mut self) -> Result<(), String> {
        Err("当前 Host 未提供命令结果核实".into())
    }
    fn request_effect_author(
        &mut self,
        _asset: Option<AssetId>,
        _lease: crate::effect_author_inspector::EffectViewLease,
    ) {
    }
    fn effect_author_frame(
        &self,
        _asset: AssetId,
    ) -> Option<crate::effect_author_inspector::EffectAuthorFrame<'_>> {
        None
    }
    fn apply_effect_author(
        &mut self,
        _request: crate::effect_author_inspector::EffectApplyRequest,
    ) -> Result<(), String> {
        Err("当前 Host 未提供 Effect 作者命令".into())
    }
    fn take_effect_author_receipt(
        &mut self,
    ) -> Option<(
        crate::effect_author_inspector::EffectAuthorVersion,
        crate::effect_author_inspector::EffectViewLease,
        crate::effect_author_inspector::EffectSubmissionResult,
    )> {
        None
    }

    /// Default unsupported keeps old Hosts compiling while they add one authorized read task.
    fn request_render_recipe_author(
        &mut self,
        _asset: AssetId,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        Err(cell_project::ProjectSessionPortError::new(
            cell_project::ProjectSessionErrorCode::Unsupported,
            "recipe author read",
            "recipe author read is unavailable",
        ))
    }
    /// Explicit user retry, distinct from memoized per-frame read interest.
    fn retry_render_recipe_author(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        self.request_render_recipe_author(asset)
    }
    fn render_recipe_author_frame(
        &self,
        _asset: AssetId,
    ) -> Result<
        Option<crate::render_recipe_inspector::RecipeInspectorFrame<'_>>,
        cell_project::ProjectSessionPortError,
    > {
        Err(cell_project::ProjectSessionPortError::new(
            cell_project::ProjectSessionErrorCode::Unsupported,
            "recipe author frame",
            "recipe author frame is unavailable",
        ))
    }
    fn request_render_recipe_preview(&mut self, _asset: AssetId) -> bool {
        false
    }
    /// Current authorized author/read-key baseline, never derived from last-good preview data.
    fn render_recipe_preview_baseline(
        &self,
        _asset: AssetId,
    ) -> Option<crate::render_recipe_data::RecipePreviewBaseline> {
        None
    }
    fn render_recipe_preview_baseline_state(
        &self,
        asset: AssetId,
    ) -> crate::render_recipe_data::RecipePreviewBaselineState {
        use crate::render_recipe_data::RecipePreviewBaselineState as State;
        self.render_recipe_preview_baseline(asset)
            .map(State::Ready)
            .unwrap_or(State::Unavailable)
    }
    fn render_recipe_preview_data(
        &self,
        _asset: AssetId,
    ) -> Option<Arc<crate::render_recipe_data::RecipePreviewData>> {
        None
    }
    fn render_recipe_preview_error(&self, _asset: AssetId) -> Option<&str> {
        None
    }
    #[cfg(feature = "pathtrace")]
    fn request_render_recipe_trace_preview(&mut self, _asset: AssetId) -> bool {
        false
    }
    #[cfg(feature = "pathtrace")]
    fn clear_render_recipe_trace_preview(&mut self, _asset: AssetId) {}
    #[cfg(feature = "pathtrace")]
    fn render_recipe_trace_preview_data(
        &self,
        _asset: AssetId,
    ) -> Option<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
        None
    }
    #[cfg(feature = "pathtrace")]
    fn render_recipe_trace_preview_error(&self, _asset: AssetId) -> Option<&str> {
        None
    }
    #[cfg(feature = "pathtrace")]
    fn set_render_recipe_trace_external_cpu_bytes(&mut self, _bytes: u64) {}
    fn image_preview(&self, asset: AssetId) -> Option<&ImagePreview>;
    fn image_preview_error(&self, asset: AssetId) -> Option<&str>;
    fn request_model_preview(&mut self, asset: AssetId) -> bool;
    fn retry_model_preview(&mut self, asset: AssetId) -> bool;
    fn model_preview_data(&self, asset: AssetId) -> Option<Arc<ModelPreviewData>>;
    fn model_preview_error(&self, asset: AssetId) -> Option<&str>;
    fn request_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool;
    fn retry_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool;
    fn material_preview_data(&self, asset: AssetId) -> Option<Arc<MaterialPreviewData>>;
    fn material_preview_error(&self, asset: AssetId) -> Option<&str>;
    fn material_preview_models(&self) -> Vec<(AssetId, String)>;
    fn can_modify_project(&self) -> bool;
    fn has_pending_operation(&self) -> bool;
}
