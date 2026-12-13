use math::{Color32, Rect, Vec2};

/// 复用统一的 GPU 网格渲染目标与脏键缓存；每个文档独立持有目标，分屏互不覆盖。
pub struct BlueprintGrid {
    pub image: cell_graphics::paint_image::ExternalImageId,
    target: render::UiGridTarget,
}
impl Default for BlueprintGrid {
    fn default() -> Self {
        Self {
            image: cell_graphics::paint_image::ExternalImageId::new(),
            target: render::UiGridTarget::default(),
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
            pattern: render::UiGridPattern::Lines,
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
    pub fn invalidate(&mut self) {
        self.target.invalidate();
    }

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
        self.encode_styled_with_key(frame, bounds, origin, scale, mesh, None, style)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_styled_with_key(
        &mut self,
        frame: &mut BlueprintGpuFrame<'_, '_>,
        bounds: Rect,
        origin: Vec2,
        scale: f32,
        mesh: Option<&render::UiMeshRenderer>,
        mesh_key: Option<u64>,
        style: render::UiGridStyle,
    ) -> Result<(), String> {
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. || !scale.is_finite() || scale <= 0. {
            return Ok(());
        }
        let _ = self.target.encode_with_mesh_key(
            frame.context,
            frame.encoder,
            frame.images,
            self.image,
            frame.scale_factor,
            bounds,
            (bounds.min - origin) / scale,
            scale,
            style,
            mesh,
            mesh_key,
        )?;
        Ok(())
    }
}
