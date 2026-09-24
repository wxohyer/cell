//! A rebuildable GPU projection for one Blueprint view. The existing grid target
//! owns the final opaque viewport image; no authored image or document state is created.
use cell_graphics::{TextureMapping, UiMesh};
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

    pub fn prepare(
        &mut self,
        frame: &eui_winit::UiGpuFrame<'_>,
        font: &eui::SharedFontAtlas,
        images: &eui::SharedImageAtlas,
        source: &Arc<UiMesh>,
        size: math::Vec2,
        translation: math::Vec2,
    ) -> Result<(), String> {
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
        renderer.update_font_atlas(frame.context, font);
        renderer.update_image_atlas(frame.context, images);
        if self
            .source
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, source))
            || self.font != Some(font_mapping)
            || self.images != Some(image_mapping)
        {
            // Atlas growth changes normalized UVs; normalize once for this consumer.
            // Pixel-only atlas updates above do not require geometry to be uploaded again.
            let mut font = font.borrow_mut();
            let images = images.borrow();
            let mut paint = eui::Renderer::new(&mut font, Some(&images));
            paint
                .draw_mesh(source)
                .map_err(|error| format!("蓝图绘制缓存失效: {error:?}"))?;
            renderer.upload_mesh(frame.context, &paint.into_mesh());
            self.source = Some(source.clone());
            self.font = Some(font_mapping);
            self.images = Some(image_mapping);
            self.uploads += 1;
        }
        if !renderer.update_viewport_translated(frame.context, size, translation) {
            return Err("蓝图视口变换无效".into());
        }
        Ok(())
    }

    pub fn renderer(&self) -> &render::UiMeshRenderer {
        self.renderer.as_ref().unwrap()
    }
}
