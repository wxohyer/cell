//! 蓝图画布轻量微反馈与特效叠加层。
//!
//! 所有瞬态微反馈（点击波纹、引脚连接脉冲、节点确认描边、节点按压抓握抬起等）
//! 均在文档坐标系下记录、仅在 `render_live_region` 顶层绘制，绝不触发 `PanCache` /
//! `PanGpu` / `UiGridTarget` 重建或 GPU 顶点重传；空闲或静止按住时零帧唤醒，
//! 减少动效模式下自动静默。

#![allow(dead_code)]

use crate::blueprint_paint::BlueprintPaint;
use crate::blueprint_theme::BlueprintCanvasTheme;
use blueprint_editor::{BlueprintEditor, BlueprintNode, NodeId};
use eui::{Renderer, Shadow};
use math::{Color32, Rect, Vec2};

/// 单画布并发特效上限，防止高频连点导致顶点数失控。
const MAX_VFX: usize = 64;
/// 节点按压抓握反馈参数：首帧即有抬起感，110ms 抬满，280ms 柔光掠过后自动休眠，140ms 平滑落回。
const GRAB_INITIAL_LIFT: f32 = 0.28;
const GRAB_LIFT_DURATION: f32 = 0.11;
const GRAB_DROP_DURATION: f32 = 0.14;
const GRAB_GLINT_DURATION: f32 = 0.28;

/// A defocused capsule follows the header, not a rectangular white overlay.
fn grab_header_sheen(
    header: Rect,
    scale: f32,
    progress: f32,
    lift: f32,
    color: Color32,
) -> Option<(Rect, Shadow)> {
    if !(0.0 < progress && progress < 1.0) || header.width() < (28.0 * scale).max(18.0) {
        return None;
    }
    // Zero slope at both endpoints, with subdued brightness even at full lift.
    let envelope = (std::f32::consts::PI * progress).sin().powi(2);
    let alpha = (54.0 * lift * envelope).round() as u8;
    if alpha == 0 {
        return None;
    }
    let height = header.height();
    let core_w = (header.width() * 0.16).clamp(12.0 * scale, 34.0 * scale);
    let core_h = (height * 0.14).clamp(1.6 * scale, 4.0 * scale);
    let blur = (height * 0.29).clamp(4.0 * scale, 10.0 * scale);
    let travel = progress * progress * (3.0 - 2.0 * progress);
    let margin = (core_w * 0.5 + blur) * 0.70;
    let center = Vec2::new(
        header.min.x - margin + (header.width() + 2.0 * margin) * travel,
        header.min.y + height * 0.47,
    );
    let half = Vec2::new(core_w, core_h) * 0.5;
    Some((
        Rect::from_min_max(center - half, center + half),
        Shadow {
            offset: Vec2::ZERO,
            spread: 0.0,
            blur,
            color: eui::ThemePalette::blend(color, Color32::white(), 0.64).with_alpha(alpha),
        },
    ))
}

/// 点击波纹（文档坐标系）。
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClickRipple {
    pub(crate) doc_pos: Vec2,
    pub(crate) color: Color32,
    pub(crate) max_radius: f32,
    pub(crate) elapsed: f32,
    pub(crate) duration: f32,
}

/// 引脚微反馈爆发（连接、断开、吸附等）。
#[derive(Clone, Copy, Debug)]
pub(crate) struct PinBurst {
    pub(crate) doc_pos: Vec2,
    pub(crate) color: Color32,
    pub(crate) elapsed: f32,
    pub(crate) duration: f32,
}

/// 节点外扩脉冲轮廓（点击确认、定位强调等）。
#[derive(Clone, Copy, Debug)]
pub(crate) struct NodePulse {
    pub(crate) node: NodeId,
    pub(crate) color: Color32,
    pub(crate) elapsed: f32,
    pub(crate) duration: f32,
}

/// 节点按下准备拖动时的物理拾起与锁定微反馈。
#[derive(Clone, Debug)]
pub(crate) struct NodeGrabFeedback {
    pub(crate) primary: NodeId,
    pub(crate) nodes: Vec<NodeId>,
    pub(crate) held: bool,
    pub(crate) lift: f32,
    pub(crate) glint_elapsed: f32,
    pub(crate) color: Color32,
}

impl NodeGrabFeedback {
    fn needs_frame(&self) -> bool {
        if self.held {
            self.lift < 0.999 || self.glint_elapsed < GRAB_GLINT_DURATION
        } else {
            self.lift > 0.001
        }
    }

    fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains(&id)
    }

    fn eased_lift(&self) -> f32 {
        let t = self.lift.clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CanvasVfx {
    ClickRipple(ClickRipple),
    PinBurst(PinBurst),
    NodePulse(NodePulse),
}

impl CanvasVfx {
    fn advance(&mut self, delta: f32) -> bool {
        let (elapsed, duration) = match self {
            Self::ClickRipple(v) => (&mut v.elapsed, v.duration),
            Self::PinBurst(v) => (&mut v.elapsed, v.duration),
            Self::NodePulse(v) => (&mut v.elapsed, v.duration),
        };
        if delta.is_finite() && delta > 0.0 {
            *elapsed += delta;
        }
        *elapsed < duration
    }
}

/// 独立于静态图缓存的画布顶层微反馈/特效队列。
#[derive(Default)]
pub(crate) struct CanvasVfxLayer {
    effects: Vec<CanvasVfx>,
    grab: Option<NodeGrabFeedback>,
}

impl CanvasVfxLayer {
    pub(crate) fn is_active(&self) -> bool {
        !self.effects.is_empty()
            || self
                .grab
                .as_ref()
                .is_some_and(NodeGrabFeedback::needs_frame)
    }

    pub(crate) fn has_node_grab(&self) -> bool {
        self.grab.is_some()
    }

    pub(crate) fn grabbed_nodes(&self) -> &[NodeId] {
        self.grab.as_ref().map_or(&[], |grab| grab.nodes.as_slice())
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.effects.len()
    }

    #[cfg(test)]
    pub(crate) fn node_grab_lift(&self) -> Option<f32> {
        self.grab.as_ref().map(|g| g.lift)
    }

    pub(crate) fn clear(&mut self) {
        self.effects.clear();
        self.grab = None;
    }

    pub(crate) fn spawn(&mut self, effect: CanvasVfx) {
        if self.effects.len() >= MAX_VFX {
            self.effects.remove(0);
        }
        self.effects.push(effect);
    }

    pub(crate) fn spawn_click_ripple(&mut self, doc_pos: Vec2, color: Color32) {
        self.spawn(CanvasVfx::ClickRipple(ClickRipple {
            doc_pos,
            color,
            max_radius: 26.0,
            elapsed: 0.0,
            duration: 0.28,
        }));
    }

    pub(crate) fn spawn_pin_burst(&mut self, doc_pos: Vec2, color: Color32) {
        self.spawn(CanvasVfx::PinBurst(PinBurst {
            doc_pos,
            color,
            elapsed: 0.0,
            duration: 0.32,
        }));
    }

    pub(crate) fn spawn_node_pulse(&mut self, node: NodeId, color: Color32) {
        // 同一节点重复触发时刷新现有脉冲，避免叠出过亮边框。
        self.effects
            .retain(|effect| !matches!(effect, CanvasVfx::NodePulse(p) if p.node == node));
        self.spawn(CanvasVfx::NodePulse(NodePulse {
            node,
            color,
            elapsed: 0.0,
            duration: 0.36,
        }));
    }

    /// 按下节点并进入可拖动抓握态时触发：首帧即呈现明显抬起、顶栏扫光与连续描边。
    pub(crate) fn begin_node_grab(
        &mut self,
        primary: NodeId,
        mut nodes: Vec<NodeId>,
        color: Color32,
    ) {
        if !nodes.contains(&primary) {
            nodes.insert(0, primary);
        }
        let existing_lift = self
            .grab
            .as_ref()
            .filter(|g| g.primary == primary)
            .map_or(0.0, |g| g.lift);
        self.grab = Some(NodeGrabFeedback {
            primary,
            nodes,
            held: true,
            lift: existing_lift.max(GRAB_INITIAL_LIFT),
            glint_elapsed: 0.0,
            color,
        });
    }

    /// 松手或取消手势时平滑回落阴影与描边。
    pub(crate) fn end_node_grab(&mut self) {
        if let Some(grab) = self.grab.as_mut() {
            grab.held = false;
        }
    }

    /// 每帧同步实际手势按住状态，防止异常取消或切图后残留锁定态。
    pub(crate) fn sync_node_grab_held(&mut self, held: bool) {
        if !held {
            self.end_node_grab();
        }
    }

    /// 推进全部活跃微反馈；返回本帧是否需要重绘。
    pub(crate) fn advance(&mut self, delta: f32, motion: eui::MotionTheme) -> bool {
        let mut changed = false;
        let reduced = !motion.enabled || motion.reduced_motion;

        if !self.effects.is_empty() {
            if reduced {
                self.effects.clear();
            } else {
                self.effects.retain_mut(|effect| effect.advance(delta));
            }
            changed = true;
        }

        if let Some(grab) = self.grab.as_mut() {
            if reduced {
                if grab.held {
                    if grab.lift < 1.0 || grab.glint_elapsed < GRAB_GLINT_DURATION {
                        grab.lift = 1.0;
                        grab.glint_elapsed = GRAB_GLINT_DURATION;
                        changed = true;
                    }
                } else {
                    self.grab = None;
                    changed = true;
                }
            } else if delta.is_finite() && delta > 0.0 {
                let prev_lift = grab.lift;
                let prev_glint = grab.glint_elapsed;
                // A quick release fades the moving light instead of freezing it.
                grab.glint_elapsed = (grab.glint_elapsed + delta).min(GRAB_GLINT_DURATION);
                if grab.held {
                    grab.lift = (grab.lift + delta / GRAB_LIFT_DURATION).min(1.0);
                } else {
                    grab.lift = (grab.lift - delta / GRAB_DROP_DURATION).max(0.0);
                }
                if (grab.lift - prev_lift).abs() > f32::EPSILON
                    || (grab.glint_elapsed - prev_glint).abs() > f32::EPSILON
                {
                    changed = true;
                }
                if !grab.held && grab.lift <= 0.001 {
                    self.grab = None;
                    changed = true;
                }
            }
        }

        changed
    }

    /// 在被按住/拖动的节点本体下方绘制 GPU 解析圆角抬起阴影与柔和环境光晕。
    pub(crate) fn paint_node_grab_underlay(
        &self,
        renderer: &mut Renderer,
        node: &BlueprintNode,
        rect: Rect,
        scale: f32,
    ) {
        let Some(grab) = self.grab.as_ref() else {
            return;
        };
        if !grab.contains(node.id) {
            return;
        }
        let lift = grab.eased_lift();
        if lift <= 0.01 {
            return;
        }
        let radius = BlueprintPaint::node_corner_radius(node, rect, scale);
        let shadow_alpha = (132.0 * lift).round().clamp(0.0, 255.0) as u8;
        if shadow_alpha > 0 {
            renderer.draw_rounded_rect_with_shadow(
                rect,
                radius,
                None,
                None,
                Some(Shadow {
                    offset: Vec2::new(0.0, (2.0 + 8.0 * lift) * scale),
                    spread: (1.0 + 2.5 * lift) * scale,
                    blur: (6.0 + 16.0 * lift) * scale,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, shadow_alpha),
                }),
            );
        }
        let glow_alpha = (62.0 * lift).round().clamp(0.0, 255.0) as u8;
        if glow_alpha > 0 {
            renderer.draw_rounded_rect_with_shadow(
                rect,
                radius,
                None,
                None,
                Some(Shadow {
                    offset: Vec2::ZERO,
                    spread: 1.5 * lift * scale,
                    blur: 11.0 * lift * scale,
                    color: grab.color.with_alpha(glow_alpha),
                }),
            );
        }
    }

    /// 在静态底图与常规交互层之上轻量绘制活跃微反馈。
    pub(crate) fn paint<F>(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        bounds: Rect,
        origin: Vec2,
        scale: f32,
        node_rect: F,
    ) where
        F: Fn(&BlueprintNode) -> Rect,
    {
        if self.effects.is_empty() {
            return;
        }
        for effect in &self.effects {
            match *effect {
                CanvasVfx::ClickRipple(ripple) => {
                    let t = (ripple.elapsed / ripple.duration).clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - t).powi(3);
                    let radius = (4.0 + ripple.max_radius * eased) * scale;
                    let center = origin + ripple.doc_pos * scale;
                    let pad = radius + 4.0;
                    if center.x + pad < bounds.min.x
                        || center.x - pad > bounds.max.x
                        || center.y + pad < bounds.min.y
                        || center.y - pad > bounds.max.y
                    {
                        continue;
                    }
                    let ring_alpha = ((1.0 - t).powi(2) * 185.0).round() as u8;
                    let fill_alpha = ((1.0 - t).powi(3) * 42.0).round() as u8;
                    if ring_alpha == 0 && fill_alpha == 0 {
                        continue;
                    }
                    let width = (1.6 * (1.0 - 0.35 * t) * scale).max(1.0);
                    renderer.draw_circle(
                        center,
                        radius,
                        (fill_alpha > 0).then_some(ripple.color.with_alpha(fill_alpha)),
                        (ring_alpha > 0)
                            .then(|| super::stroke(ripple.color.with_alpha(ring_alpha), width)),
                    );
                }
                CanvasVfx::PinBurst(burst) => {
                    let t = (burst.elapsed / burst.duration).clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - t).powi(3);
                    let center = origin + burst.doc_pos * scale;
                    let outer_r = (5.0 + 18.0 * eased) * scale;
                    let pad = outer_r + 6.0;
                    if center.x + pad < bounds.min.x
                        || center.x - pad > bounds.max.x
                        || center.y + pad < bounds.min.y
                        || center.y - pad > bounds.max.y
                    {
                        continue;
                    }
                    let alpha = ((1.0 - t).powi(2) * 215.0).round() as u8;
                    if alpha == 0 {
                        continue;
                    }
                    let stroke_w = (1.75 * (1.0 - 0.4 * t) * scale).max(1.0);
                    renderer.draw_circle(
                        center,
                        outer_r,
                        None,
                        Some(super::stroke(burst.color.with_alpha(alpha), stroke_w)),
                    );
                    let inner_r = (3.0 + 9.0 * eased) * scale;
                    let inner_alpha = ((1.0 - t).powi(3) * 110.0).round() as u8;
                    if inner_alpha > 0 {
                        renderer.draw_circle(
                            center,
                            inner_r,
                            Some(burst.color.with_alpha(inner_alpha)),
                            None,
                        );
                    }
                }
                CanvasVfx::NodePulse(pulse) => {
                    let Some(node) = document.node(pulse.node) else {
                        continue;
                    };
                    let rect = node_rect(node);
                    let t = (pulse.elapsed / pulse.duration).clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - t).powi(3);
                    let expand = (2.0 + 11.0 * eased) * scale.clamp(0.7, 1.5);
                    let pulse_rect = Rect::from_min_max(
                        rect.min - Vec2::splat(expand),
                        rect.max + Vec2::splat(expand),
                    );
                    if pulse_rect.max.x < bounds.min.x
                        || pulse_rect.min.x > bounds.max.x
                        || pulse_rect.max.y < bounds.min.y
                        || pulse_rect.min.y > bounds.max.y
                    {
                        continue;
                    }
                    let alpha = ((1.0 - t).powi(2) * 200.0).round() as u8;
                    if alpha == 0 {
                        continue;
                    }
                    renderer.draw_rounded_rect(
                        pulse_rect,
                        (9.0 * scale).clamp(5.0, 14.0),
                        None,
                        Some(super::stroke(
                            pulse.color.with_alpha(alpha),
                            (1.8 * scale).max(1.0),
                        )),
                    );
                }
            }
        }
    }

    pub(crate) fn paint_node_grab_decoration(
        &self,
        renderer: &mut Renderer,
        node: &BlueprintNode,
        rect: Rect,
        scale: f32,
    ) {
        let Some(grab) = self.grab.as_ref() else {
            return;
        };
        if !grab.contains(node.id) {
            return;
        }
        let lift = grab.eased_lift();
        if lift <= 0.01 {
            return;
        }
        let header_h = BlueprintCanvasTheme::DEFAULT.node_header_height * scale;
        let glint_t = (grab.glint_elapsed / GRAB_GLINT_DURATION).clamp(0.0, 1.0);
        let radius = BlueprintPaint::node_corner_radius(node, rect, scale);

        // 1. 抓握激活描边：比常规选区更亮一层，明确传达"已抓住可拖动"。
        let rim_color = eui::ThemePalette::blend(grab.color, Color32::white(), 0.28)
            .with_alpha((225.0 * lift).round().clamp(0.0, 255.0) as u8);
        renderer.draw_rounded_rect(
            rect,
            radius,
            None,
            Some(super::stroke(rim_color, (2.1 * scale).max(1.2))),
        );

        // 2. 标准卡片顶栏抓握提亮 + 顶部高光棱线 + 按下瞬间一次顺滑扫光。
        if BlueprintPaint::has_standard_header(node) && rect.height() >= header_h + 6.0 * scale {
            let header_rect = Rect::from_min_max(
                rect.min,
                Vec2::new(rect.max.x, (rect.min.y + header_h).min(rect.max.y)),
            );
            renderer.push_clip(header_rect);
            let tint_alpha = (17.0 * lift).round().clamp(0.0, 255.0) as u8;
            if tint_alpha > 0 {
                renderer.draw_rounded_rect(
                    rect,
                    radius,
                    Some(grab.color.with_alpha(tint_alpha)),
                    None,
                );
            }
            let top_rim_alpha = (46.0 * lift).round() as u8;
            if top_rim_alpha > 0 && rect.width() > 14.0 * scale {
                let inset = (radius * 0.82).min(rect.width() * 0.25);
                let top = header_rect.min.y + 0.85 * scale;
                let edge = Rect::from_min_max(
                    Vec2::new(header_rect.min.x + inset, top),
                    Vec2::new(header_rect.max.x - inset, top + 0.95 * scale),
                );
                let edge_light = eui::ThemePalette::blend(grab.color, Color32::white(), 0.60);
                renderer.draw_linear_gradient_rounded(
                    edge,
                    &[
                        (0.0, edge_light.with_alpha(0)),
                        (0.21, edge_light.with_alpha(top_rim_alpha / 2)),
                        (0.5, edge_light.with_alpha(top_rim_alpha)),
                        (0.79, edge_light.with_alpha(top_rim_alpha / 2)),
                        (1.0, edge_light.with_alpha(0)),
                    ],
                    90.0,
                    0.45 * scale,
                );
            }
            if let Some((core, halo)) =
                grab_header_sheen(header_rect, scale, glint_t, lift, grab.color)
            {
                // Reuse the analytic soft-coverage primitive: one quad, no
                // temporary texture, with real falloff on both axes.
                renderer.draw_rounded_rect_with_shadow(
                    core,
                    core.height() * 0.5,
                    None,
                    None,
                    Some(halo),
                );
            }
            renderer.pop_clip();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_grab_keeps_rim_without_extra_corner_geometry() {
        // 同一张可见卡片作为主抓握或随组抓握时应得到相同的描边；
        // 不把阴影、普通选中态或连线几何算进这层断言。
        let mut graph = BlueprintEditor::new();
        let visible = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let other = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(800., 800.));
        let rect = Rect::from_min_max(Vec2::splat(60.), Vec2::new(240., 150.));
        let mut font = eui::FontAtlas::default();
        let mut vertices = |primary, seconds| {
            let mut layer = CanvasVfxLayer::default();
            layer.begin_node_grab(primary, vec![visible, other], Color32::white());
            layer.advance(seconds, eui::MotionTheme::default());
            let mut renderer = Renderer::new(&mut font, None);
            layer.paint_node_grab_decoration(&mut renderer, graph.node(visible).unwrap(), rect, 1.);
            renderer.into_mesh().vertices
        };
        for seconds in [0., 0.1, 0.3] {
            let primary = vertices(visible, seconds);
            assert!(!primary.is_empty(), "the grab rim must remain visible");
            assert_eq!(primary, vertices(other, seconds));
        }
    }
}

#[cfg(test)]
mod grab_sheen_tests {
    use super::*;

    #[test]
    fn grab_glint_keeps_travelling_as_a_quick_release_fades() {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Timeline, Vec2::ZERO);
        let mut layer = CanvasVfxLayer::default();
        layer.begin_node_grab(node, vec![node], Color32::white());
        layer.advance(0.08, eui::MotionTheme::default());
        let before = layer.grab.as_ref().unwrap().clone();
        layer.end_node_grab();
        layer.advance(0.04, eui::MotionTheme::default());
        let after = layer.grab.as_ref().unwrap();
        assert!(after.glint_elapsed > before.glint_elapsed);
        assert!(after.lift < before.lift);
        layer.advance(GRAB_DROP_DURATION, eui::MotionTheme::default());
        assert!(!layer.has_node_grab());
    }

    #[test]
    fn grab_header_sheen_is_one_soft_clipped_pass_and_respects_reduced_motion() {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Timeline, Vec2::ZERO);
        let node = graph.node(node).unwrap();
        let rect = Rect::from_min_max(Vec2::new(30., 50.), Vec2::new(290., 230.));
        let header = Rect::from_min_max(
            rect.min,
            Vec2::new(
                rect.max.x,
                rect.min.y + BlueprintCanvasTheme::DEFAULT.node_header_height,
            ),
        );
        let color = Color32::from_rgba_unmultiplied(60, 165, 219, 255);
        assert!(grab_header_sheen(header, 1., 0., 1., color).is_none());
        assert!(grab_header_sheen(header, 1., 1., 1., color).is_none());
        let (early, early_halo) = grab_header_sheen(header, 1., 0.24, 1., color).unwrap();
        let (mid, mid_halo) = grab_header_sheen(header, 1., 0.5, 1., color).unwrap();
        let (late, late_halo) = grab_header_sheen(header, 1., 0.76, 1., color).unwrap();
        assert!(early.min.x < mid.min.x && mid.min.x < late.min.x);
        assert!(mid_halo.blur > mid.height());
        assert!(mid_halo.color.a() > early_halo.color.a());
        assert!(mid_halo.color.a() > late_halo.color.a());
        assert!(mid_halo.color.a() <= 54);

        let build = |seconds, reduced_motion| {
            let mut layer = CanvasVfxLayer::default();
            layer.begin_node_grab(node.id, vec![node.id], color);
            layer.advance(
                seconds,
                eui::MotionTheme {
                    reduced_motion,
                    ..Default::default()
                },
            );
            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            layer.paint_node_grab_decoration(&mut renderer, node, rect, 1.);
            renderer.into_mesh().vertices
        };
        let sweeping = build(GRAB_GLINT_DURATION * 0.5, false);
        let lens = sweeping
            .iter()
            .filter(|v| v.mode == -3.)
            .collect::<Vec<_>>();
        assert_eq!(lens.len(), 4, "one analytic glow quad");
        assert!(
            lens.iter()
                .all(|v| v.clip_min == header.min && v.clip_max == header.max)
        );
        for vertices in [
            build(0., false),
            build(GRAB_GLINT_DURATION + 0.01, false),
            build(GRAB_GLINT_DURATION * 0.5, true),
        ] {
            assert!(!vertices.is_empty(), "static press feedback remains");
            assert!(
                vertices.iter().all(|v| v.mode != -3.),
                "no repeated or reduced-motion sweep"
            );
        }
    }
}
