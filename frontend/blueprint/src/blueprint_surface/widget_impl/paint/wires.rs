//! 本帧的融合、拖线和排斥反馈只用于绘制，不为松手确认提供命中结果。

use super::*;
use crate::blueprint_paint::{DragWireSense, PinHint, Repulsion, WireFusion, WireObstacle};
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
    hint: Option<(PinHint, PinDirection)>,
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
        let hint = candidate
            .filter(|c| {
                // 固定样本和只读拖动也会绘制液滴，但不能确认连接。
                let Some(Gesture::Wire { context, .. }) = &self.interaction.gesture else {
                    return false;
                };
                if !self.editable(*context) || c.distance > WireFusion::range_for_scale(scale) {
                    return false;
                }
                // 两条路径都优先选最近的兼容引脚。仅当排斥效果指向不兼容引脚时，
                // 才需复核松手范围内是否还有优先级更高的候选，避免给出相反提示。
                c.compatible
                    || self.wire_candidate(d, node, pin, pointer, origin, scale) == Some(*c)
            })
            .and_then(|candidate| {
                let direction = d.node(candidate.node)?.pin(candidate.pin)?.direction;
                let (from, to) = match definition.direction {
                    PinDirection::Output => (definition.data_type, candidate.data_type),
                    PinDirection::Input => (candidate.data_type, definition.data_type),
                };
                let hint = if candidate.compatible {
                    PinHint::connection(from, to)
                } else {
                    PinHint::Blocked(candidate.data_type)
                };
                Some((hint, direction))
            });
        let sense = self.drag_wire_sense(
            d,
            (node, pin),
            definition.data_type,
            pointer,
            candidate,
            (origin, scale),
            tuning,
        );
        let excluded_target = candidate.map(|c| c.node);
        let obstacles = self.collect_drag_wire_obstacles(
            d,
            s,
            node,
            excluded_target,
            fixed,
            visual_tip,
            (origin, scale),
        );
        let chosen_sides = BlueprintPaint::draw_wire_drag_routed(
            self.colors(),
            r,
            fixed,
            visual_tip,
            definition.direction,
            definition.data_type,
            scale,
            sense,
            &obstacles,
            if candidate.is_some_and(|candidate| !candidate.compatible) {
                crate::blueprint_paint::REPULSION_TIP_RADIUS * scale
            } else {
                tuning.fusion.cursor_radius * scale
            },
        );
        {
            let mut sides = self.render_caches.drag_wire_sides.borrow_mut();
            sides.clear();
            for (id, above) in chosen_sides {
                sides.insert(id, above);
            }
        }
        Some(WireOverlay {
            pointer: visual_tip,
            endpoint,
            compatible: candidate.map(|c| c.compatible),
            data_type: definition.data_type,
            target_type,
            hint,
            repulsion,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn drag_wire_sense(
        &self,
        document: &BlueprintEditor,
        source: (NodeId, usize),
        data_type: PinType,
        pointer: Vec2,
        candidate: Option<WireCandidate>,
        (origin, scale): (Vec2, f32),
        tuning: PinEffectsTuning,
    ) -> Option<DragWireSense> {
        let fusion = tuning.fusion.for_pin(data_type);
        let attraction = WireFusion::scaled_range(fusion.range, scale);
        let preview_range = attraction * 1.85;
        if let Some(c) = candidate {
            let target_direction = document.node(c.node)?.pin(c.pin)?.direction;
            let strength = if c.compatible {
                // 在融合半径之外已过渡到 0.45，进入融合半径后平滑爬升至 1.0，避免边界跳变。
                let fusion_strength =
                    WireFusion::at_with_config(c.distance, scale, fusion).strength;
                (0.45 + 0.55 * fusion_strength).clamp(0.0, 1.0)
            } else {
                let rep_range = (tuning.repulsion.range * scale).max(1.0);
                (1.0 - c.distance / rep_range).clamp(0.0, 1.0)
            };
            return Some(DragWireSense {
                endpoint: c.position,
                target_direction,
                compatible: c.compatible,
                strength,
            });
        }
        // 融合半径外围（1.0x..1.85x）提前柔和预对齐曲度，不触发液滴或松手吸附。
        let preview_candidate = self
            .wire_candidates_in_range(
                document,
                source.0,
                source.1,
                pointer,
                (origin, scale),
                preview_range,
            )
            .into_iter()
            .filter(|c| c.node != source.0 && c.compatible && c.distance <= preview_range)
            .min_by(|a, b| a.distance.total_cmp(&b.distance))?;
        let target_direction = document
            .node(preview_candidate.node)?
            .pin(preview_candidate.pin)?
            .direction;
        let span = (preview_range - attraction).max(1.0);
        let outer = (1.0 - (preview_candidate.distance - attraction) / span).clamp(0.0, 1.0);
        Some(DragWireSense {
            endpoint: preview_candidate.position,
            target_direction,
            compatible: true,
            strength: outer * 0.45,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_drag_wire_obstacles(
        &self,
        document: &Arc<BlueprintEditor>,
        state: &State,
        source_node: NodeId,
        target_node: Option<NodeId>,
        fixed: Vec2,
        visual_tip: Vec2,
        (origin, scale): (Vec2, f32),
    ) -> Vec<WireObstacle> {
        let scale = if scale.is_finite() && scale > 0.05 {
            scale
        } else {
            1.0
        };
        let expand = 140.0 * scale;
        let screen_query = Rect::from_min_max(
            Vec2::new(
                fixed.x.min(visual_tip.x) - expand,
                fixed.y.min(visual_tip.y) - expand,
            ),
            Vec2::new(
                fixed.x.max(visual_tip.x) + expand,
                fixed.y.max(visual_tip.y) + expand,
            ),
        );
        let sides = self.render_caches.drag_wire_sides.borrow();
        let hidden = state.pin_effects.dissolve.preview();
        let scope = state.org.group_scope;
        let mut obstacles = Vec::new();
        if self.ensure_node_spatial_cache(document, scale) {
            let local_query =
                Rect::from_min_max(screen_query.min - origin, screen_query.max - origin);
            let candidates = self
                .render_caches
                .node_spatial
                .borrow()
                .query_rect(local_query);
            for idx in candidates {
                let Some(node) = document.nodes.get(idx) else {
                    continue;
                };
                if node.id == source_node
                    || target_node == Some(node.id)
                    || hidden == Some(node.id)
                    || !crate::organization_view::node_visible(document, scope, node.id)
                {
                    continue;
                }
                let rect = self.node_rect(node, origin, scale);
                if rects_overlap(rect, screen_query) {
                    obstacles.push(WireObstacle {
                        id: node.id,
                        rect,
                        prefer_above: sides.get(&node.id).copied(),
                    });
                }
            }
        } else {
            for node in &document.nodes {
                if node.id == source_node
                    || target_node == Some(node.id)
                    || hidden == Some(node.id)
                    || !crate::organization_view::node_visible(document, scope, node.id)
                {
                    continue;
                }
                let rect = self.node_rect(node, origin, scale);
                if rects_overlap(rect, screen_query) {
                    obstacles.push(WireObstacle {
                        id: node.id,
                        rect,
                        prefer_above: sides.get(&node.id).copied(),
                    });
                }
            }
        }
        obstacles
    }

    pub(super) fn paint_wire_feedback(
        &self,
        r: &mut Renderer,
        frame: &CanvasFrame<'_>,
        selection: &[NodeId],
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
        if wire_overlay.is_none() {
            let mut sides = self.render_caches.drag_wire_sides.borrow_mut();
            if !sides.is_empty() {
                sides.clear();
            }
        }
        let full_pin_overlay_needed = release.is_some() || wire_overlay.is_some();
        if !previewing {
            self.draw_interaction_feedback(r, d, s, selection, origin, scale);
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
                effect.opacity(),
                tuning,
            );
        }
        if !previewing {
            if full_pin_overlay_needed {
                self.draw_pin_overlay(r, d, origin, scale, fused_pin);
            } else {
                self.draw_targeted_pin_overlay(r, d, selection, origin, scale, fused_pin);
            }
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
                BlueprintPaint::draw_repulsion_brush_guide(self.colors(), r, brush);
            }
        }
        if !previewing {
            self.draw_hovered_pins(r, d, origin, scale, fused_pin);
        }
        if previewing || s.pin_effects.manual || s.pin_effects.preview.is_some() {
            return;
        }
        if let Some(overlay) = wire_overlay {
            if let Some((hint, direction)) = overlay.hint {
                hint.draw(
                    self.colors(),
                    r,
                    (overlay.endpoint, direction),
                    self.bounds,
                    1.,
                );
            }
        } else if release.is_none()
            && self.interaction.gesture.is_none()
            && self.interaction.marquee.is_none()
            && self.interaction.drag.is_none()
            && self.inline_editor.field.is_none()
            && let Some((id, stable_pin)) = self.hover.pin_hover.target
            && let Some(node) = d.node(id)
            && let Some(index) = node.pin_index(stable_pin)
            && let Some(pin) = node.pin(index)
            && !self.hidden_pin(node, index)
        {
            let strength = self.hover.pin_hover.strength(node, index);
            // 快速掠过时不弹标签。减少动效模式下直接显示。
            if strength > 0.7 {
                let anchor = self.pin_position(node, index, origin, scale);
                PinHint::Port(pin.direction, pin.data_type).draw(
                    self.colors(),
                    r,
                    (anchor, pin.direction),
                    self.bounds,
                    ((strength - 0.7) / 0.3).clamp(0., 1.),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::NodeTemplate;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn drag_hint_requires_an_editable_gesture_and_agrees_with_release() {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(NodeTemplate::String, Vec2::new(30., 40.));
        let print = graph.add_node(NodeTemplate::PrintString, Vec2::new(360., 40.));
        let document = Arc::new(graph);
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&document),
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        let views = BlueprintViews::new();
        views.sync(Some(document.clone()), None, String::new());
        views.set_edit_context(Some(context), false, false);
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(800., 600.));
        let origin = Vec2::ZERO;
        let scale = 1.;
        let print = document.node(print).unwrap();
        let flow = view.pin_position(print, 0, origin, scale);
        let text = view.pin_position(print, 1, origin, scale);
        let mut atlas = eui::FontAtlas::default();
        let mut hint = |pointer, editing: bool| {
            view.interaction.gesture = editing.then_some(Gesture::Wire {
                transfer: None,
                context,
                node,
                pin: 0,
                pointer,
                origin,
                scale,
            });
            let state = views.state.borrow();
            let frame = CanvasFrame {
                state: &state,
                document: &document,
                origin,
                scale,
            };
            let (candidate, visual_tip, repulsion) = view.wire_visual_candidate(
                &document,
                (node, 0),
                pointer,
                (origin, scale),
                state.pin_effects.tuning,
                WireVisualTarget::Drag,
            );
            let drag = WireDrag {
                node,
                pin: 0,
                pointer,
                candidate,
                visual_tip,
                repulsion,
            };
            let overlay = view
                .paint_wire_drag(&mut Renderer::new(&mut atlas, None), &frame, drag)
                .unwrap();
            (overlay.compatible, overlay.hint)
        };
        // 执行引脚触发排斥，但相距 24 的字符串输入仍在松手吸附半径内。
        assert_eq!(hint(flow, true), (Some(false), None));
        assert_eq!(
            hint(text, true),
            (
                Some(true),
                Some((PinHint::Compatible(PinType::String), PinDirection::Input))
            )
        );
        assert_eq!(hint(text, false), (Some(true), None));
        let snapped = view
            .wire_candidate(&document, node, 0, flow, origin, scale)
            .unwrap();
        assert_eq!((snapped.node, snapped.pin), (print.id, 1));
        assert!(views.take_edit_actions().is_empty());
    }
}
