//! 已注册的只读资源文档视图；标签页和 GPU 提交归 Shell。
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use editor_ui_shared::EditorKind;
use eui::{DeclarativeUi, UiAction, WidgetId, WidgetRef};
use eui_components::{ImageViewportAction, ViewportNavigationAction};
#[cfg(feature = "pathtrace")]
use std::sync::Arc;

use crate::{
    asset_document::AssetDocument, effect_document::EffectDocument,
    material_document::MaterialDocument, model_document::ModelDocument,
    prefab_document::PrefabDocument, project_port::PreviewProjectPort,
};

pub enum PreviewDocument {
    RenderRecipe(Box<crate::render_recipe_document::RenderRecipeDocument>),
    Asset(Box<AssetDocument>),
    Effect(Box<EffectDocument>),
    Material(Box<MaterialDocument>),
    Model(Box<ModelDocument>),
    Prefab(Box<PrefabDocument>),
}
impl PreviewDocument {
    pub fn create(kind: EditorKind) -> Option<(WidgetRef, Self)> {
        Some(match kind {
            EditorKind::RenderRecipe => {
                let (root, view) = crate::render_recipe_document::RenderRecipeDocument::new();
                (root, Self::RenderRecipe(Box::new(view)))
            }
            EditorKind::Asset => {
                let (root, view) = AssetDocument::new();
                (root, Self::Asset(Box::new(view)))
            }
            EditorKind::Effect => {
                let (root, view) = EffectDocument::new();
                (root, Self::Effect(Box::new(view)))
            }
            EditorKind::Material => {
                let (root, view) = MaterialDocument::new();
                (root, Self::Material(Box::new(view)))
            }
            EditorKind::Model => {
                let (root, view) = ModelDocument::new();
                (root, Self::Model(Box::new(view)))
            }
            EditorKind::Prefab => {
                let (root, view) = PrefabDocument::new();
                (root, Self::Prefab(Box::new(view)))
            }
            _ => return None,
        })
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        active: bool,
    ) {
        match self {
            Self::RenderRecipe(view) => view.sync(ui, port, asset, active),
            Self::Asset(view) => view.sync(ui, port, asset),
            Self::Effect(view) => view.sync(ui, port, asset, active),
            Self::Material(view) => view.sync(ui, port, asset, active),
            Self::Model(view) => view.sync(ui, port, asset, active),
            Self::Prefab(view) => view.sync(ui, port, asset, active),
        }
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        action: &UiAction,
    ) -> bool {
        if let Self::Asset(view) = self {
            return view.action(ui, action);
        }
        let (handled, viewport, resync) = match self {
            Self::RenderRecipe(view) => {
                (view.action(ui, port, asset, action), view.viewport, false)
            }
            Self::Asset(_) => unreachable!(),
            Self::Effect(view) => (view.action(ui, port, asset, action), view.viewport, false),
            Self::Model(view) => return view.action(ui, port, asset, action),
            Self::Material(view) => (view.action(ui, port, asset, action), view.viewport, true),
            Self::Prefab(view) => (view.action(ui, port, asset, action), view.viewport, false),
        };
        if handled
            && resync
            && ImageViewportAction::from_ui(action, viewport).is_none()
            && ViewportNavigationAction::from_ui(action, viewport).is_none()
        {
            self.sync(ui, port, asset, true);
        }
        handled
    }
    pub fn tick(&mut self, ui: &mut DeclarativeUi, dt: f32) {
        match self {
            Self::Asset(_) | Self::RenderRecipe(_) => {}
            Self::Effect(view) => view.tick(ui, dt),
            Self::Model(view) => view.tick(dt),
            Self::Prefab(view) => view.tick(ui, dt),
            Self::Material(_) => {}
        }
    }
    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        match self {
            Self::Asset(_) => {}
            Self::RenderRecipe(view) => view.encode(ui, frame),
            Self::Effect(view) => view.encode(ui, frame),
            Self::Material(view) => view.encode(ui, frame),
            Self::Model(view) => view.encode(ui, frame),
            Self::Prefab(view) => view.encode(ui, frame),
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn set_trace_host_waker(&mut self, wake: eui_winit::HostWaker) {
        match self {
            Self::Model(v) => v.set_host_waker(wake),
            Self::RenderRecipe(v) => v.set_host_waker(wake),
            _ => {}
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn trace_external_cpu_upper_bytes(&self) -> u64 {
        match self {
            Self::Model(v) => v.trace_external_cpu_upper_bytes(),
            Self::RenderRecipe(v) => v.trace_external_cpu_upper_bytes(),
            _ => 0,
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn model_trace_retained_inputs(
        &self,
    ) -> Vec<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
        match self {
            Self::Model(v) => v.model_trace_retained_inputs(),
            _ => Vec::new(),
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn request_model_trace_budget_sync(&mut self) {
        if let Self::Model(v) = self {
            v.request_trace_budget_sync();
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn service_model_trace_view(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
    ) -> bool {
        match self {
            Self::Model(v) => v.service_trace_view(ui, port, asset),
            _ => false,
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn set_trace_other_document_cpu_upper_bytes(&mut self, bytes: u64) {
        match self {
            Self::Model(v) => v.set_trace_other_document_cpu_upper_bytes(bytes),
            Self::RenderRecipe(v) => v.set_trace_other_document_cpu_upper_bytes(bytes),
            _ => {}
        }
    }
    #[cfg(feature = "pathtrace")]
    pub fn retire_trace_after_host_poll(&mut self) -> Result<bool, String> {
        match self {
            Self::Model(v) => v.retire_trace_after_host_poll(),
            Self::RenderRecipe(v) => v.retire_trace_after_host_poll(),
            _ => Ok(false),
        }
    }
    pub fn suspend_gpu_preparation(&mut self) {
        match self {
            Self::Asset(_) => {}
            Self::RenderRecipe(view) => view.suspend_gpu_preparation(),
            Self::Effect(view) => view.suspend_gpu_preparation(),
            Self::Material(view) => view.suspend_gpu_preparation(),
            Self::Model(view) => view.suspend_gpu_preparation(),
            Self::Prefab(view) => view.suspend_gpu_preparation(),
        }
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        match self {
            Self::Asset(_) => Default::default(),
            Self::RenderRecipe(view) => view.gpu_frame_demand(),
            Self::Effect(view) => view.gpu_frame_demand(),
            Self::Material(view) => view.gpu_frame_demand(),
            Self::Model(view) => view.gpu_frame_demand(),
            Self::Prefab(view) => view.gpu_frame_demand(),
        }
    }
    pub fn toolbar(&self) -> Option<WidgetId> {
        match self {
            Self::RenderRecipe(v) => Some(v.toolbar),
            Self::Asset(v) => Some(v.toolbar),
            Self::Effect(v) => Some(v.toolbar),
            Self::Material(v) => Some(v.toolbar),
            Self::Model(_) => None,
            Self::Prefab(v) => Some(v.toolbar),
        }
    }
    pub fn image(&self) -> Option<ExternalImageId> {
        match self {
            Self::Asset(_) => None,
            Self::RenderRecipe(v) => Some(v.image()),
            Self::Effect(v) => Some(v.image()),
            Self::Material(v) => Some(v.image()),
            Self::Model(v) => Some(v.image()),
            Self::Prefab(v) => Some(v.image()),
        }
    }
    pub fn feedback_pending(&self) -> bool {
        match self {
            Self::Asset(_) => false,
            Self::RenderRecipe(v) => v.feedback_pending(),
            Self::Effect(v) => v.feedback_pending(),
            Self::Material(v) => v.feedback_pending(),
            Self::Model(v) => v.feedback_pending(),
            Self::Prefab(v) => v.feedback_pending(),
        }
    }
    pub fn is_playing(&self) -> bool {
        match self {
            Self::Asset(_) | Self::RenderRecipe(_) => false,
            Self::Effect(v) => v.is_playing(),
            Self::Model(v) => v.is_playing(),
            Self::Prefab(v) => v.is_playing(),
            Self::Material(_) => false,
        }
    }
    pub fn is_model_ready(&self) -> bool {
        matches!(self,Self::Model(v) if v.is_ready())
    }
    pub fn is_material_ready(&self) -> bool {
        matches!(self,Self::Material(v) if v.is_ready())
    }
    pub fn is_prefab_ready(&self) -> bool {
        matches!(self,Self::Prefab(v) if v.is_ready())
    }
    pub fn external_command(&self, action: &UiAction) -> Option<&'static str> {
        match self {
            Self::Asset(_) | Self::RenderRecipe(_) => None,
            Self::Material(v) => v.external_command(action),
            _ => None,
        }
    }
    pub fn flush_feedback(&mut self, ui: &mut DeclarativeUi) {
        match self {
            Self::Asset(_) => {}
            Self::RenderRecipe(v) => v.flush_feedback(ui),
            Self::Effect(v) => v.flush_feedback(ui),
            Self::Model(v) => v.flush_feedback(ui),
            Self::Material(v) => v.flush_feedback(ui),
            Self::Prefab(v) => v.acknowledge_feedback(),
        }
    }
    pub fn reflow(&self, ui: &mut DeclarativeUi) -> bool {
        match self {
            Self::Asset(view) => view.reflow(ui),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_previews_build_distinct_local_tool_layers() {
        for kind in [
            EditorKind::Asset,
            EditorKind::RenderRecipe,
            EditorKind::Model,
            EditorKind::Material,
            EditorKind::Effect,
            EditorKind::Prefab,
        ] {
            let (root, view) = PreviewDocument::create(kind).unwrap();
            let mut content = root
                .as_any()
                .downcast_ref::<eui_components::ViewportTools>()
                .map(|tools| tools.content_id());
            root.visit_all_children(&mut |widget| {
                if let Some(tools) = widget
                    .as_any()
                    .downcast_ref::<eui_components::ViewportTools>()
                {
                    content = Some(tools.content_id());
                }
            });
            if kind == EditorKind::Model {
                assert!(view.toolbar().is_none());
                assert!(content.is_none());
            } else {
                assert_ne!(
                    content.expect("registered preview has a local ViewportTools"),
                    view.toolbar().expect("tool layer has a toolbar"),
                );
            }
            assert!(!view.is_playing());
        }
        assert!(PreviewDocument::create(EditorKind::Scene).is_none());
    }
    #[test]
    fn recipe_facade_propagates_cpu_and_budget_demand_but_hidden_is_idle() {
        let (_, mut doc) = PreviewDocument::create(EditorKind::RenderRecipe).unwrap();
        let PreviewDocument::RenderRecipe(view) = &mut doc else {
            unreachable!()
        };
        view.set_frame_demand_for_test(true, true, false);
        assert!(doc.gpu_frame_demand().cpu_preparation_pending);
        assert!(!doc.gpu_frame_demand().budget_deferred);
        let PreviewDocument::RenderRecipe(view) = &mut doc else {
            unreachable!()
        };
        view.set_frame_demand_for_test(true, false, true);
        assert!(!doc.gpu_frame_demand().cpu_preparation_pending);
        assert!(doc.gpu_frame_demand().budget_deferred);
        let PreviewDocument::RenderRecipe(view) = &mut doc else {
            unreachable!()
        };
        view.set_frame_demand_for_test(false, true, true);
        let hidden = doc.gpu_frame_demand();
        assert!(!hidden.cpu_preparation_pending);
        assert!(!hidden.budget_deferred);
    }
}
