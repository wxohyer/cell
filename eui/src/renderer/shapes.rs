use super::*;

impl<'a> Renderer<'a> {
    /// 绘制矩形，可选填充与描边
    pub fn draw_rect(&mut self, rect: Rect, fill: Option<Color32>, stroke: Option<StrokeStyle>) {
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        self.builder.add_rect_with_clip(rect, fill, stroke, clip);
    }

    /// 绘制圆角矩形，支持填充与描边。
    pub fn draw_rounded_rect(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        if let Some(radius) = uniform_corner_radius(rounded.normalized_radii()) {
            self.builder
                .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
            return;
        }
        self.builder.add_rounded_rect_aa_with_clip(
            rounded,
            ROUNDED_RECT_SEGMENTS_PER_CORNER,
            feather,
            fill,
            stroke,
            clip,
        );
    }

    /// 绘制带覆盖抗锯齿的圆角矩形。
    ///
    /// 羽化带始终保持一个设备像素宽，避免 Retina 等高 DPI 屏幕上把边缘过度软化。
    pub fn draw_rounded_rect_aa(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        let clip = self.current_clip();
        if let Some(radius) = uniform_corner_radius(rounded.normalized_radii()) {
            self.builder
                .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
            return;
        }
        self.builder.add_rounded_rect_aa_with_clip(
            rounded,
            ROUNDED_RECT_SEGMENTS_PER_CORNER,
            feather,
            fill,
            stroke,
            clip,
        );
    }

    /// 绘制凸多边形，支持填充与描边。
    pub fn draw_polygon(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if points.len() < 3 && stroke.is_none() {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        self.builder
            .add_polygon_with_clip(points, fill, stroke, clip);
    }

    /// 绘制带覆盖抗锯齿的凸多边形。
    pub fn draw_polygon_aa(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if points.len() < 3 && stroke.is_none() {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        let clip = self.current_clip();
        self.builder
            .add_polygon_aa_with_clip(points, feather, fill, stroke, clip);
    }

    /// 绘制逐顶点色凸多边形，颜色在三角形内平滑插值，适用于无分层渐变填充。
    pub fn draw_colored_polygon(&mut self, points: &[(Vec2, Color32)]) {
        if points.len() < 3 {
            return;
        }
        let clip = self.current_clip();
        self.builder.add_colored_polygon_with_clip(points, clip);
    }

    /// 绘制带阴影的凸多边形。常用于绘制带箭头的浮层等元素。
    pub fn draw_polygon_with_shadow(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            self.builder.add_polygon_shadow_with_clip(
                points,
                shadow.offset,
                shadow.spread,
                shadow.blur,
                shadow.color,
                self.current_clip(),
            );
        }

        self.draw_polygon(points, fill, stroke);
    }

    /// 绘制折线，可选择闭合。主要用于勾选标记等轮廓绘制。
    pub fn draw_polyline(&mut self, points: &[Vec2], stroke: StrokeStyle, closed: bool) {
        if points.len() < 2 || stroke.width <= f32::EPSILON {
            return;
        }

        let stroke = Stroke::new(stroke.width, stroke.color);
        let clip = self.current_clip();
        self.builder
            .add_polyline_with_clip(points, stroke, closed, clip);
    }

    /// 将开放折线绘制为连续的实色线芯和双侧透明羽化带。
    ///
    /// 相邻线段共享同一排连接顶点，曲线转折处不会重复叠加；羽化宽度固定为一个
    /// 设备像素，因此可用于需要稳定高 DPI 边缘质量的连接线和轨迹。
    pub fn draw_polyline_aa(&mut self, points: &[Vec2], stroke: StrokeStyle) {
        if points.len() < 2 || stroke.width <= f32::EPSILON {
            return;
        }

        let stroke = Stroke::new(stroke.width, stroke.color);
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        let clip = self.current_clip();
        self.builder
            .add_polyline_aa_with_clip(points, stroke, feather, clip);
    }

    /// 绘制逐点颜色的连续 AA 路径，颜色在相邻采样点之间插值。
    ///
    /// 连接处共享线芯与羽化顶点，羽化宽度为一个物理像素；开放路径两端可独立选择
    /// 圆端帽，闭合路径忽略端帽。最多接收 2048 点，非法或退化输入整条拒绝。
    pub fn draw_colored_polyline_aa(
        &mut self,
        points: &[(Vec2, Color32)],
        width: f32,
        closed: bool,
        round_start: bool,
        round_end: bool,
    ) {
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        let clip = self.current_clip();
        self.builder.add_colored_polyline_aa_with_clip(
            points,
            width,
            feather,
            closed,
            round_start,
            round_end,
            clip,
        );
    }

    /// 绘制带阴影的圆角矩形。阴影参数为 [`Shadow`]，当颜色透明或模糊为零时将跳过阴影绘制。
    pub fn draw_rounded_rect_with_shadow(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            if uniform_corner_radius(rounded.normalized_radii()).is_some() {
                self.builder.add_analytic_rounded_rect_shadow_with_clip(
                    rounded,
                    shadow.offset,
                    shadow.spread,
                    shadow.blur,
                    shadow.color,
                    self.current_clip(),
                );
            } else {
                self.builder.add_rounded_rect_shadow_with_clip(
                    rounded,
                    ROUNDED_RECT_SEGMENTS_PER_CORNER,
                    shadow.offset,
                    shadow.spread,
                    shadow.blur,
                    shadow.color,
                    self.current_clip(),
                );
            }
        }
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        if let Some(radius) = uniform_corner_radius(rounded.normalized_radii()) {
            self.builder
                .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
            return;
        }
        self.builder.add_rounded_rect_aa_with_clip(
            rounded,
            ROUNDED_RECT_SEGMENTS_PER_CORNER,
            feather,
            fill,
            stroke,
            clip,
        );
    }

    /// 绘制圆形，指定中心、半径与可选的填充/描边
    pub fn draw_circle(
        &mut self,
        center: Vec2,
        radius: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if radius <= 0.0 {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        self.builder
            .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
    }

    /// 向全局全屏后处理栈提交一个后处理效果（如液化、辉光等）。
    pub fn push_post_process_effect(&mut self, effect: cell_graphics::UiPostProcessEffect) {
        self.builder.push_post_process_effect(effect);
    }

    /// 向全局全屏液化后处理 Pass 提交单个屏幕逻辑坐标 4 参液化笔刷。
    pub fn push_liquify_brush(&mut self, brush: cell_graphics::UiLiquifyBrush, max_warp: f32) {
        self.builder.push_liquify_brush(brush, max_warp);
    }

    pub fn push_liquify_bulge(&mut self, brush: cell_graphics::UiLiquifyBulgeBrush) {
        self.builder.push_liquify_bulge(brush);
    }
}

#[cfg(test)]
mod circle_aa_tests {
    use super::*;

    #[test]
    fn draw_circle_uses_analytic_aa_quad_instead_of_polygon_fan() {
        let mut atlas = crate::FontAtlas::default();
        let mut renderer = Renderer::new(&mut atlas, None);
        renderer.draw_circle(
            Vec2::new(40.0, 40.0),
            12.0,
            Some(Color32::from_rgb(0x85, 0xb6, 0xff)),
            None,
        );
        let mesh = renderer.into_mesh();
        assert!(!mesh.vertices.is_empty());
        assert!(
            mesh.vertices.len() <= 8,
            "expected analytic AA quad, got {} vertices",
            mesh.vertices.len()
        );
    }
}
