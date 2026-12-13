//! 单个蓝图视图可重建的 GPU 投影。最终不透明视口图像归现有网格目标持有，不创建作者图像或文档状态。
use cell_graphics::{TextureMapping, UiMesh};
use render::core::{
    frame_resources::RendererPreparationOutcome, resource_budget::ResourceBudgetError,
};
use std::sync::Arc;

/// 把不可变 CPU Mesh 和图集来源上传到单视图 GPU 投影，记录准备成功的精确身份。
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

    /// 旧上传不能替代新确认的绘制投影。
    pub fn ready_for(&self, source: &Arc<UiMesh>) -> bool {
        self.source
            .as_ref()
            .is_some_and(|uploaded| Arc::ptr_eq(uploaded, source))
    }

    pub fn prepare(
        &mut self,
        context: &render::RenderContext<'_>,
        font: &eui::SharedFontAtlas,
        images: &eui::SharedImageAtlas,
        source: &Arc<UiMesh>,
        size: math::Vec2,
        translation: math::Vec2,
    ) -> Result<RendererPreparationOutcome, String> {
        // 保留 Host 混合空间。BlueprintGrid 将不透明 Unorm 目标标记为 sRGB 编码，供外层只解码一次；
        // 仅将此附件改为 sRGB 会改变阴影和字形的 Alpha 混合。
        let format = context
            .surface_config()
            .ok_or("蓝图需要已配置的绘图表面")?
            .format;
        let device = context.shared_device();
        if self
            .device
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &device))
            || self.format != Some(format)
        {
            self.renderer = Some(render::UiMeshRenderer::new_with_format(context, format));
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
            // 图集扩容会改变归一化 UV；仅为当前消费者归一化一次，上面的纯像素更新不需重传几何。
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
        let pending = context.device_resources().has_pending_frames();
        let result = renderer
            .prepare_frame(context, font, images, mesh.as_ref())
            .and_then(|()| {
                if renderer.update_viewport_translated(context, size, translation) {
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
        // 只有全部资源准备成功后才发布精确 CPU 身份；队列顺序保证已接纳上传先于离屏烘焙可见。
        self.source = Some(source.clone());
        self.font = Some(font_mapping);
        self.images = Some(image_mapping);
        self.uploads += u64::from(upload);
        Ok(RendererPreparationOutcome::Ready)
    }

    /// 计算当前 GPU 静态图投影与图集版本的组合键，用于复用 `(网格 + 静态图)` 离屏合成纹理。
    pub fn content_key(
        &self,
        font: &eui::SharedFontAtlas,
        images: &eui::SharedImageAtlas,
        translation: math::Vec2,
    ) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let source = self.source.as_ref()?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(source) as usize).hash(&mut hasher);
        self.uploads.hash(&mut hasher);
        self.format.hash(&mut hasher);
        translation.x.to_bits().hash(&mut hasher);
        translation.y.to_bits().hash(&mut hasher);
        let fv = font.borrow().texture_version();
        fv.identity.hash(&mut hasher);
        fv.generation.hash(&mut hasher);
        fv.content_epoch.hash(&mut hasher);
        fv.revision.hash(&mut hasher);
        fv.dimensions.hash(&mut hasher);
        let iv = images.borrow().texture_version();
        iv.identity.hash(&mut hasher);
        iv.generation.hash(&mut hasher);
        iv.content_epoch.hash(&mut hasher);
        iv.revision.hash(&mut hasher);
        iv.dimensions.hash(&mut hasher);
        Some(hasher.finish())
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
        // 仅验证模型上传身份，不表示 GPU 像素验收。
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
