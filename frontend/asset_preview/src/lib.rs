//! 资源预览、临时材质参数表单与派生缩略图生成。
//! ProjectSession 授权、编辑器文档、GPU 设备和帧提交仍归 Host；视图状态均可丢弃。

pub mod asset_document;
pub mod asset_thumbnail;
pub mod document;
pub mod effect_author_inspector;
pub mod effect_document;
pub mod effect_preview;
pub mod fire_editor;
mod fire_effect_preview;
pub mod particle_editor;
pub mod image_decode;
pub mod image_preview;
pub mod image_request;
pub mod image_view_input;
pub mod image_view_state;
pub mod material_data;
pub mod material_document;
pub mod material_inspector;
pub mod material_overlay;
pub mod material_preview;
pub mod material_request;
pub mod model_controls;
pub mod model_data;
pub mod model_document;
pub mod model_hierarchy;
pub mod model_lighting;
pub mod model_preview;
pub mod model_request;
mod model_stage;
pub mod prefab_document;
pub mod preview_read;
pub mod preview_resource_frame;
pub mod project_port;
pub mod registration;
pub mod render_recipe_data;
pub mod render_recipe_document;
pub mod render_recipe_inspector;
pub mod render_recipe_preview;
pub mod thumbnail_cache;
pub mod thumbnail_coordinator;
pub mod thumbnail_interest;
pub mod thumbnail_jobs;
pub mod thumbnail_policy;
pub mod thumbnail_write_queue;
#[cfg(feature = "pathtrace")]
pub mod trace_recipe_data;
#[cfg(feature = "pathtrace")]
pub mod trace_recipe_preview;
pub mod viewport_navigation;

#[cfg(feature = "pathtrace")]
mod trace_viewport;
