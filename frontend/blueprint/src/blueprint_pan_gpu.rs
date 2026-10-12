//! A rebuildable GPU projection for one Blueprint view. The existing grid target
//! owns the final opaque viewport image; no authored image or document state is created.
use cell_graphics::{TextureMapping, UiMesh};
use render::core::{
    frame_resources::RendererPreparationOutcome, resource_budget::ResourceBudgetError,
};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct PanGpu {
    device: Option<Arc<wgpu::Device>>,
    format: Option<wgpu::TextureFormat>,
    renderer: Option<render::UiMeshRenderer>,
    source: Option<Arc<UiMesh>>,
    font: Option<TextureMapping>,
    images: Option<TextureMapping>,
    pub uploads: u64,
}

impl PanGpu {
    pub fn invalidate(&mut self) {
        self.source = None;
    }
    pub fn ready(&self) -> bool {
        self.source.is_some()
    }

    /// An older upload cannot stand in for a newly confirmed paint projection.
    pub fn ready_for(&self, source: &Arc<UiMesh>) -> bool {
        self.source
            .as_ref()
            .is_some_and(|uploaded| Arc::ptr_eq(uploaded, source))
    }

    pub fn prepare(
        &mut self,
        frame: &eui_winit::UiGpuFrame<'_>,
        font: &eui::SharedFontAtlas,
        images: &eui::SharedImageAtlas,
        source: &Arc<UiMesh>,
        size: math::Vec2,
        translation: math::Vec2,
    ) -> Result<RendererPreparationOutcome, String> {
        // Keep the host blend space. BlueprintGrid tags an opaque Unorm target
        // as sRGB-encoded so the outer consumer decodes it exactly once; changing
        // only this attachment to sRGB would change shadow/glyph alpha blending.
        let format = frame
            .context
            .surface_config()
            .ok_or("蓝图需要已配置的绘图表面")?
            .format;
        let device = frame.context.shared_device();
        if self
            .device
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &device))
            || self.format != Some(format)
        {
            self.renderer = Some(render::UiMeshRenderer::new_with_format(
                frame.context,
                format,
            ));
            self.device = Some(device);
            self.format = Some(format);
            self.source = None;
        }
        let font_mapping = font.borrow().texture_version().mapping();
        let image_mapping = images.borrow().texture_version().mapping();
        let renderer = self.renderer.as_mut().unwrap();
        renderer.begin_frame();
        let upload = self
            .source
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, source))
            || self.font != Some(font_mapping)
            || self.images != Some(image_mapping);
        let mesh = if upload {
            // Atlas growth changes normalized UVs; normalize once for this consumer.
            // Pixel-only atlas updates above do not require geometry to be uploaded again.
            let mut font = font.borrow_mut();
            let images = images.borrow();
            let mut paint = eui::Renderer::new(&mut font, Some(&images));
            paint
                .draw_mesh(source)
                .map_err(|error| format!("蓝图绘制缓存失效: {error:?}"))?;
            Some(paint.into_mesh())
        } else {
            None
        };
        let pending = frame.context.device_resources().has_pending_frames();
        let result =
            renderer
                .prepare_frame(frame.context, font, images, mesh.as_ref())
                .and_then(|()| {
                    if renderer.update_viewport_translated(frame.context, size, translation) {
                        Ok(())
                    } else {
                        Err(renderer.resource_error().unwrap_or(
                            ResourceBudgetError::LimitExceeded("invalid Blueprint viewport"),
                        ))
                    }
                });
        if let Err(error) = result {
            self.source = None;
            if pending
                && matches!(
                    error,
                    ResourceBudgetError::Busy
                        | ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
                )
            {
                return Ok(RendererPreparationOutcome::Deferred(error));
            }
            return Err(format!("蓝图 GPU 准备失败: {error}"));
        }
        // Publish exact CPU identity only after every resource preparation succeeds.
        // Queue ordering makes these admitted uploads visible before the offscreen bake.
        self.source = Some(source.clone());
        self.font = Some(font_mapping);
        self.images = Some(image_mapping);
        self.uploads += u64::from(upload);
        Ok(RendererPreparationOutcome::Ready)
    }

    pub fn renderer(&self) -> &render::UiMeshRenderer {
        self.renderer.as_ref().unwrap()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "blueprint_pan_gpu_readiness_tests.rs"]
mod readiness_tests;

#[cfg(test)]
mod property_projection_tests {
    use super::*;
    use crate::blueprint_pan_cache::PanCache;
    use blueprint_editor::{BlueprintEditor, NodeProperty, NodeTemplate};
    use math::Vec2;

    #[test]
    fn confirmed_print_property_requires_the_current_mesh_not_an_older_upload() {
        let mut document = BlueprintEditor::new();
        let print = document.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        let document = Arc::new(document);
        let mut font = eui::FontAtlas::default();
        let mut cache = PanCache::default();
        assert!(cache.prepare(
            &mut eui::Renderer::new(&mut font, None),
            &document,
            0,
            Some(print),
            1.
        ));
        let old = cache.mesh().clone();
        // Model upload identity only; this test does not claim GPU pixel acceptance.
        let mut gpu = PanGpu {
            source: Some(old.clone()),
            ..Default::default()
        };
        assert!(gpu.ready_for(&old));
        let mut confirmed = (*document).clone();
        let NodeProperty::PrintString(settings) = &mut confirmed.node_mut(print).unwrap().property
        else {
            panic!("Print String property");
        };
        settings.text = "P6Web42".into();
        let confirmed = Arc::new(confirmed);
        assert!(cache.prepare(
            &mut eui::Renderer::new(&mut font, None),
            &confirmed,
            0,
            Some(print),
            1.
        ));
        assert!(!Arc::ptr_eq(&old, cache.mesh()));
        assert!(gpu.ready(), "the old uploaded layer still exists");
        assert!(
            !gpu.ready_for(cache.mesh()),
            "old Hello Cell upload must not hide the confirmed CPU paint"
        );
        assert_eq!((cache.node_rebuilds, cache.wire_rebuilds), (2, 1));
        gpu.source = Some(cache.mesh().clone());
        assert!(gpu.ready_for(cache.mesh()));
    }
}
