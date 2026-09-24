//! Authorized, immutable Material and optional model versions for a studio preview.
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct MaterialPreviewData {
    pub material: Arc<AssetResourceSnapshot>,
    pub model: Option<Arc<AssetResourceSnapshot>>,
}
