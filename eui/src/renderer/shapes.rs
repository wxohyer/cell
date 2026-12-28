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

    /// 统一绘制支持 4 角独立圆角与 [`crate::SurfaceEffects`]（透明区挖空外阴影、内阴影、噪点、纹理）的圆角表面。
    ///
    /// 当 `effects` 为 `None` 或为空且圆角均匀时自动走既有轻量解析通道，零额外显存与指令开销。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rounded_surface(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
        effects: Option<crate::SurfaceEffects>,
    ) {
        let rounding = rounding.into();
        let active_effects = effects.filter(|e| !e.is_empty() || shadow.is_some());
        let Some(effects) = active_effects else {
            self.draw_rounded_rect_with_shadow(rect, rounding, fill, stroke, shadow);
            return;
        };

        let clip = self.current_clip();
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);

        // 1. 外阴影（支持 show_behind = false 透明区精确挖空）
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            self.builder.add_effect_drop_shadow_with_clip(
                rect,
                rounding,
                shadow.offset,
                shadow.spread,
                shadow.blur,
                shadow.color,
                effects.drop_shadow_show_behind,
                clip,
            );
        }

        // 2. 背景模糊或液态玻璃（互斥）
        if let Some(backdrop) = effects.backdrop {
            self.emit_backdrop_quad(rect, rounding, 0.0, backdrop, true, 0, clip);
        }

        // 3. 填充（4 角独立圆角解析 SDF）
        if fill.is_some_and(|c| c.a() > 0) {
            self.builder
                .add_effect_rounded_rect_with_clip(rect, rounding, feather, fill, None, clip);
        }

        // 3. 噪点叠加层
        if let Some(noise) = effects.noise.filter(|n| n.opacity > f32::EPSILON) {
            let mode = match noise.mode {
                crate::NoiseMode::Mono => 0,
                crate::NoiseMode::Duo => 1,
                crate::NoiseMode::MultiColor => 2,
            };
            self.builder
                .add_effect_noise_with_clip(rect, rounding, mode, noise.size, noise.opacity, clip);
        }

        // 4. 纹理叠加层
        if let Some(texture) = effects.texture.filter(|t| t.opacity > f32::EPSILON) {
            let kind = match texture.kind {
                crate::TextureKind::Paper => 0,
                crate::TextureKind::Linen => 1,
                crate::TextureKind::Dots => 2,
            };
            self.builder.add_effect_texture_with_clip(
                rect,
                rounding,
                kind,
                texture.scale,
                texture.roughness,
                texture.opacity,
                clip,
            );
        }

        // 5. 内阴影
        if let Some(inner) = effects.inner_shadow.filter(crate::InnerShadow::is_visible) {
            self.builder.add_effect_inner_shadow_with_clip(
                rect,
                rounding,
                inner.offset,
                inner.spread,
                inner.blur,
                inner.color,
                clip,
            );
        }

        // 6. 描边
        let stroke = stroke.and_then(|style| (style.width > 0.0).then(|| Stroke::new(style.width, style.color)));
        if stroke.is_some() {
            self.builder
                .add_effect_rounded_rect_with_clip(rect, rounding, feather, None, stroke, clip);
        }
    }

    /// 开启局部离屏模糊层（Phase 2 `LayerBlur`）。
    pub fn begin_filter_layer(
        &mut self,
        bounds: Rect,
        blur: crate::BlurEffect,
    ) -> Option<u32> {
        let gpu_blur = match blur {
            crate::BlurEffect::Uniform { radius } => cell_graphics::UiFilterBlur::Uniform { radius },
            crate::BlurEffect::Progressive {
                start,
                end,
                angle_deg,
            } => cell_graphics::UiFilterBlur::Progressive {
                start,
                end,
                angle_deg,
            },
        };
        self.builder.begin_filter_layer(bounds, gpu_blur)
    }

    /// 结束局部离屏模糊层并提交 Dual Kawase 合成。
    pub fn end_filter_layer(&mut self, id: u32) {
        self.builder.end_filter_layer(id);
    }

    /// 插入共享背景快照抓取屏障（蓝图编辑器 / 同层多卡片 `O(1)` 合批专用）。
    pub fn push_backdrop_snapshot(
        &mut self,
        group_id: u32,
        bounds: Rect,
        max_blur_px: f32,
        need_sharp_src: bool,
    ) -> Option<u32> {
        self.builder.push_backdrop_snapshot(
            cell_graphics::UiBackdropRequest::new(group_id, bounds, max_blur_px, need_sharp_src),
        )
    }

    /// 与 `draw_rounded_surface` 相同，但允许调用方控制是否自带背景快照（蓝图共享快照路径）。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rounded_surface_with_shared_backdrop(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
        effects: Option<crate::SurfaceEffects>,
        emit_snapshot: bool,
        group_id: u32,
    ) {
        self.draw_rounded_surface_with_shared_backdrop_squircle(
            rect, rounding, 0.0, fill, stroke, shadow, effects, emit_snapshot, group_id,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_rounded_surface_with_shared_backdrop_squircle(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        squircle: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
        effects: Option<crate::SurfaceEffects>,
        emit_snapshot: bool,
        group_id: u32,
    ) {
        let rounding = rounding.into();
        let Some(effects) = effects.filter(|e| !e.is_empty()) else {
            self.draw_rounded_rect_with_shadow(rect, rounding, fill, stroke, shadow);
            return;
        };
        let clip = self.current_clip();
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.paint_device_scale().max(1.0e-3);
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            self.builder.add_effect_drop_shadow_with_clip(
                rect,
                rounding,
                shadow.offset,
                shadow.spread,
                shadow.blur,
                shadow.color,
                effects.drop_shadow_show_behind,
                clip,
            );
        }
        if let Some(backdrop) = effects.backdrop {
            self.emit_backdrop_quad(rect, rounding, squircle, backdrop, emit_snapshot, group_id, clip);
        }
        if fill.is_some_and(|c| c.a() > 0) {
            self.builder
                .add_effect_rounded_rect_with_clip(rect, rounding, feather, fill, None, clip);
        }
        if let Some(noise) = effects.noise.filter(|n| n.opacity > f32::EPSILON) {
            let mode = match noise.mode {
                crate::NoiseMode::Mono => 0,
                crate::NoiseMode::Duo => 1,
                crate::NoiseMode::MultiColor => 2,
            };
            self.builder
                .add_effect_noise_with_clip(rect, rounding, mode, noise.size, noise.opacity, clip);
        }
        if let Some(texture) = effects.texture.filter(|t| t.opacity > f32::EPSILON) {
            let kind = match texture.kind {
                crate::TextureKind::Paper => 0,
                crate::TextureKind::Linen => 1,
                crate::TextureKind::Dots => 2,
            };
            self.builder.add_effect_texture_with_clip(
                rect,
                rounding,
                kind,
                texture.scale,
                texture.roughness,
                texture.opacity,
                clip,
            );
        }
        if let Some(inner) = effects.inner_shadow.filter(crate::InnerShadow::is_visible) {
            self.builder.add_effect_inner_shadow_with_clip(
                rect,
                rounding,
                inner.offset,
                inner.spread,
                inner.blur,
                inner.color,
                clip,
            );
        }
        let stroke =
            stroke.and_then(|style| (style.width > 0.0).then(|| Stroke::new(style.width, style.color)));
        if stroke.is_some() {
            self.builder
                .add_effect_rounded_rect_with_clip(rect, rounding, feather, None, stroke, clip);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_backdrop_quad(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        squircle: f32,
        backdrop: crate::BackdropEffect,
        emit_snapshot: bool,
        group_id: u32,
        clip: Option<Rect>,
    ) {
        match backdrop {
            crate::BackdropEffect::BackgroundBlur { blur, saturation } => {
                let gpu_blur = match blur {
                    crate::BlurEffect::Uniform { radius } => {
                        cell_graphics::UiFilterBlur::Uniform { radius }
                    }
                    crate::BlurEffect::Progressive {
                        start,
                        end,
                        angle_deg,
                    } => cell_graphics::UiFilterBlur::Progressive {
                        start,
                        end,
                        angle_deg,
                    },
                };
                let max_blur = gpu_blur.max_radius().clamp(1.0, 100.0);
                if emit_snapshot {
                    let expanded = Rect::from_min_max(
                        rect.min - Vec2::splat(max_blur),
                        rect.max + Vec2::splat(max_blur),
                    );
                    self.builder.push_backdrop_snapshot(
                        cell_graphics::UiBackdropRequest::new(group_id, expanded, max_blur, false),
                    );
                }
                self.builder.add_effect_backdrop_blur_with_clip_and_squircle(
                    rect,
                    rounding,
                    gpu_blur,
                    saturation,
                    squircle,
                    clip,
                );
            }
            crate::BackdropEffect::Glass {
                refraction,
                depth,
                dispersion,
                frost,
                angle_deg,
            } => {
                let max_blur = (frost.clamp(0.0, 1.0) * 28.0).max(4.0);
                if emit_snapshot {
                    let pad = (max_blur + refraction.clamp(0.0, 1.0) * 44.0).ceil();
                    let expanded = Rect::from_min_max(
                        rect.min - Vec2::splat(pad),
                        rect.max + Vec2::splat(pad),
                    );
                    self.builder.push_backdrop_snapshot(
                        cell_graphics::UiBackdropRequest::new(group_id, expanded, max_blur, true),
                    );
                }
                self.builder.add_effect_glass_with_clip_and_squircle(
                    rect,
                    rounding,
                    refraction,
                    depth,
                    dispersion,
                    frost,
                    angle_deg,
                    squircle,
                    clip,
                );
            }
        }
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
