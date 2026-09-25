//! Adapts the Shell's single ProjectController to read-only preview frontends.
use crate::project_controller::ProjectController;
use asset_preview::{
    image_decode::ImagePreview, material_data::MaterialPreviewData, model_data::ModelPreviewData,
    project_port::PreviewProjectPort,
};
use db::AssetId;
use std::sync::Arc;

impl PreviewProjectPort for ProjectController {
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
