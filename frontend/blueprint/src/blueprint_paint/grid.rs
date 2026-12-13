use math::{Color32, Rect, Vec2};

/// 复用现有蓝图应用的 GPU 网格渲染器与 shader；每个文档独立持有目标，分屏互不覆盖。
pub struct BlueprintGrid {
    pub image: cell_graphics::paint_image::ExternalImageId,
    device: Option<std::sync::Arc<wgpu::Device>>,
    renderer: Option<render::UiGridRenderer>,
    format: Option<wgpu::TextureFormat>,
}
impl Default for BlueprintGrid {
    fn default() -> Self {
        Self {
            image: cell_graphics::paint_image::ExternalImageId::new(),
            device: None,
            renderer: None,
            format: None,
        }
    }
}
pub fn grid_style() -> render::UiGridStyle {
    crate::blueprint_theme::CanvasColors::default().grid_style()
}
impl crate::blueprint_theme::CanvasColors {
    pub(crate) fn grid_style(self) -> render::UiGridStyle {
        // 网格着色器在线性空间先叠加次线，再叠加主线。深色模式限制叠加后的亮度。
        let (minor_line, major_line) = match self.mode {
            eui::ThemeMode::Dark => (self.palette.surface, self.palette.elevated),
            eui::ThemeMode::Light => (self.outline(), self.palette.muted),
        };
        render::UiGridStyle {
            background: self.palette.canvas,
            minor_line,
            major_line,
            axis_x: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            axis_y: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            minor_opacity: 0.24,
            major_opacity: 0.34,
            axis_opacity: 0.0,
            major_interval: 4.0,
            minor_line_width: 0.48,
            minor_line_total_width: 0.9,
            major_line_width: 0.68,
            major_line_total_width: 1.4,
        }
    }
}
/// 蓝图画布 GPU 编码帧上下文，使蓝图前端不依赖具体窗口宿主（如 `eui_winit`）。
pub struct BlueprintGpuFrame<'a, 'ctx> {
    pub context: &'a render::core::context::RenderContext<'ctx>,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub pins: &'a mut render::core::resource_budget::FramePins,
    pub images: &'a mut render::ui::external_image::ExternalImageRegistry,
    pub resources: &'a mut render::core::frame_resources::FrameResourceBudget,
    pub scale_factor: f32,
}

impl BlueprintGrid {
    pub fn encode_with_mesh(
        &mut self,
        frame: &mut BlueprintGpuFrame<'_, '_>,
        bounds: Rect,
        origin: Vec2,
        scale: f32,
        mesh: Option<&render::UiMeshRenderer>,
    ) -> Result<(), String> {
        self.encode_styled(frame, bounds, origin, scale, mesh, grid_style())
    }

    pub(crate) fn encode_styled(
        &mut self,
        frame: &mut BlueprintGpuFrame<'_, '_>,
        bounds: Rect,
        origin: Vec2,
        scale: f32,
        mesh: Option<&render::UiMeshRenderer>,
        style: render::UiGridStyle,
    ) -> Result<(), String> {
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. || !scale.is_finite() || scale <= 0. {
            return Ok(());
        }
        let format = frame
            .context
            .surface_config()
            .ok_or("网格需要已配置的绘图表面")?
            .format;
        let device = frame.context.shared_device();
        if self
            .device
            .as_ref()
            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &device))
            || self.format != Some(format)
        {
            self.renderer = Some(render::UiGridRenderer::new(frame.context));
            self.device = Some(device);
            self.format = Some(format);
        }
        let width = (size.x * frame.scale_factor).ceil().max(1.) as u32;
        let height = (size.y * frame.scale_factor).ceil().max(1.) as u32;
        use render::ui::external_image::ExternalImageEncoding;
        // 缓存与动态路径使用同一 Host 混合空间；不透明 Unorm 层含显示编码像素，须标记来源，sRGB 附件采样时已自动解码。
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedOpaque
        };
        let target = match frame.images.get(self.image) {
            Some(target)
                if target.size() == (width, height)
                    && target.format() == format
                    && target.encoding() == encoding =>
            {
                target.clone()
            }
            _ => frame
                .images
                .create_target_with_encoding(self.image, width, height, format, encoding)
                .map_err(|e| e.to_string())?,
        };
        let grid = self.renderer.as_mut().ok_or("网格渲染器未初始化")?;
        grid.set_srgb_encoded_output(encoding == ExternalImageEncoding::SrgbEncodedOpaque);
        grid.update_state(
            frame.context,
            render::UiGridState::new(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(width as f32, height as f32)),
                (bounds.min - origin) / scale,
                scale * frame.scale_factor,
            )
            .with_style(style)
            .with_device_scale_factor(frame.scale_factor),
        );
        if let Some(mesh) = mesh {
            // 单个不透明目标保留网格→连线→节点顺序，避免额外 Alpha 合成层或第二张视口尺寸纹理。
            mesh.encode_to_view_with_grid(
                frame.encoder,
                target.view(),
                wgpu::Color::TRANSPARENT,
                Some(grid),
            );
            return Ok(());
        }
        let mut pass = frame
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cell-editor.blueprint-grid"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        grid.draw(&mut pass);
        Ok(())
    }
}
