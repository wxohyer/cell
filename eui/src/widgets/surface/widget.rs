//! Single-pass SDF `Surface` widget with concentric child layout, pointer specular tracking,
//! unified Motion spring sleeping, and sparse effect modifier hooks.

use std::any::Any;

use cell_graphics::SurfaceInstance;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    MotionTheme, Renderer, Theme,
    widgets::widget::{
        EventContext, HitTestBehavior, LayoutConstraints, PointerButton, PointerEventKind, UiEvent, UiEventKind,
        UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetRef,
    },
};

use super::{
    motion::{SurfaceInteractionState, SurfaceMotionState},
    style::{CornerRadii, SurfaceEffect, SurfaceStyle},
};

/// 新一代单 Pass 解析 SDF 视觉表面容器控件。
///
/// - 与旧版 `Frame` / `Button` 并行共存，零破坏性修改；
/// - 全部圆角、描边、内外发光、Focus Ring、同心嵌套预览与三层解析阴影在 1 个 Render Pass、0 离屏 RT 内完成；
/// - 接入统一 `MotionTheme`（`Tool` / `Expressive` / `Reduced`）并在静止后自动休眠（0% 空转）；
/// - 预留稀疏 `SurfaceEffect` 修饰器（如流光边框），不膨胀静态 240B `SurfaceInstance`。
pub struct Surface {
    id: WidgetId,
    style: SurfaceStyle,
    content: Option<WidgetRef>,
    padding: f32,
    concentric_preview: bool,
    interactive: bool,
    disabled: bool,
    forced_state: Option<SurfaceInteractionState>,
    hovered: bool,
    pressed: bool,
    focused: bool,
    pointer_local: Vec2,
    motion: SurfaceMotionState,
    motion_theme: MotionTheme,
    effects: Option<Vec<SurfaceEffect>>,
    bounds: Rect,
    preferred_size: Vec2,
    dirty: bool,
    layout_dirty: bool,
}

impl Surface {
    /// 创建一个独立的 `Surface` 视觉面板。
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            style: SurfaceStyle::default(),
            content: None,
            padding: 16.0,
            concentric_preview: false,
            interactive: true,
            disabled: false,
            forced_state: None,
            hovered: false,
            pressed: false,
            focused: false,
            pointer_local: Vec2::ZERO,
            motion: SurfaceMotionState::default(),
            motion_theme: MotionTheme::default(),
            effects: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            preferred_size: Vec2::new(280.0, 180.0),
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 创建包裹一个子控件的 `Surface` 容器。
    pub fn with_content(content: WidgetRef) -> Self {
        let mut s = Self::new();
        s.content = Some(content);
        s
    }

    pub fn with_style(mut self, style: SurfaceStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_preferred_size(mut self, size: Vec2) -> Self {
        self.preferred_size = size;
        self
    }

    pub fn set_preferred_size(&mut self, size: Vec2) {
        self.preferred_size = size;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding.max(0.0);
        self
    }

    pub fn style(&self) -> &SurfaceStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: SurfaceStyle) {
        if self.style != style {
            self.style = style;
            self.dirty = true;
        }
    }

    pub fn padding(&self) -> f32 {
        self.padding
    }

    pub fn set_padding(&mut self, padding: f32) {
        let next = padding.max(0.0);
        if (self.padding - next).abs() > f32::EPSILON {
            self.padding = next;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 返回当前 `padding` 对应的同心子容器圆角：`R_inner = max(R_outer - padding, 0)`。
    pub fn concentric_inner_radii(&self) -> CornerRadii {
        self.style.radii.concentric_inset(self.padding)
    }

    pub fn set_concentric_preview(&mut self, enabled: bool) {
        if self.concentric_preview != enabled {
            self.concentric_preview = enabled;
            self.dirty = true;
        }
    }

    pub fn concentric_preview(&self) -> bool {
        self.concentric_preview
    }

    pub fn set_forced_state(&mut self, state: Option<SurfaceInteractionState>) {
        if self.forced_state != state {
            self.forced_state = state;
            self.motion.wake();
            self.dirty = true;
        }
    }

    pub fn forced_state(&self) -> Option<SurfaceInteractionState> {
        self.forced_state
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.motion.wake();
            self.dirty = true;
        }
    }

    /// 叠加轻量稀疏修饰器（如流光边框），不膨胀 240B `SurfaceInstance`。
    pub fn push_effect(&mut self, effect: SurfaceEffect) {
        self.effects.get_or_insert_with(Vec::new).push(effect);
        self.dirty = true;
    }

    pub fn clear_effects(&mut self) {
        if self.effects.take().is_some() {
            self.dirty = true;
        }
    }

    pub fn effects(&self) -> &[SurfaceEffect] {
        self.effects.as_deref().unwrap_or(&[])
    }

    /// 当前解析出的交互状态（优先遵循 `forced_state` 以便实验室检查）。
    pub fn resolved_state(&self) -> SurfaceInteractionState {
        if let Some(forced) = self.forced_state {
            return forced;
        }
        if self.disabled {
            SurfaceInteractionState::Disabled
        } else if self.pressed {
            SurfaceInteractionState::Active
        } else if self.hovered {
            SurfaceInteractionState::Hover
        } else if self.focused {
            SurfaceInteractionState::Focus
        } else {
            SurfaceInteractionState::Rest
        }
    }

    /// 返回当前弹簧是否处于静止休眠态（0% 空转刷帧）。
    pub fn is_motion_sleeping(&self) -> bool {
        self.motion.is_sleeping()
    }

    pub fn motion_state(&self) -> SurfaceMotionState {
        self.motion
    }

    /// 构建当前帧对应的 240B `SurfaceInstance`。
    pub fn build_instance(&self) -> SurfaceInstance {
        let size = self.bounds.size();
        let center = (self.bounds.min + self.bounds.max) * 0.5;
        let scale = self.motion.scale.value.max(0.1);
        let half_w = (size.x * 0.5 * scale).max(1.0);
        let half_h = (size.y * 0.5 * scale).max(1.0);
        let lift = self.motion.lift_px.value;
        let sh_y = self.style.shadow.offset[1] + lift;
        let sh_blur = (self.style.shadow.blur_radius + lift * 1.15).max(1.0);
        let angle_rad = self.style.inner_glow.light_angle_deg.to_radians();

        SurfaceInstance {
            rect: [center.x, center.y, half_w, half_h],
            corner_radii: self.style.radii.to_array(),
            shape_cfg: [
                self.style.squircle.clamp(0.0, 1.0),
                self.style.stroke.width.max(0.0),
                self.style.stroke.align.as_f32(),
                if self.style.shadow.legacy_hard_mode {
                    1.0
                } else {
                    0.0
                },
            ],
            fill_color: self.style.fill_color,
            stroke_color: self.style.stroke.color,
            inner_spec: [
                self.style.inner_glow.intensity.max(0.0),
                self.style.inner_glow.spread_px.max(1.0),
                angle_rad,
                self.style.inner_glow.warmth.clamp(-1.0, 1.0),
            ],
            outer_glow: [
                self.style.outer_glow.color[0],
                self.style.outer_glow.color[1],
                self.style.outer_glow.color[2],
                self.style.outer_glow.intensity.max(0.0),
            ],
            edge_cfg: [
                self.style.outer_glow.radius_px.max(1.0),
                self.style.inner_glow.hairline_strength.max(0.0),
                self.style.stroke.gradient_strength.clamp(0.0, 1.0),
                self.style.glass_frost.clamp(0.0, 1.0),
            ],
            shadow_offset: [
                self.style.shadow.offset[0],
                sh_y,
                sh_blur,
                self.style.shadow.strength.max(0.0),
            ],
            surface_fx: [
                self.style.shadow.ambient_tint_mix.clamp(0.0, 1.0),
                self.style.fill_grad_strength.clamp(0.0, 1.0),
                self.style.dither_strength.clamp(0.0, 0.04),
                0.0,
            ],
            bg_ambient: [
                self.style.shadow.ambient_rgb[0],
                self.style.shadow.ambient_rgb[1],
                self.style.shadow.ambient_rgb[2],
                if self.style.shadow.is_light_theme {
                    1.0
                } else {
                    0.0
                },
            ],
            concentric_cfg: [
                if self.concentric_preview { 1.0 } else { 0.0 },
                self.padding.max(0.0),
                1.0,
                self.motion.opacity_mul.value.clamp(0.0, 1.0),
            ],
            pointer_cfg: [
                self.pointer_local.x,
                self.pointer_local.y,
                self.motion.pointer_mix.value.clamp(0.0, 1.0),
                self.motion.hover_boost.value.max(0.0),
            ],
            focus_ring_cfg: [
                self.style.focus_ring.color[0],
                self.style.focus_ring.color[1],
                self.style.focus_ring.color[2],
                self.motion.focus_alpha.value.clamp(0.0, 1.0),
            ],
            focus_ring_geom: [
                self.style.focus_ring.gap_px.max(0.0),
                self.style.focus_ring.width_px.max(0.0),
                0.0,
                0.0,
            ],
        }
    }
}

impl Default for Surface {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Surface {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_size
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if let Some(content) = &self.content {
            let pad = Vec2::splat(self.padding * 2.0);
            let inner_constraints = LayoutConstraints::new(
                Vec2::new(
                    (constraints.min.x - pad.x).max(0.0),
                    (constraints.min.y - pad.y).max(0.0),
                ),
                Vec2::new(
                    (constraints.max.x - pad.x).max(0.0),
                    (constraints.max.y - pad.y).max(0.0),
                ),
            );
            let inner = content.measure(inner_constraints);
            let total = Vec2::new(
                (inner.x + pad.x).max(self.preferred_size.x),
                (inner.y + pad.y).max(self.preferred_size.y),
            );
            constraints.constrain(total)
        } else {
            constraints.constrain(self.preferred_size)
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::new(Vec2::ZERO, max_size));
        let rect = Rect::from_min_max(origin, origin + size);
        self.bounds = rect;
        if let Some(content) = &mut self.content {
            let pad = Vec2::splat(self.padding);
            let inner_min = Vec2::new(
                (rect.min.x + pad.x).min(rect.max.x),
                (rect.min.y + pad.y).min(rect.max.y),
            );
            let inner_max = Vec2::new(
                (rect.max.x - pad.x).max(inner_min.x),
                (rect.max.y - pad.y).max(inner_min.y),
            );
            let inner_size = inner_max - inner_min;
            content.layout(inner_min, inner_size);
        }
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        if let Some(content) = &mut self.content {
            content.mark_clean();
        }
    }

    fn widget_policy(&self) -> crate::widgets::WidgetPolicy {
        let mut policy = crate::widgets::WidgetPolicy::DEFAULT;
        policy.enabled = !self.disabled;
        policy.focus_policy = if self.interactive && !self.disabled {
            crate::widgets::FocusPolicy::Tab
        } else {
            crate::widgets::FocusPolicy::None
        };
        policy.hit_test_behavior = if self.interactive {
            HitTestBehavior::SelfAndChildren
        } else {
            HitTestBehavior::ChildrenOnly
        };
        policy.needs_frame = !self.motion.is_sleeping();
        policy
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(content) = &self.content {
            visitor(content.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(content) = &mut self.content {
            visitor(content.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.motion_theme = theme.motion;
        self.dirty = true;
        if let Some(content) = &mut self.content {
            content.apply_theme(theme);
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = event.kind {
            self.motion_theme = ctx.motion_theme();
            let state = self.resolved_state();
            let pointer_active = self.hovered
                && !matches!(self.forced_state, Some(SurfaceInteractionState::Disabled));
            if self.motion.step(
                state,
                pointer_active,
                delta_seconds,
                self.motion_theme,
            ) {
                self.dirty = true;
                ctx.request_paint();
            }
            return;
        }

        if ctx.phase() == UiEventPhase::Capture {
            return;
        }
        if !self.interactive || self.disabled {
            return;
        }

        match &event.kind {
            UiEventKind::Pointer(p) => {
                let center = (self.bounds.min + self.bounds.max) * 0.5;
                self.pointer_local = p.position - center;
                match p.kind {
                    PointerEventKind::Enter => {
                        self.hovered = true;
                        self.motion.wake();
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    PointerEventKind::Move => {
                        self.hovered = true;
                        self.motion.wake();
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    PointerEventKind::Leave => {
                        self.hovered = false;
                        self.pressed = false;
                        self.motion.wake();
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    PointerEventKind::Down if p.button == PointerButton::Primary => {
                        self.hovered = true;
                        self.pressed = true;
                        self.motion.wake();
                        self.dirty = true;
                        ctx.capture_pointer();
                        ctx.request_paint();
                    }
                    PointerEventKind::Up if p.button == PointerButton::Primary => {
                        self.pressed = false;
                        self.motion.wake();
                        self.dirty = true;
                        ctx.release_pointer();
                        ctx.request_paint();
                    }
                    PointerEventKind::Cancel => {
                        self.pressed = false;
                        self.hovered = false;
                        self.motion.wake();
                        self.dirty = true;
                        ctx.release_pointer();
                        ctx.request_paint();
                    }
                    _ => {}
                }
            }
            UiEventKind::Focus(focus_ev) => match focus_ev.kind {
                crate::widgets::UiFocusEventKind::In => {
                    self.focused = true;
                    self.motion.wake();
                    self.dirty = true;
                    ctx.request_paint();
                }
                crate::widgets::UiFocusEventKind::Out => {
                    self.focused = false;
                    self.motion.wake();
                    self.dirty = true;
                    ctx.request_paint();
                }
            },
            _ => {}
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        let inst = self.build_instance();
        renderer.draw_surface(inst);
        if let Some(content) = &self.content {
            content.render(renderer);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontAtlas;

    #[test]
    fn surface_submits_single_surface_instance_and_computes_concentric_radii() {
        let mut s = Surface::new()
            .with_preferred_size(Vec2::new(240.0, 160.0))
            .with_padding(16.0);
        let mut style = SurfaceStyle::default();
        style.radii = CornerRadii::new(32.0, 24.0, 12.0, 4.0);
        s.set_style(style);
        assert_eq!(
            s.concentric_inner_radii(),
            CornerRadii::new(16.0, 8.0, 0.0, 0.0)
        );
        s.layout(Vec2::new(10.0, 20.0), Vec2::new(240.0, 160.0));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        s.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.surfaces.len(), 1);
        assert_eq!(mesh.surfaces[0].instance.rect, [130.0, 100.0, 120.0, 80.0]);
        assert_eq!(
            mesh.surfaces[0].instance.corner_radii,
            [32.0, 24.0, 12.0, 4.0]
        );
    }
}
