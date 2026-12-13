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
        let (minor, major) = editor_ui_shared::canvas_grid_inks(self.mode, self.palette);
        // 蓝图还要合成节点平移缓存，保留实底且不显示设计器原点轴。
        render::UiGridStyle::author_canvas(
            self.palette.canvas,
            minor,
            major,
            Color32::from_rgba_unmultiplied(0, 0, 0, 0),
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_theme::CanvasColors;

    #[test]
    fn blueprint_grid_matches_author_canvas_in_both_themes() {
        let clear = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        for theme in [eui::Theme::dark(), eui::Theme::light()] {
            let (minor, major) = editor_ui_shared::canvas_grid_inks(theme.mode, theme.palette);
            let grid = CanvasColors::from_theme(&theme).grid_style();
            let designer =
                render::UiGridStyle::author_canvas(clear, minor, major, theme.palette.accent);
            assert_eq!(grid.background, theme.palette.canvas);
            assert_eq!(grid.axis_opacity, 0.);
            assert_eq!(
                grid,
                render::UiGridStyle {
                    background: grid.background,
                    axis_x: grid.axis_x,
                    axis_y: grid.axis_y,
                    axis_opacity: 0.,
                    ..designer
                }
            );

            // Contrast after linear compositing, not just the palette entries. Include
            // the designer artboard as well as the shared workspace background.
            let canvas = theme.palette.canvas;
            let board = match theme.mode {
                eui::ThemeMode::Dark => theme.palette.field,
                eui::ThemeMode::Light => {
                    eui::ThemePalette::blend(theme.palette.surface, theme.palette.field, 0.4)
                }
            };
            for bg in [canvas, board] {
                let contrast = |line: Color32, opacity: f32| {
                    let backdrop = math::Rgba::from(bg).to_array();
                    let ink = math::Rgba::from(line).to_array();
                    let rgb = |i: usize| backdrop[i] + (ink[i] - backdrop[i]) * opacity;
                    let pixel = math::Rgba::new(rgb(0), rgb(1), rgb(2), 1.).to_srgba_unmultiplied();
                    pixel[1].abs_diff(bg.g())
                };
                let fine = contrast(grid.minor_line, grid.minor_opacity);
                let strong = contrast(grid.major_line, grid.major_opacity);
                assert!(fine >= 10 && strong >= fine + 6, "{bg:?}: {fine}/{strong}");
            }
        }
    }
}
