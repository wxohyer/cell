//! Narrow host reads for disposable Model, Material and Effect documents.
//! The host retains the single ProjectSession and author-command authority.
use crate::{
    image_decode::ImagePreview, material_data::MaterialPreviewData, model_data::ModelPreviewData,
};
use db::AssetId;
use std::sync::Arc;

pub trait PreviewProjectPort {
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
