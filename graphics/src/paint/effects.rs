//! 表面视觉特效图元构建器（4 角独立圆角 SDF、透明挖空外阴影、内阴影、噪点、纹理）。

use super::*;
use crate::effect::{
    EFFECT_BACKDROP_BLUR_MODE, EFFECT_DROP_SHADOW_MODE, EFFECT_GLASS_MODE,
    EFFECT_INNER_SHADOW_MODE, EFFECT_NOISE_MODE, EFFECT_ROUNDED_FILL_MODE,
    EFFECT_ROUNDED_STROKE_MODE, EFFECT_TEXTURE_MODE, MAX_BACKDROP_SNAPSHOTS, MAX_EFFECT_PARAMS,
    MAX_FILTER_LAYERS, UiBackdropRequest, UiEffectParam, UiFilterBlur, UiFilterLayer,
};
use math::CornerRadii;

impl UiMeshBuilder {
    /// 写入（或复用最近条目）一个表面特效参数，超出硬预算时返回 `None`。
    pub fn push_effect_param(&mut self, param: UiEffectParam) -> Option<u32> {
        let len = self.mesh.effect_params.len();
        let search_start = len.saturating_sub(8);
        for idx in (search_start..len).rev() {
            if self.mesh.effect_params[idx] == param {
                return Some(idx as u32);
            }
        }
        if len >= MAX_EFFECT_PARAMS {
            return None;
        }
        self.mesh.effect_params.push(param);
        Some(len as u32)
    }

    fn emit_effect_quad(
        &mut self,
        outer: Rect,
        host_center: Vec2,
        color: Color32,
        mode: f32,
        data: [f32; 4],
        kind: UiPrimitiveKind,
        clip: Option<Rect>,
    ) {
        if bounds_outside_clip(outer, clip) {
            return;
        }
        let start = self.mesh.indices.len();
        let base = self.mesh.vertices.len() as u32;
        for pos in [
            outer.min,
            Vec2::new(outer.max.x, outer.min.y),
            outer.max,
            Vec2::new(outer.min.x, outer.max.y),
        ] {
            self.mesh.vertices.push(
                Vertex::new(pos, color)
                    .with_uv(pos - host_center)
                    .with_mode(mode)
                    .with_clip(clip)
                    .with_data(data),
            );
        }
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        self.mesh.primitives.push(UiPrimitiveRange {
            kind,
            index_start: start as u32,
            index_count: 6,
        });
        self.record_draw_range(UiDrawKind::Geometry, start, 6);
    }

    /// 绘制支持 4 角独立圆角的解析圆角矩形填充/描边。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_rounded_rect_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        feather: f32,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let size = rect.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            return self;
        }
        let has_fill = fill.is_some_and(|c| c.a() > 0);
        let has_stroke = stroke.is_some_and(|s| s.is_visible());
        if !has_fill && !has_stroke {
            return self;
        }
        let Some(param_index) = self.push_effect_param(UiEffectParam::rounded_rect(rect, rounding))
        else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        let feather = feather.max(0.0);
        if let Some(color) = fill.filter(|c| c.a() > 0) {
            let outer = expand_rect(rect, feather * 0.5 + 1.0);
            self.emit_effect_quad(
                outer,
                host_center,
                color,
                EFFECT_ROUNDED_FILL_MODE,
                [param_index as f32, 0.0, 0.0, 0.0],
                UiPrimitiveKind::Fill,
                clip,
            );
        }
        if let Some(stroke) = stroke.filter(|s| s.is_visible()) {
            let outer = expand_rect(rect, feather * 0.5 + stroke.width * 0.5 + 1.0);
            self.emit_effect_quad(
                outer,
                host_center,
                stroke.color,
                EFFECT_ROUNDED_STROKE_MODE,
                [param_index as f32, stroke.width, 0.0, 0.0],
                UiPrimitiveKind::Stroke,
                clip,
            );
        }
        self
    }

    /// 绘制支持 4 角独立圆角及透明区内部挖空（`show_behind = false`）的解析外阴影。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_drop_shadow_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        offset: Vec2,
        spread: f32,
        blur: f32,
        color: Color32,
        show_behind: bool,
        clip: Option<Rect>,
    ) -> &mut Self {
        if color.a() == 0 {
            return self;
        }
        let size = rect.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            return self;
        }
        let expanded = expand_rect(rect, spread);
        let shadow_rect = Rect::from_min_max(expanded.min + offset, expanded.max + offset);
        let shadow_size = shadow_rect.size();
        if shadow_size.x <= f32::EPSILON || shadow_size.y <= f32::EPSILON {
            return self;
        }
        let blur = blur.max(0.0);
        // Gaussian tail (3 * sigma = 1.5 * blur) so soft drop shadows never clip at quad edge.
        let outer = expand_rect(shadow_rect, blur * 1.5 + 2.0);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let param = UiEffectParam::rounded_rect(rect, rounding)
            .with_offset(offset)
            .with_flags(if show_behind { 1.0 } else { 0.0 });
        let Some(param_index) = self.push_effect_param(param) else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        self.emit_effect_quad(
            outer,
            host_center,
            color,
            EFFECT_DROP_SHADOW_MODE,
            [
                param_index as f32,
                blur,
                spread,
                if show_behind { 1.0 } else { 0.0 },
            ],
            UiPrimitiveKind::Fill,
            clip,
        );
        self
    }

    /// 绘制支持 4 角独立圆角的解析内阴影。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_inner_shadow_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        offset: Vec2,
        spread: f32,
        blur: f32,
        color: Color32,
        clip: Option<Rect>,
    ) -> &mut Self {
        if color.a() == 0 {
            return self;
        }
        let size = rect.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            return self;
        }
        let outer = expand_rect(rect, 1.5);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let param = UiEffectParam::rounded_rect(rect, rounding).with_offset(offset);
        let Some(param_index) = self.push_effect_param(param) else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        self.emit_effect_quad(
            outer,
            host_center,
            color,
            EFFECT_INNER_SHADOW_MODE,
            [param_index as f32, blur.max(0.0), spread, 0.0],
            UiPrimitiveKind::Fill,
            clip,
        );
        self
    }

    /// 绘制 4 角圆角裁剪的程序化噪点叠加层。
    /// `noise_mode`: 0 = Mono, 1 = Duo, 2 = MultiColor。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_noise_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        noise_mode: u32,
        size: f32,
        opacity: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= f32::EPSILON || rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON
        {
            return self;
        }
        let outer = expand_rect(rect, 1.0);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let Some(param_index) = self.push_effect_param(UiEffectParam::rounded_rect(rect, rounding))
        else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        self.emit_effect_quad(
            outer,
            host_center,
            Color32::white(),
            EFFECT_NOISE_MODE,
            [
                param_index as f32,
                size.clamp(1.0, 8.0),
                noise_mode as f32,
                opacity,
            ],
            UiPrimitiveKind::Fill,
            clip,
        );
        self
    }

    /// 绘制 4 角圆角裁剪的程序化纹理叠加层。
    /// `texture_kind`: 0 = Paper, 1 = Linen, 2 = Dots。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_texture_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        texture_kind: u32,
        scale: f32,
        roughness: f32,
        opacity: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= f32::EPSILON || rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON
        {
            return self;
        }
        let outer = expand_rect(rect, 1.0);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let mut param = UiEffectParam::rounded_rect(rect, rounding);
        param.p3[0] = roughness.clamp(0.0, 1.0);
        let Some(param_index) = self.push_effect_param(param) else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        self.emit_effect_quad(
            outer,
            host_center,
            Color32::white(),
            EFFECT_TEXTURE_MODE,
            [
                param_index as f32,
                scale.clamp(0.4, 3.0),
                texture_kind as f32,
                opacity,
            ],
            UiPrimitiveKind::Fill,
            clip,
        );
        self
    }

    /// 开启一段局部离屏模糊层（Phase 2 `LayerBlur`）。超过预算时返回 `None`，调用方直接正常绘制子树。
    pub fn begin_filter_layer(&mut self, bounds: Rect, blur: UiFilterBlur) -> Option<u32> {
        if !blur.is_effective() || self.mesh.filter_layers.len() >= MAX_FILTER_LAYERS {
            return None;
        }
        if bounds.width() <= f32::EPSILON || bounds.height() <= f32::EPSILON {
            return None;
        }
        let id = self.mesh.filter_layers.len() as u32;
        self.mesh
            .filter_layers
            .push(UiFilterLayer::new(bounds, blur));
        self.mesh.draw_ranges.push(UiDrawRange {
            kind: UiDrawKind::BeginFilterLayer,
            start: id,
            count: 0,
            live: true,
        });
        Some(id)
    }

    /// 结束局部离屏模糊层，提交模糊并贴回命令屏障。
    pub fn end_filter_layer(&mut self, id: u32) {
        self.mesh.draw_ranges.push(UiDrawRange {
            kind: UiDrawKind::EndFilterLayer,
            start: id,
            count: 0,
            live: true,
        });
    }

    /// 插入背景快照抓取屏障（Phase 3 `BackgroundBlur` / `Glass`）。超出上限时返回 `None`。
    pub fn push_backdrop_snapshot(&mut self, request: UiBackdropRequest) -> Option<u32> {
        if self.mesh.backdrop_requests.len() >= MAX_BACKDROP_SNAPSHOTS {
            return None;
        }
        if request.bounds.width() <= f32::EPSILON || request.bounds.height() <= f32::EPSILON {
            return None;
        }
        let id = self.mesh.backdrop_requests.len() as u32;
        self.mesh.backdrop_requests.push(request);
        self.mesh.draw_ranges.push(UiDrawRange {
            kind: UiDrawKind::BackdropSnapshot,
            start: id,
            count: 0,
            live: true,
        });
        Some(id)
    }

    /// 绘制背景模糊采样 quad（支持 Uniform / Progressive + 饱和度）。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_backdrop_blur_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        blur: UiFilterBlur,
        saturation: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        self.add_effect_backdrop_blur_with_clip_and_squircle(
            rect, rounding, blur, saturation, 0.0, clip,
        )
    }

    /// 绘制背景模糊采样 quad（支持 Squircle 超椭圆圆角对齐 Surface）。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_backdrop_blur_with_clip_and_squircle(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        blur: UiFilterBlur,
        saturation: f32,
        squircle: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
            return self;
        }
        let outer = expand_rect(rect, 1.0);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let mut param = UiEffectParam::rounded_rect(rect, rounding);
        let (mode_flag, r0, r1, angle_deg) = match blur {
            UiFilterBlur::Uniform { radius } => (0.0, radius.clamp(0.0, 100.0), 0.0, 0.0),
            UiFilterBlur::Progressive {
                start,
                end,
                angle_deg,
            } => (
                1.0,
                start.clamp(0.0, 100.0),
                end.clamp(0.0, 100.0),
                angle_deg,
            ),
        };
        param.p2 = [mode_flag, r0, r1, angle_deg];
        param.p3 = [saturation.clamp(0.0, 2.5), squircle.clamp(0.0, 1.0), 0.0, 0.0];
        let Some(param_index) = self.push_effect_param(param) else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        self.emit_effect_quad(
            outer,
            host_center,
            Color32::white(),
            EFFECT_BACKDROP_BLUR_MODE,
            [param_index as f32, r0, r1, saturation.clamp(0.0, 2.5)],
            UiPrimitiveKind::Fill,
            clip,
        );
        self
    }

    /// 绘制液态玻璃采样 quad（SDF 法线折射 + RGB 色散 + 磨砂 + 菲涅尔高光）。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_glass_with_clip(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        refraction: f32,
        depth: f32,
        dispersion: f32,
        frost: f32,
        angle_deg: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        self.add_effect_glass_with_clip_and_squircle(
            rect, rounding, refraction, depth, dispersion, frost, angle_deg, 0.0, clip,
        )
    }

    /// 绘制液态玻璃采样 quad（支持 Squircle 超椭圆圆角对齐 Surface）。
    #[allow(clippy::too_many_arguments)]
    pub fn add_effect_glass_with_clip_and_squircle(
        &mut self,
        rect: Rect,
        rounding: CornerRadii,
        refraction: f32,
        depth: f32,
        dispersion: f32,
        frost: f32,
        angle_deg: f32,
        squircle: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
            return self;
        }
        let outer = expand_rect(rect, 1.0);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let mut param = UiEffectParam::rounded_rect(rect, rounding);
        param.p2 = [
            refraction.clamp(0.0, 1.0),
            depth.clamp(0.0, 1.0),
            dispersion.clamp(0.0, 1.0),
            frost.clamp(0.0, 1.0),
        ];
        param.p3 = [angle_deg, squircle.clamp(0.0, 1.0), 0.0, 0.0];
        let Some(param_index) = self.push_effect_param(param) else {
            return self;
        };
        let host_center = (rect.min + rect.max) * 0.5;
        self.emit_effect_quad(
            outer,
            host_center,
            Color32::white(),
            EFFECT_GLASS_MODE,
            [
                param_index as f32,
                refraction.clamp(0.0, 1.0),
                frost.clamp(0.0, 1.0),
                angle_deg,
            ],
            UiPrimitiveKind::Fill,
            clip,
        );
        self
    }
}
