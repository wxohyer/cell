//! 拖线期间的端点、类型提示和液化叠加层。互斥间距由 repulsion 求解。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::PinType;
use eui::{Renderer, StrokeStyle, UiLiquifyBulgeBrush};
use math::{Color32, Rect, Vec2};

use super::{
    BlueprintPaint, REPULSION_TIP_RADIUS, Repulsion, WIRE_RING_WIDTH, is_implicit_conversion,
    pin::flow_chevron, style::blend_color,
};
use crate::pin_effects::{PinEffectsTuning, PinFusionConfig, PinRepulsionConfig};

/// 基于距离的形状融合及拖动/释放动画可见连接颈反馈。
pub(crate) struct WireFusion {
    pub cursor_radius: f32,
    pub target_radius: f32,
    pub softness: f32,
    pub strength: f32,
    pub connected: bool,
}
impl WireFusion {
    pub const RANGE: f32 = 48.;

    /// 感应距离以图坐标计，屏幕半径与画布同比缩放。
    pub fn range_for_scale(scale: f32) -> f32 {
        Self::scaled_range(Self::RANGE, scale)
    }

    pub fn scaled_range(range: f32, scale: f32) -> f32 {
        if !scale.is_finite() || scale <= 0. {
            return range;
        }
        range * scale
    }

    /// 当指针靠近兼容引脚时，返回带轻微平滑磁吸偏移的视觉端点；
    /// 连线预览与融合液滴共享此端点，避免松手瞬间跳变。
    #[cfg(test)]
    pub fn magnetic_tip(pointer: Vec2, endpoint: Vec2, scale: f32) -> Vec2 {
        Self::magnetic_tip_with_config(pointer, endpoint, scale, PinFusionConfig::DEFAULT)
    }

    pub fn magnetic_tip_with_config(
        pointer: Vec2,
        endpoint: Vec2,
        scale: f32,
        config: PinFusionConfig,
    ) -> Vec2 {
        let distance = pointer.distance(endpoint);
        if !distance.is_finite() || distance <= 0.001 * scale {
            return endpoint;
        }
        let shape = Self::at_with_config(distance, scale, config);
        if shape.strength <= 0. {
            return pointer;
        }
        let smooth = shape.strength * shape.strength * (3. - 2. * shape.strength);
        let pull = config.magnetic_pull * smooth;
        pointer.lerp(endpoint, pull)
    }

    #[cfg(test)]
    pub fn at(distance: f32, scale: f32) -> Self {
        Self::at_with_config(distance, scale, PinFusionConfig::DEFAULT)
    }

    pub fn at_with_config(distance: f32, scale: f32, config: PinFusionConfig) -> Self {
        // Keep magnetic pull, smooth union and the neck threshold in graph units.
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        let distance = distance / scale;
        let range = config.range;
        let strength = (1. - distance / range).clamp(0., 1.);
        let t = (strength * config.growth_speed).clamp(0., 1.);
        let grow = t * t * (3. - 2. * t);
        let cursor_radius = config.cursor_radius;
        let base_radius = config.target_radius;
        // 光标靠近原 Pin 时吸附增量逐渐收回。
        let separation = (distance / (base_radius * 2.).max(0.001)).clamp(0., 1.);
        let target_radius = base_radius * (1. + config.target_growth * grow * separation);
        // 中心重合时 smooth-min 会增加 k/4，故 k 必须随距离收缩。
        let softness = (config.softness + config.softness_boost * strength)
            .min(distance * config.softness_distance_ratio)
            .clamp(0.1, config.softness_limit);
        // 可见连接颈阈值控制高亮强度；释放资格使用兼容感应范围，并通过动画完成融合。
        let saddle = (distance - cursor_radius - target_radius) * 0.5 - softness * 0.25;
        Self {
            cursor_radius: cursor_radius * scale,
            target_radius: target_radius * scale,
            softness: softness * scale,
            strength,
            connected: distance.is_finite() && distance <= range && saddle <= -1.,
        }
    }
}

impl BlueprintPaint {
    /// 只用距离改变光标与目标的联合形状，不显示周期性目标光环。
    pub fn draw_wire_fusion_overlay(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
    ) {
        Self::draw_wire_fusion_fade(
            renderer, pointer, endpoint, compatible, scale, data_type, 1.,
        );
    }

    /// 在所有引脚覆层之上绘制隐式类型转换提示胶囊，避免被上方引脚或连线遮挡。
    pub(crate) fn draw_wire_conversion_badge(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        from_ty: PinType,
        to_ty: PinType,
        scale: f32,
        tuning: PinEffectsTuning,
    ) {
        if !is_implicit_conversion(from_ty, to_ty) {
            return;
        }
        let shape = WireFusion::at_with_config(pointer.distance(endpoint), scale, tuning.fusion);
        draw_implicit_conversion_badge(
            colors,
            renderer,
            pointer.lerp(endpoint, 0.5),
            from_ty,
            to_ty,
            scale,
            0.55 + 0.45 * shape.strength,
        );
    }

    /// 带目标类型与隐式转换提示的拖拽融合覆盖层。
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_wire_fusion_overlay_with_conversion(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        target_type: Option<PinType>,
        conversion: Option<(PinType, PinType)>,
    ) {
        Self::draw_wire_fusion_fade_with_tuning(
            CanvasColors::default(),
            renderer,
            pointer,
            endpoint,
            compatible,
            scale,
            data_type,
            target_type,
            conversion,
            1.,
            PinEffectsTuning::DEFAULT,
        );
    }

    pub fn draw_wire_fusion_fade(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        opacity: f32,
    ) {
        Self::draw_wire_fusion_fade_with_tuning(
            CanvasColors::default(),
            renderer,
            pointer,
            endpoint,
            compatible,
            scale,
            data_type,
            None,
            None,
            opacity,
            PinEffectsTuning::DEFAULT,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_wire_fusion_fade_with_tuning(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        target_type: Option<PinType>,
        conversion: Option<(PinType, PinType)>,
        opacity: f32,
        tuning: PinEffectsTuning,
    ) {
        let distance = pointer.distance(endpoint);
        let fusion = tuning.fusion.for_pin(data_type);
        let shape = WireFusion::at_with_config(distance, scale, fusion);
        let clamped_opacity = opacity.clamp(0., 1.);
        if compatible == Some(true) {
            let base_color = colors.pin(data_type);
            let fusion_color = match target_type {
                Some(target) if target != data_type => blend_color(
                    base_color,
                    colors.pin(target),
                    fusion.target_color_mix * shape.strength,
                ),
                _ => base_color,
            };
            renderer.draw_sdf_fusion(
                pointer,
                endpoint,
                shape.cursor_radius,
                shape.target_radius,
                shape.softness,
                fusion_color.with_alpha(
                    ((if shape.connected {
                        fusion.joined_alpha
                    } else {
                        fusion.open_alpha
                            + (fusion.joined_alpha - fusion.open_alpha) * shape.strength
                    }) * clamped_opacity) as u8,
                ),
            );
            // 执行流引脚为带方向折线的胶囊，融合期间在目标端保留方向箭头避免形态跳变。
            if data_type == PinType::Flow {
                let interior = colors.surface(Color32::from_rgb(18, 21, 26));
                let target_alpha =
                    ((0.55 + 0.45 * shape.strength) * clamped_opacity * 255.).round() as u8;
                if target_alpha > 0 {
                    let chevron = flow_chevron(endpoint, scale);
                    renderer.draw_polyline(
                        &chevron,
                        StrokeStyle::new(interior.with_alpha(target_alpha), 1.65 * scale),
                        false,
                    );
                }
                let separation = (distance / (11.0 * scale).max(0.001)).clamp(0., 1.);
                let cursor_alpha =
                    (separation * shape.strength * clamped_opacity * 220.).round() as u8;
                if shape.connected && cursor_alpha > 0 {
                    let chevron = flow_chevron(pointer, scale);
                    renderer.draw_polyline(
                        &chevron,
                        StrokeStyle::new(interior.with_alpha(cursor_alpha), 1.5 * scale),
                        false,
                    );
                }
            }
            if let Some((from_ty, to_ty)) = conversion
                && is_implicit_conversion(from_ty, to_ty)
                && clamped_opacity > 0.05
            {
                draw_implicit_conversion_badge(
                    colors,
                    renderer,
                    pointer.lerp(endpoint, 0.5),
                    from_ty,
                    to_ty,
                    scale,
                    clamped_opacity * (0.55 + 0.45 * shape.strength),
                );
            }
        } else if compatible == Some(false) {
            let _ = Self::draw_wire_repulsion_overlay(
                colors,
                renderer,
                Repulsion::new(
                    pointer,
                    (endpoint, target_type.unwrap_or(data_type)),
                    None,
                    scale,
                    tuning.repulsion,
                ),
                scale,
                data_type,
                clamped_opacity,
                tuning.repulsion,
            );
        } else {
            let color = colors.pin(data_type);
            renderer.draw_circle(
                pointer,
                shape.cursor_radius,
                Some(color.with_alpha(22)),
                Some(StrokeStyle::new(
                    color.with_alpha(180),
                    WIRE_RING_WIDTH * scale,
                )),
            );
        }
    }

    /// 线条、端点和液化笔刷共用同一份互斥间距计算结果。
    pub(crate) fn draw_wire_repulsion_overlay(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        effect: Repulsion,
        scale: f32,
        data_type: PinType,
        opacity: f32,
        config: PinRepulsionConfig,
    ) -> Option<UiLiquifyBulgeBrush> {
        let color = colors.pin(data_type);
        let opacity = opacity.clamp(0.0, 1.0);
        let radius = REPULSION_TIP_RADIUS * scale;
        let half = Vec2::splat(radius);
        renderer.draw_rounded_rect(
            Rect::from_min_max(effect.tip - half, effect.tip + half),
            radius,
            Some(color.with_alpha((28.0 * opacity).round() as u8)),
            Some(StrokeStyle::new(
                color.with_alpha((200.0 * opacity).round() as u8),
                WIRE_RING_WIDTH * scale,
            )),
        );

        if opacity <= 0.0 {
            return None;
        }
        Self::push_repulsion_brush(renderer, effect, scale, config)
    }

    pub(crate) fn push_repulsion_brush(
        renderer: &mut Renderer<'_>,
        effect: Repulsion,
        scale: f32,
        config: PinRepulsionConfig,
    ) -> Option<UiLiquifyBulgeBrush> {
        if effect.strength <= 0. {
            return None;
        }

        // 让膨胀集中在相向的轮廓。大画笔跨过整个 Pin 会同时放大背面和两翼。
        let local_radius = if config.brush_limit == 0. {
            config.brush_size
        } else {
            config.brush_size / (config.brush_size / config.brush_limit).hypot(1.)
        };
        let brush = UiLiquifyBulgeBrush {
            pos: effect.center,
            radius: local_radius * scale,
            pressure: config.brush_pressure / 100.0 * effect.strength,
            coefficient: config.coefficient,
            iterations: config.iterations as u32,
        };
        if !brush.is_effective() {
            return None;
        }
        renderer.push_liquify_bulge(brush);
        Some(brush)
    }

    pub(crate) fn draw_repulsion_brush_guide(
        renderer: &mut Renderer<'_>,
        brush: UiLiquifyBulgeBrush,
    ) {
        let ring = Rect::from_center_size(brush.pos, Vec2::splat(2.0 * brush.radius));
        let guide = Color32::from_rgb(224, 247, 255);
        let outline = Color32::from_rgb(21, 32, 44);
        let width = 1.5_f32.min(brush.radius * 0.3);
        // 径向液化保持半径边界和中心位置。描边置于解析圆上，小圆点标记中心。
        renderer.draw_rounded_rect(
            ring,
            brush.radius,
            None,
            Some(StrokeStyle::new(outline, width * 2.0)),
        );
        renderer.draw_rounded_rect(
            ring,
            brush.radius,
            None,
            Some(StrokeStyle::new(guide, width)),
        );
        let dot = 1.75_f32.min(brush.radius * 0.18);
        renderer.draw_circle(brush.pos, dot, Some(guide), None);
    }
}

/// 在拖拽隐式转换连线时于液桥上方绘制紧凑类型转换提示胶囊（如「整数 → 字符串」）。
fn draw_implicit_conversion_badge(
    colors: CanvasColors,
    renderer: &mut Renderer<'_>,
    anchor: Vec2,
    from: PinType,
    to: PinType,
    scale: f32,
    opacity: f32,
) {
    let clamped = opacity.clamp(0., 1.);
    if clamped <= 0.02 {
        return;
    }
    let label = format!("{} → {}", from.label(), to.label());
    let badge_scale = scale.clamp(0.75, 1.35);
    let font_size = 10.5 * badge_scale;
    let pad_x = 7.0 * badge_scale;
    let height = 20.0 * badge_scale;
    let approx_width = label
        .chars()
        .map(|ch| if ch.is_ascii() { 0.58 } else { 1.08 })
        .sum::<f32>()
        * font_size;
    let width = approx_width + pad_x * 2.0 + 4.0 * badge_scale;
    let center = anchor + Vec2::new(0., -(20.0 * badge_scale + height * 0.5));
    let rect = Rect::from_center_size(center, Vec2::new(width, height));
    let accent = colors.pin(to);
    let bg = colors
        .surface(Color32::from_rgb(19, 23, 30))
        .with_alpha((242. * clamped).round() as u8);
    let border = accent.with_alpha((205. * clamped).round() as u8);
    let text_color = colors
        .text(Color32::from_rgb(232, 238, 248))
        .with_alpha((250. * clamped).round() as u8);
    renderer.draw_rounded_rect(
        rect,
        height * 0.45,
        Some(bg),
        Some(StrokeStyle::new(border, 1.1 * badge_scale)),
    );
    renderer.draw_text(
        Vec2::new(rect.min.x + pad_x, rect.min.y + 3.5 * badge_scale),
        &label,
        text_color,
        font_size,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::super::pin_color;
    use super::*;
    #[test]
    fn fusion_and_release_keep_the_source_pin_type_color() {
        let mut font = eui::FontAtlas::default();
        for kind in [
            PinType::String,
            PinType::Text,
            PinType::Boolean,
            PinType::Number,
        ] {
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_fusion_overlay(
                &mut renderer,
                Vec2::new(20., 20.),
                Vec2::new(32., 20.),
                Some(true),
                1.,
                kind,
            );
            BlueprintPaint::draw_wire_fusion_fade(
                &mut renderer,
                Vec2::new(32., 20.),
                Vec2::new(32., 20.),
                Some(true),
                1.,
                kind,
                0.5,
            );
            let mesh = renderer.into_mesh();
            let expected = pin_color(kind).to_rgba();
            assert_eq!(mesh.vertices.len(), 8);
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.color.to_rgba()[..3] == expected[..3])
            );
        }
    }

    #[test]
    fn coincident_fusion_matches_original_pin_including_smooth_min_expansion() {
        for scale in [0.25, 0.5, 1., 2.] {
            let shape = WireFusion::at(0., scale);
            assert_eq!(shape.cursor_radius, 5.5 * scale);
            assert_eq!(shape.target_radius, 5.5 * scale);
            // 相同圆盘中心重合时，GPU 场半径为 r + k/4。
            let actual_radius = shape.target_radius + shape.softness * 0.25;
            assert!((actual_radius / scale - 5.5).abs() < 0.03);
            assert!(shape.connected);
        }
    }

    #[test]
    fn default_fusion_joins_at_close_range_and_limits_growth_to_fourteen_percent() {
        let near = WireFusion::at(12., 1.);
        assert!(near.connected);
        assert!(!WireFusion::at(18.5, 1.).connected);
        for i in 0..=37 {
            let shape = WireFusion::at(i as f32 * 0.5, 1.);
            assert!(shape.target_radius <= 5.5 * 1.14);
        }
        assert!((near.target_radius / 5.5 - 1.14).abs() < 0.0001);
    }

    #[test]
    fn fusion_range_adapts_to_zoom_and_magnetic_tip_pulls_smoothly() {
        assert_eq!(WireFusion::range_for_scale(1.0), 48.0);
        assert_eq!(WireFusion::range_for_scale(0.5), 24.0);
        assert_eq!(WireFusion::range_for_scale(0.2), 9.6);
        assert_eq!(WireFusion::range_for_scale(2.0), 96.0);
        assert_eq!(WireFusion::range_for_scale(3.0), 144.0);

        let endpoint = Vec2::new(100.0, 50.0);
        let far = endpoint + Vec2::new(48.0, 0.0);
        assert_eq!(WireFusion::magnetic_tip(far, endpoint, 1.0), far);

        let mid = endpoint + Vec2::new(10.0, 0.0);
        let pulled = WireFusion::magnetic_tip(mid, endpoint, 1.0);
        assert!(pulled.x < mid.x && pulled.x > endpoint.x);
        assert_eq!(pulled.y, endpoint.y);

        assert_eq!(WireFusion::magnetic_tip(endpoint, endpoint, 1.0), endpoint);
    }

    #[test]
    fn flow_fusion_preserves_chevron_and_implicit_conversion_blends_with_badge() {
        let mut font = eui::FontAtlas::default();
        // Flow 融合除 SDF Quad 外，应叠加执行流方向折线避免圆形吞掉箭头。
        let mut flow_renderer = Renderer::new(&mut font, None);
        BlueprintPaint::draw_wire_fusion_overlay_with_conversion(
            &mut flow_renderer,
            Vec2::new(20.0, 20.0),
            Vec2::new(34.0, 20.0),
            Some(true),
            1.0,
            PinType::Flow,
            Some(PinType::Flow),
            None,
        );
        let flow_mesh = flow_renderer.into_mesh();
        assert!(flow_mesh.vertices.iter().any(|v| v.mode < -3.5));
        assert!(
            flow_mesh.vertices.len() > 4,
            "Flow fusion should preserve directional chevron strokes"
        );

        // 隐式转换（Integer -> String）应触发颜色混合并绘制转换提示胶囊与文字。
        assert!(is_implicit_conversion(PinType::Integer, PinType::String));
        assert!(!is_implicit_conversion(PinType::Integer, PinType::Integer));
        assert!(!is_implicit_conversion(PinType::Any, PinType::String));

        let mut conv_renderer = Renderer::new(&mut font, None);
        BlueprintPaint::draw_wire_fusion_overlay_with_conversion(
            &mut conv_renderer,
            Vec2::new(20.0, 20.0),
            Vec2::new(34.0, 20.0),
            Some(true),
            1.0,
            PinType::Integer,
            Some(PinType::String),
            Some((PinType::Integer, PinType::String)),
        );
        let conv_mesh = conv_renderer.into_mesh();
        let sdf_vertex = conv_mesh
            .vertices
            .iter()
            .find(|v| v.mode < -3.5)
            .expect("should emit SDF fusion quad");
        assert_ne!(
            sdf_vertex.color.to_rgba()[..3],
            pin_color(PinType::Integer).to_rgba()[..3],
            "implicit conversion should blend source and target pin colors"
        );
        assert!(
            !conv_mesh.glyphs.is_empty(),
            "implicit conversion should render a type conversion badge"
        );
    }

    #[test]
    fn incompatible_pin_uses_one_zoom_scaled_midpoint_brush() {
        let endpoint = Vec2::new(100.0, 50.0);
        let mut font = eui::FontAtlas::default();
        for (scale, separation) in [(0.5, 8.0), (1.0, 16.0), (3.0, 48.0), (1.0, 0.0)] {
            let pointer = endpoint + Vec2::new(separation, 0.0);
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_fusion_overlay(
                &mut renderer,
                pointer,
                endpoint,
                Some(false),
                scale,
                PinType::Integer,
            );
            let mesh = renderer.into_mesh();
            assert!(!mesh.vertices.is_empty());
            assert!(mesh.vertices.iter().all(|v| v.mode < 13.5));
            let [eui::UiPostProcessEffect::LiquifyBulge(brushes)] =
                mesh.post_process.effects.as_slice()
            else {
                panic!("expected a radial liquify effect");
            };
            assert_eq!(brushes.len(), 1);
            let brush = brushes[0];
            let offset = if separation == 0. {
                -6.65 * scale
            } else {
                separation * 0.5
            };
            assert!(brush.pos.distance(endpoint + Vec2::new(offset, 0.)) < 0.001);
            // 用户设定的平滑上限应限制实际半径。
            assert!((brush.radius / scale - 38. / (38_f32 / 15.083334).hypot(1.)).abs() < 0.001);
            assert!(brush.pressure > 0. && brush.pressure <= 0.67);
            assert_eq!(brush.coefficient, 0.77);
            assert_eq!(brush.iterations, 2);
        }
    }

    #[test]
    fn repulsion_brush_limit_changes_radius_without_moving_the_brush() {
        let mut font = eui::FontAtlas::default();
        let mut tuning = PinEffectsTuning::DEFAULT;
        let effect = Repulsion::new(
            Vec2::new(12., 0.),
            (Vec2::ZERO, PinType::Boolean),
            None,
            1.,
            tuning.repulsion,
        );
        let mut previous = 0.;
        for limit in [4., 26. / 3., 16., 0.] {
            tuning.set(
                crate::pin_effects::PinEffectParameter::RepulsionBrushLimit,
                limit,
            );
            let mut renderer = Renderer::new(&mut font, None);
            let brush =
                BlueprintPaint::push_repulsion_brush(&mut renderer, effect, 1., tuning.repulsion)
                    .unwrap();
            assert_eq!(brush.pos, effect.center);
            assert!(brush.radius > previous);
            if limit == 0. {
                assert_eq!(brush.radius, tuning.repulsion.brush_size);
            } else {
                assert!(brush.radius < limit);
            }
            previous = brush.radius;
        }
    }

    #[test]
    fn disabled_repulsion_leaves_the_same_raw_tip_and_skips_post_processing() {
        use crate::pin_effects::PinEffectParameter;

        let endpoint = Vec2::new(100.0, 50.0);
        let pointer = endpoint + Vec2::new(16.0, 0.0);
        let mut font = eui::FontAtlas::default();
        let mut draw = |target, tuning: PinEffectsTuning| {
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_repulsion_overlay(
                Default::default(),
                &mut renderer,
                Repulsion::new(
                    pointer,
                    (target, PinType::Integer),
                    None,
                    1.,
                    tuning.repulsion,
                ),
                1.0,
                PinType::Integer,
                1.0,
                tuning.repulsion,
            );
            renderer.into_mesh()
        };

        let baseline = draw(endpoint, PinEffectsTuning::DEFAULT);
        assert!(!baseline.post_process.is_empty());
        let (min, max) = baseline
            .vertices
            .iter()
            .fold((pointer, pointer), |(min, max), vertex| {
                let pos = vertex.pos;
                (
                    Vec2::new(min.x.min(pos.x), min.y.min(pos.y)),
                    Vec2::new(max.x.max(pos.x), max.y.max(pos.y)),
                )
            });
        let center = min.lerp(max, 0.5);
        assert!(center.distance(pointer) < 0.001);
        for &parameter in PinEffectParameter::ALL.iter().filter(|parameter| {
            parameter.group() == crate::pin_effects::PinEffectGroup::Repulsion
                && **parameter != PinEffectParameter::RepulsionRange
                && **parameter != PinEffectParameter::RepulsionBrushLimit
                && **parameter != PinEffectParameter::RepulsionMinGap
                && **parameter != PinEffectParameter::RepulsionFusionPressure
        }) {
            let mut tuning = PinEffectsTuning::DEFAULT;
            assert!(tuning.set(parameter, 0.0));
            let mesh = draw(endpoint, tuning);
            assert_eq!(mesh.vertices, baseline.vertices);
            assert!(mesh.post_process.is_empty());
        }

        let far = draw(endpoint - Vec2::new(64.0, 0.0), PinEffectsTuning::DEFAULT);
        assert!(far.post_process.is_empty());
    }
}
