//! 蓝图画布轻量微反馈与特效叠加层。
//!
//! 所有瞬态微反馈（点击波纹、引脚连接脉冲、节点确认描边等）均在文档坐标系下记录、
//! 仅在 `render_live_region` 顶层绘制，绝不触发 `PanCache` / `PanGpu` / `UiGridTarget`
//! 重建或 GPU 顶点重传；空闲时零帧唤醒，减少动效模式下自动静默。

#![allow(dead_code)]

use blueprint_editor::{BlueprintEditor, BlueprintNode, NodeId};
use eui::Renderer;
use math::{Color32, Rect, Vec2};

/// 单画布并发特效上限，防止高频连点导致顶点数失控。
const MAX_VFX: usize = 64;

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
}

impl CanvasVfxLayer {
    pub(crate) fn is_active(&self) -> bool {
        !self.effects.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.effects.len()
    }

    pub(crate) fn clear(&mut self) {
        self.effects.clear();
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

    /// 推进全部活跃微反馈；返回本帧是否需要重绘。
    pub(crate) fn advance(&mut self, delta: f32, motion: eui::MotionTheme) -> bool {
        if self.effects.is_empty() {
            return false;
        }
        if !motion.enabled || motion.reduced_motion {
            self.effects.clear();
            return true;
        }
        self.effects.retain_mut(|effect| effect.advance(delta));
        true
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
                        (ring_alpha > 0).then(|| {
                            super::stroke(ripple.color.with_alpha(ring_alpha), width)
                        }),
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
}
