//! 本帧的融合、拖线和排斥反馈只用于绘制，不为松手确认提供命中结果。

use super::*;
use crate::blueprint_paint::Repulsion;
use blueprint_editor::PinType;

pub(super) struct WireEffects {
    pub(super) fused_pin: Option<(NodeId, usize)>,
    pub(super) release: Option<ReleasedFusion>,
    pub(super) previewing: bool,
    drag: Option<WireDrag>,
}

struct WireDrag {
    node: NodeId,
    pin: usize,
    pointer: Vec2,
    candidate: Option<WireCandidate>,
    visual_tip: Vec2,
    repulsion: Option<Repulsion>,
}

struct WireOverlay {
    pointer: Vec2,
    endpoint: Vec2,
    compatible: Option<bool>,
    data_type: PinType,
    target_type: Option<PinType>,
    conversion: Option<(PinType, PinType)>,
    repulsion: Option<Repulsion>,
}

impl View {
    pub(super) fn canvas_wire_effects(&self, frame: &CanvasFrame<'_>) -> WireEffects {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        let tuning = s.pin_effects.tuning;
        let wire_visual = self.wire_visual_pointer(d, s, (origin, scale));
        let drag = wire_visual.map(
            |WireVisualPointer {
                 node,
                 pin,
                 pointer,
                 target,
             }| {
                let (candidate, visual_tip, repulsion) = self.wire_visual_candidate(
                    d,
                    (node, pin),
                    pointer,
                    (origin, scale),
                    tuning,
                    target,
                );
                WireDrag {
                    node,
                    pin,
                    pointer,
                    candidate,
                    visual_tip,
                    repulsion,
                }
            },
        );
        // 融合轮廓覆盖目标 Pin 内部，基础层应跳过这个 Pin。
        let fused_pin = drag
            .as_ref()
            .and_then(|drag| drag.candidate)
            .filter(|c| c.compatible && c.data_type != blueprint_editor::PinType::Flow)
            .map(|c| (c.node, c.pin));
        let release = self
            .interaction
            .released_fusion
            .filter(|effect| self.released_fusion_valid(*effect));
        let fused_pin = fused_pin.or_else(|| {
            let effect = release.filter(|e| e.target_type != blueprint_editor::PinType::Flow)?;
            Some((effect.node, d.node(effect.node)?.pin_index(effect.pin)?))
        });
        WireEffects {
            fused_pin,
            release,
            drag,
            previewing: s.pin_effects.dissolve.preview().is_some(),
        }
    }

    fn paint_wire_drag(
        &self,
        r: &mut Renderer,
        frame: &CanvasFrame<'_>,
        drag: WireDrag,
    ) -> Option<WireOverlay> {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        let tuning = s.pin_effects.tuning;
        let WireDrag {
            node,
            pin,
            pointer,
            candidate,
            visual_tip,
            repulsion,
        } = drag;
        let source = d.node(node)?;
        let definition = source.pin(pin)?;
        let fixed = self.pin_position(source, pin, origin, scale);
        let endpoint = candidate
            .map(|candidate| candidate.position)
            .unwrap_or(pointer);
        let target_type = candidate.map(|candidate| candidate.data_type);
        let conversion = candidate
            .filter(|candidate| candidate.compatible)
            .map(|candidate| match definition.direction {
                PinDirection::Output => (definition.data_type, candidate.data_type),
                PinDirection::Input => (candidate.data_type, definition.data_type),
            });
        BlueprintPaint::draw_wire_drag_trimmed(
            self.colors(),
            r,
            fixed,
            visual_tip,
            definition.data_type,
            if candidate.is_some_and(|candidate| !candidate.compatible) {
                crate::blueprint_paint::REPULSION_TIP_RADIUS * scale
            } else {
                tuning.fusion.cursor_radius * scale
            },
        );
        Some(WireOverlay {
            pointer: visual_tip,
            endpoint,
            compatible: candidate.map(|c| c.compatible),
            data_type: definition.data_type,
            target_type,
            conversion,
            repulsion,
        })
    }

    pub(super) fn paint_wire_feedback(
        &self,
        r: &mut Renderer,
        frame: &CanvasFrame<'_>,
        effects: WireEffects,
    ) {
        let CanvasFrame {
            state: s,
            document: d,
            origin,
            scale,
        } = *frame;
        let tuning = s.pin_effects.tuning;
        let WireEffects {
            drag,
            fused_pin,
            release,
            previewing,
        } = effects;
        let wire_overlay = drag.and_then(|drag| self.paint_wire_drag(r, frame, drag));
        let pin_overlay_needed = release.is_some()
            || s.selection.selected_wire.is_some()
            || self.hover.hovered_wire.is_some()
            || wire_overlay.is_some()
            || self.hover.hovered_node.is_some()
            || !s.selection.selected_nodes.is_empty();
        if !previewing {
            self.draw_interaction_feedback(r, d, s, origin, scale);
        }
        if let Some(field) = self.inline_editor.field
            && self.inline_editor.field_inline.is_some()
            && s.author.context == Some(field.context)
        {
            self.render_inline_field(r);
        }
        if let Some(&WireOverlay {
            pointer,
            endpoint,
            compatible,
            data_type,
            target_type,
            ..
        }) = wire_overlay.as_ref()
            && compatible != Some(false)
        {
            BlueprintPaint::draw_wire_fusion_fade_with_tuning(
                self.colors(),
                r,
                pointer,
                endpoint,
                compatible,
                scale,
                data_type,
                target_type,
                None,
                1.,
                tuning,
            );
        }
        if let Some(effect) = release {
            BlueprintPaint::draw_wire_fusion_fade_with_tuning(
                self.colors(),
                r,
                effect.position(),
                effect.endpoint,
                Some(true),
                effect.scale,
                effect.data_type,
                Some(effect.target_type),
                None,
                effect.opacity(),
                tuning,
            );
        }
        if pin_overlay_needed && !previewing {
            self.draw_pin_overlay(r, d, origin, scale, fused_pin);
        }
        if let Some(&WireOverlay {
            compatible: Some(fused),
            data_type,
            repulsion: Some(effect),
            ..
        }) = wire_overlay.as_ref()
        {
            let brush = if fused {
                BlueprintPaint::push_repulsion_brush(r, effect, scale, tuning.repulsion)
            } else {
                BlueprintPaint::draw_wire_repulsion_overlay(
                    self.colors(),
                    r,
                    effect,
                    scale,
                    data_type,
                    1.0,
                    tuning.repulsion,
                )
            };
            if s.pin_effects.show_repulsion_guide
                && let Some(brush) = brush
            {
                BlueprintPaint::draw_repulsion_brush_guide(r, brush);
            }
        }
        if !previewing {
            self.draw_hovered_pins(r, d, origin, scale, fused_pin);
        }
        if let Some(WireOverlay {
            pointer,
            endpoint,
            compatible: Some(true),
            conversion: Some((from_ty, to_ty)),
            ..
        }) = wire_overlay
        {
            BlueprintPaint::draw_wire_conversion_badge(
                self.colors(),
                r,
                pointer,
                endpoint,
                from_ty,
                to_ty,
                scale,
                tuning,
            );
        }
    }
}
