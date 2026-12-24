//! 固定 Pin 样本和只读画布拖动共用正式连线的绘制入口。

use super::*;
use editor_input::{PinEffectsDragIntent, PinEffectsDragMode};

pub(super) enum WireVisualTarget {
    Drag,
    Fixed(NodeId, usize),
    Nearest,
}

pub(super) struct WireVisualPointer {
    pub(super) node: NodeId,
    pub(super) pin: usize,
    pub(super) pointer: Vec2,
    pub(super) target: WireVisualTarget,
}

impl PinEffectsDrag {
    fn mode(&self) -> PinEffectsDragMode {
        if self.preview_generation.is_some() {
            PinEffectsDragMode::Placement
        } else {
            PinEffectsDragMode::Manual
        }
    }

    fn valid(
        &self,
        document: &Arc<BlueprintEditor>,
        state: &State,
        bounds: Rect,
        transform: (Vec2, f32),
    ) -> bool {
        state.read_only
            && match self.preview_generation {
                Some(generation) => {
                    state.pin_effects.preview.is_some()
                        && state.pin_effects.preview_generation == generation
                }
                None => state.pin_effects.manual,
            }
            && Arc::as_ptr(document) == self.document.as_ptr()
            && self.bounds == bounds
            && (self.origin, self.scale) == transform
            && self.scope == state.org.group_scope
    }
}

impl View {
    pub(super) fn wire_visual_pointer(
        &self,
        document: &Arc<BlueprintEditor>,
        state: &State,
        (origin, scale): (Vec2, f32),
    ) -> Option<WireVisualPointer> {
        if let Some(Gesture::Wire {
            node, pin, pointer, ..
        }) = self.interaction.gesture.as_ref()
            && self.gesture_at_presented_bounds()
        {
            return Some(WireVisualPointer {
                node: *node,
                pin: *pin,
                pointer: *pointer,
                target: WireVisualTarget::Drag,
            });
        }
        if let Some(drag) = &self.interaction.pin_effects_drag
            && drag.valid(document, state, self.bounds, (origin, scale))
        {
            return Some(WireVisualPointer {
                node: drag.node,
                pin: drag.pin,
                pointer: drag.pointer,
                target: match drag.mode() {
                    PinEffectsDragMode::Placement => WireVisualTarget::Nearest,
                    PinEffectsDragMode::Manual => WireVisualTarget::Drag,
                },
            });
        }
        let (owner, preview) = state.pin_effects.preview.as_ref()?;
        if Arc::as_ptr(document) != owner.as_ptr()
            || !crate::organization_view::node_visible(
                document,
                state.org.group_scope,
                preview.source_node,
            )
            || !crate::organization_view::node_visible(
                document,
                state.org.group_scope,
                preview.target_node,
            )
        {
            return None;
        }
        let (pointer, target) = if let Some(position) = state.pin_effects.position {
            (origin + position * scale, WireVisualTarget::Nearest)
        } else {
            if state.pin_effects.manual {
                return None;
            }
            let target = document.node(preview.target_node)?;
            (
                self.pin_position(target, preview.target_pin, origin, scale)
                    + preview.offset * scale,
                WireVisualTarget::Fixed(preview.target_node, preview.target_pin),
            )
        };
        contains(self.bounds, pointer).then_some(WireVisualPointer {
            node: preview.source_node,
            pin: preview.source_pin,
            pointer,
            target,
        })
    }

    pub(super) fn cancel_stale_pin_effects_drag(&mut self) {
        let stale = self
            .interaction
            .pin_effects_drag
            .as_ref()
            .is_some_and(|drag| {
                let state = self.state.borrow();
                state.author.document.as_ref().is_none_or(|document| {
                    !drag.valid(document, &state, self.bounds, self.transform(document))
                })
            });
        if stale {
            self.interaction.pin_effects_drag = None;
            self.interaction.release_pointer_pending = true;
            self.dirty = true;
        }
    }

    pub(super) fn handle_pin_effects_input(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        pointer: Option<&editor_input::PointerIntent>,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        let active = self
            .interaction
            .pin_effects_drag
            .as_ref()
            .map(PinEffectsDrag::mode);
        let Some(intent) = editor_input::pin_effects_drag(event, pointer, active) else {
            return false;
        };
        match intent {
            PinEffectsDragIntent::Begin { position, mode } => {
                if !self.begin_pin_effects_drag(document, position, mode) {
                    return false;
                }
                ctx.set_cursor_icon(eui::CursorIcon::Hidden);
                ctx.capture_pointer();
                ctx.request_focus();
            }
            PinEffectsDragIntent::Follow(position) => {
                if let Some(drag) = &mut self.interaction.pin_effects_drag {
                    drag.pointer = position;
                }
                ctx.set_cursor_icon(eui::CursorIcon::Hidden);
            }
            PinEffectsDragIntent::Finish(position) => {
                if let Some(drag) = self.interaction.pin_effects_drag.take()
                    && drag.mode() == PinEffectsDragMode::Placement
                {
                    let position = (position.unwrap_or(drag.pointer) - drag.origin) / drag.scale;
                    self.state.borrow_mut().pin_effects.position = Some(position);
                }
                ctx.set_cursor_icon(eui::CursorIcon::Default);
                ctx.release_pointer();
            }
            PinEffectsDragIntent::Cancel => {
                self.interaction.pin_effects_drag = None;
                ctx.set_cursor_icon(eui::CursorIcon::Default);
                ctx.release_pointer();
            }
            PinEffectsDragIntent::Consume => {
                ctx.stop_propagation();
                return true;
            }
        }
        self.dirty = true;
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }

    fn begin_pin_effects_drag(
        &mut self,
        document: &Arc<BlueprintEditor>,
        position: Vec2,
        mode: PinEffectsDragMode,
    ) -> bool {
        if self.interaction.drag.is_some() || self.interaction.marquee.is_some() {
            return false;
        }
        let state = self.state.borrow();
        if !state.read_only || (!state.pin_effects.manual && state.pin_effects.preview.is_none()) {
            return false;
        }
        let (origin, scale) = self.transform(document);
        if self.painted.get() != state.epoch
            || !state.viewport.painted_canvas.is_some_and(|painted| {
                painted.widget == self.id
                    && painted.bounds == self.bounds
                    && painted.origin == origin
                    && painted.scale == scale
            })
        {
            return false;
        }
        let scope = state.org.group_scope;
        let (node, pin, preview_generation) = match state.pin_effects.preview.as_ref() {
            Some((owner, preview)) if mode == PinEffectsDragMode::Placement => {
                if Arc::as_ptr(document) != owner.as_ptr()
                    || !crate::organization_view::node_visible(document, scope, preview.source_node)
                {
                    return false;
                }
                (
                    preview.source_node,
                    preview.source_pin,
                    Some(state.pin_effects.preview_generation),
                )
            }
            _ if state.pin_effects.manual => {
                let Some((node, pin)) = self.hit_pin(document, position, origin, scale) else {
                    return false;
                };
                (node, pin, None)
            }
            _ => return false,
        };
        drop(state);
        self.interaction.pin_effects_drag = Some(PinEffectsDrag {
            preview_generation,
            document: Arc::downgrade(document),
            node,
            pin,
            pointer: position,
            bounds: self.bounds,
            origin,
            scale,
            scope,
        });
        self.camera.pan_inertia.cancel();
        self.clear_hover();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin_effects::PinEffectParameter;
    use blueprint_editor::{NodeTemplate, PinType};
    use eui::{UiModifiers, UiRuntime};
    use input::UiInputCollector;

    fn view(runtime: &UiRuntime) -> &View {
        runtime.scene().root().as_any().downcast_ref().unwrap()
    }

    fn visual_pointer(runtime: &UiRuntime, document: &Arc<BlueprintEditor>) -> Option<Vec2> {
        let view = view(runtime);
        view.wire_visual_pointer(document, &view.state.borrow(), view.transform(document))
            .map(|visual| visual.pointer)
    }

    #[test]
    fn dragged_wire_uses_one_incenter_brush_for_two_incompatible_pins() {
        let mut graph = BlueprintEditor::new();
        let source = graph.add_node(NodeTemplate::String, Vec2::new(40., 100.));
        let target = graph.add_node(NodeTemplate::Branch, Vec2::new(400., 40.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(Arc::clone(&graph)), None, String::new());
        views.set_edit_context(None, true, false);
        views.set_pin_effects_manual_preview(true);

        let mut runtime = UiRuntime::new(eui::UiScene::from_boxed(views.canvas_widget()));
        let mut input = UiInputCollector::default();
        let viewport = Vec2::new(900., 600.);
        let update = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
            runtime.update_with_input(viewport, &input.next_frame_with_delta(None, 0.))
        };
        runtime.update(viewport);
        let (origin, scale) = view(&runtime).transform(&graph);
        let start = view(&runtime).pin_position(graph.node(source).unwrap(), 0, origin, scale);
        let target = graph.node(target).unwrap();
        let input_positions: Vec<_> = target
            .pins()
            .iter()
            .enumerate()
            .filter(|(_, pin)| pin.direction == PinDirection::Input)
            .map(|(pin, _)| view(&runtime).pin_position(target, pin, origin, scale))
            .collect();
        let [flow, boolean] = input_positions.as_slice() else {
            panic!("Branch should expose two inputs");
        };

        input.pointer_moved(start);
        input.primary_pressed();
        update(&mut runtime, &mut input);
        assert!(runtime.scene().has_active_pointer_capture());

        let mut tuning = PinEffectsTuning::DEFAULT;
        tuning.set(PinEffectParameter::RepulsionRange, 32.);
        views.set_pin_effects_tuning(tuning);
        let range = tuning.value(PinEffectParameter::RepulsionRange) * scale;
        for (nearest, other) in [(*flow, *boolean), (*boolean, *flow)] {
            let pointer = nearest - Vec2::new(18. * scale, 0.);
            assert!(pointer.distance(other) < range);
            input.pointer_moved(pointer);
            let frame = update(&mut runtime, &mut input);
            let [eui::UiPostProcessEffect::LiquifyBulge(brushes)] =
                frame.mesh.post_process.effects.as_slice()
            else {
                panic!("expected a radial liquify effect");
            };
            assert_eq!(brushes.len(), 1);
            let center = brushes[0].pos;
            let delta = (center - *flow) / scale;
            let flow_gap = (delta.x.abs() - 3.84)
                .max(0.)
                .hypot((delta.y.abs() - 0.84).max(0.));
            assert!(flow_gap >= 7.059);
            assert!(center.distance(*boolean) >= 6.649 * scale);
            assert!(center.distance(pointer) >= 6.499 * scale);
            assert!((14.0..14.1).contains(&(brushes[0].radius / scale)));
            assert_eq!(visual_pointer(&runtime, &graph), Some(pointer));

            views.set_pin_effects_repulsion_guide(true);
            views.invalidate_changed_views(runtime.scene_mut());
            let guided = runtime.update(viewport);
            assert_eq!(guided.mesh.post_process, frame.mesh.post_process);
            assert!(guided.mesh.vertices.len() > frame.mesh.vertices.len());
            views.set_pin_effects_repulsion_guide(false);
            views.invalidate_changed_views(runtime.scene_mut());
        }

        views.set_pin_effects_repulsion_guide(true);
        views.invalidate_changed_views(runtime.scene_mut());
        input.pointer_moved(Vec2::new(70., 60.));
        let frame = update(&mut runtime, &mut input);
        assert!(frame.mesh.post_process.is_empty());
        views.set_pin_effects_repulsion_guide(false);
        views.invalidate_changed_views(runtime.scene_mut());
        assert_eq!(
            runtime.update(viewport).mesh.vertices.len(),
            frame.mesh.vertices.len()
        );
        input.primary_released();
        update(&mut runtime, &mut input);
        assert!(views.take_edit_actions().is_empty());
        assert!(graph.connections.is_empty());
    }

    #[test]
    fn command_release_freezes_the_read_only_wire_before_mouse_up() {
        let mut graph = BlueprintEditor::new();
        let source = graph.add_node(NodeTemplate::String, Vec2::new(40., 100.));
        let target = graph.add_node(NodeTemplate::PrintString, Vec2::new(400., 40.));
        let input_pin = |data_type| {
            graph
                .node(target)
                .unwrap()
                .pins()
                .iter()
                .position(|pin| pin.direction == PinDirection::Input && pin.data_type == data_type)
                .unwrap()
        };
        let string = input_pin(PinType::String);
        let boolean = input_pin(PinType::Boolean);
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(Arc::clone(&graph)), None, String::new());
        views.set_edit_context(None, true, false);
        views.set_pin_effects_manual_preview(true);
        let preview = PinEffectsPreview {
            source_node: source,
            source_pin: 0,
            target_node: target,
            target_pin: string,
            offset: Vec2::new(-26., 0.),
        };
        views.set_pin_effects_preview(Some(preview));

        let mut runtime = UiRuntime::new(eui::UiScene::from_boxed(views.canvas_widget()));
        let mut input = UiInputCollector::default();
        let viewport = Vec2::new(900., 600.);
        let update = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
            runtime.update_with_input(viewport, &input.next_frame_with_delta(None, 0.))
        };
        runtime.update(viewport);
        assert!(visual_pointer(&runtime, &graph).is_none());
        let (origin, scale) = view(&runtime).transform(&graph);
        let boolean_position =
            view(&runtime).pin_position(graph.node(target).unwrap(), boolean, origin, scale);
        let near_boolean = boolean_position - Vec2::new(16. * scale, 0.);
        let empty = Vec2::new(70., 60.);
        let command = UiModifiers {
            command: true,
            ..Default::default()
        };
        input.modifiers_input(command);
        input.pointer_moved(empty);
        input.primary_pressed();
        update(&mut runtime, &mut input);
        assert!(runtime.scene().has_active_pointer_capture());
        assert_eq!(visual_pointer(&runtime, &graph), Some(empty));

        input.pointer_moved(near_boolean);
        let repulsion = update(&mut runtime, &mut input).mesh.post_process.clone();
        assert!(
            !repulsion.is_empty(),
            "the closer Boolean pin repels the String wire"
        );
        assert_eq!(visual_pointer(&runtime, &graph), Some(near_boolean));

        input.modifiers_input(UiModifiers::default());
        let released = update(&mut runtime, &mut input);
        assert_eq!(released.cursor_icon, Some(eui::CursorIcon::Default));
        assert!(!runtime.scene().has_active_pointer_capture());
        let frozen = views.state.borrow().pin_effects.position.unwrap();
        assert!(
            visual_pointer(&runtime, &graph)
                .unwrap()
                .distance(near_boolean)
                < 0.001
        );

        input.pointer_moved(empty);
        input.modifiers_input(command);
        input.pointer_moved(empty + Vec2::splat(20.));
        input.primary_released();
        input.modifiers_input(UiModifiers::default());
        update(&mut runtime, &mut input);
        assert_eq!(views.state.borrow().pin_effects.position, Some(frozen));

        // The closer Boolean pin must not steal a connected String droplet.
        let mut sample = |ratio| {
            let mut tuning = PinEffectsTuning::DEFAULT;
            tuning.set(PinEffectParameter::FusionRange, 48.);
            tuning.set(PinEffectParameter::Softness, 40.);
            tuning.set(PinEffectParameter::SoftnessLimit, 48.);
            tuning.set(PinEffectParameter::SoftnessDistanceRatio, 1.4);
            tuning.set(PinEffectParameter::RepulsionFusionPressure, ratio);
            views.set_pin_effects_tuning(tuning);
            views.invalidate_changed_views(runtime.scene_mut());
            let frame = runtime.update(viewport);
            let fusion: Vec<_> = frame
                .mesh
                .vertices
                .iter()
                .copied()
                .filter(|v| {
                    v.mode < -3.5
                        && !((-17.5..=-9.5).contains(&v.mode)
                            && (v.mode - v.mode.round()).abs() < 1.0e-3)
                })
                .collect();
            assert_eq!(fusion.len(), 4);
            let pressure = match frame.mesh.post_process.effects.as_slice() {
                [] => 0.,
                [eui::UiPostProcessEffect::LiquifyBulge(brushes)] if brushes.len() == 1 => {
                    brushes[0].pressure
                }
                _ => panic!("expected at most one brush"),
            };
            (fusion, pressure)
        };
        let (full, pressure) = sample(100.);
        assert!(pressure > 0.);
        let (default_shape, reduced) = sample(70.);
        assert_eq!(default_shape, full);
        assert!((reduced - pressure * 0.7).abs() < 0.00001);
        assert_eq!(sample(0.), (full, 0.));

        let mut tuning = PinEffectsTuning::DEFAULT;
        assert!(tuning.set(PinEffectParameter::RepulsionCoefficient, 0.11));
        views.set_pin_effects_tuning(tuning);
        views.invalidate_changed_views(runtime.scene_mut());
        let adjusted = runtime.update(viewport).mesh.post_process.clone();
        assert!(!adjusted.is_empty());
        assert_ne!(adjusted, repulsion);
        assert_eq!(views.state.borrow().pin_effects.position, Some(frozen));

        input.pointer_moved(empty);
        input.secondary_pressed();
        let pan = Vec2::new(32., 20.);
        input.pointer_moved(empty + pan);
        input.secondary_released();
        update(&mut runtime, &mut input);
        let (panned_origin, panned_scale) = view(&runtime).transform(&graph);
        assert_eq!(panned_origin, origin + pan);
        assert_eq!(panned_scale, scale);
        assert_eq!(
            visual_pointer(&runtime, &graph),
            Some(panned_origin + frozen * scale)
        );
        input.scroll(Vec2::new(0., 75.));
        update(&mut runtime, &mut input);
        let (zoomed_origin, zoomed_scale) = view(&runtime).transform(&graph);
        assert!(zoomed_scale > scale);
        assert_eq!(
            visual_pointer(&runtime, &graph),
            Some(zoomed_origin + frozen * zoomed_scale)
        );

        views.set_pin_effects_manual_preview(false);
        assert!(views.state.borrow().pin_effects.position.is_none());
        assert!(visual_pointer(&runtime, &graph).is_some());
        assert!(views.take_edit_actions().is_empty());
        assert!(graph.connections.is_empty());
    }
}
