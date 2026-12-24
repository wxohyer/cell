//! DockPanel 单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::WidgetSurface;
    use crate::widgets::{
        Label, UiDockRegion,
        widget::{PointerState, WidgetInvalidation},
    };

    #[test]
    fn managed_dock_uses_theme_surface_and_accent_splitter() {
        let light = Theme::light();
        let mut panel = DockPanel::new();
        panel.apply_theme(&light);

        assert_eq!(
            panel.style().container.background,
            Some(light.palette.surface)
        );
        assert_eq!(
            panel.style().splitter_hover_color,
            with_alpha(light.palette.accent, 210)
        );
        assert_eq!(panel.style().splitter_active_color, light.palette.accent);
    }

    #[test]
    fn runtime_resize_action_reports_region_and_clamped_size() {
        let mut panel = DockPanel::new();
        panel.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(160.0))
                .min_size(96.0)
                .max_size(Some(240.0))
                .resizable(true),
        );
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(640.0, 480.0));
        let splitter = panel.splitters[0].hit;
        let start = splitter.min + splitter.size() * 0.5;

        panel.apply_event_state_impl(EventState {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        let output = panel.apply_event_state_impl(EventState {
            pointer: Some(PointerState {
                position: start + Vec2::new(400.0, 0.0),
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });

        assert_eq!(output.cursor_icon, Some(CursorIcon::EwResize));
        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].kind, UiActionKind::Resized);
        assert_eq!(
            output.actions[0].value,
            UiActionValue::DockSize {
                region: UiDockRegion::Left,
                size: 240.0,
            }
        );
    }

    #[test]
    fn default_splitter_uses_modern_hairline_resting_and_centered_highlight() {
        let mut panel = DockPanel::new();
        panel.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.set_top(DockItem::new(Label::new("Toolbar"), DockSize::Pixels(48.0)).resizable(true));
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(640.0, 480.0));

        for splitter in &panel.splitters {
            let highlight = panel.splitter_highlight_rect(splitter);
            match splitter.axis {
                SplitterAxis::Horizontal => {
                    assert_eq!(splitter.visual.height(), 1.0);
                    assert_eq!(highlight.height(), 3.0);
                    assert_eq!(highlight.width(), splitter.visual.width());
                }
                SplitterAxis::Vertical => {
                    assert_eq!(splitter.visual.width(), 1.0);
                    assert_eq!(highlight.width(), 3.0);
                    assert_eq!(highlight.height(), splitter.visual.height());
                }
            }
            assert_eq!(
                (highlight.min + highlight.max) * 0.5,
                (splitter.visual.min + splitter.visual.max) * 0.5
            );
        }
    }

    #[test]
    fn splitter_cursor_uses_only_the_configured_hot_zone_and_stays_during_drag() {
        let style = DockPanelStyle {
            splitter_size: 1.0,
            splitter_hit_extend: 3.0,
            ..DockPanelStyle::default()
        };
        let mut panel = DockPanel::with_style(style);
        panel.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.set_right(
            DockItem::new(Label::new("Inspector"), DockSize::Pixels(180.0)).resizable(true),
        );
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 480.0));
        panel.mark_clean();

        let left_hit = panel.splitters[0].hit;
        let left_y = (left_hit.min.y + left_hit.max.y) * 0.5;
        assert_eq!(left_hit.width(), 4.0);
        assert_eq!(
            panel.update_interaction(Some(PointerState {
                position: Vec2::new(left_hit.min.x - 0.01, left_y),
                ..Default::default()
            })),
            None
        );
        assert_eq!(panel.invalidation(), WidgetInvalidation::Clean);
        assert_eq!(
            panel.update_interaction(Some(PointerState {
                position: Vec2::new(left_hit.max.x, left_y),
                ..Default::default()
            })),
            Some(CursorIcon::EwResize)
        );
        assert_eq!(panel.invalidation(), WidgetInvalidation::Paint);

        panel.update_interaction(Some(PointerState {
            position: Vec2::new(left_hit.max.x, left_y),
            pressed: true,
            released: false,
        }));
        assert_eq!(
            panel.update_interaction(Some(PointerState {
                position: Vec2::new(left_hit.max.x + 80.0, left_y),
                pressed: true,
                released: false,
            })),
            Some(CursorIcon::EwResize)
        );

        let right = &panel.splitters[1];
        assert_eq!(right.hit.width(), 4.0);
        assert_eq!(right.hit.min.x, right.visual.min.x);
        assert_eq!(right.hit.max.x, right.visual.max.x + 3.0);
    }

    #[test]
    fn splitter_hot_zones_avoid_neighbor_scrollbar_edges() {
        let mut panel = DockPanel::new();
        panel.set_top(DockItem::new(Label::new("Top"), DockSize::Pixels(80.0)).resizable(true));
        panel.set_bottom(
            DockItem::new(Label::new("Bottom"), DockSize::Pixels(80.0)).resizable(true),
        );
        panel.set_left(DockItem::new(Label::new("Left"), DockSize::Pixels(120.0)).resizable(true));
        panel
            .set_right(DockItem::new(Label::new("Right"), DockSize::Pixels(120.0)).resizable(true));
        panel.set_center(Label::new("Editor"));
        panel.layout(Vec2::ZERO, Vec2::new(640.0, 480.0));

        for splitter in &panel.splitters {
            match splitter.region {
                DockRegion::Top => {
                    assert_eq!(splitter.hit.min.y, splitter.visual.min.y);
                    assert!(splitter.hit.max.y > splitter.visual.max.y);
                }
                DockRegion::Bottom => {
                    assert_eq!(splitter.hit.min.y, splitter.visual.min.y);
                    assert!(splitter.hit.max.y > splitter.visual.max.y);
                }
                DockRegion::Left => {
                    assert_eq!(splitter.hit.min.x, splitter.visual.min.x);
                    assert!(splitter.hit.max.x > splitter.visual.max.x);
                }
                DockRegion::Right => {
                    assert_eq!(splitter.hit.min.x, splitter.visual.min.x);
                    assert!(splitter.hit.max.x > splitter.visual.max.x);
                }
                DockRegion::Center => unreachable!("center never owns a splitter"),
            }
        }
    }

    fn zero_padding_panel() -> DockPanel {
        DockPanel::with_style(DockPanelStyle {
            padding: Vec2::ZERO,
            ..Default::default()
        })
    }

    fn half_slot() -> OverlaySlot {
        let mut slot = OverlaySlot {
            horizontal: Align::End,
            vertical: Align::Stretch,
            ..Default::default()
        };
        slot.item.size.width = LayoutLength::Percent(0.5);
        slot
    }

    #[test]
    fn slot_percent_uses_allocated_region_and_tracks_resizing() {
        let mut panel = zero_padding_panel();
        let id = panel
            .set_item_with_slot(
                DockRegion::Left,
                DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0)).resizable(true),
                half_slot(),
            )
            .unwrap();
        panel
            .set_center_widget_with_slot(Box::new(crate::Button::new("center")), half_slot())
            .unwrap();
        panel.arrange_in_slot(Rect::from_min_max(
            Vec2::new(10.0, 20.0),
            Vec2::new(650.0, 420.0),
        ));
        assert_eq!(panel.bounds().size(), Vec2::new(640.0, 400.0));
        assert_eq!(panel.left().unwrap().bounds().min, Vec2::new(90.0, 20.0));
        assert_eq!(
            panel.left().unwrap().bounds().size(),
            Vec2::new(80.0, 400.0)
        );
        assert_eq!(panel.center().unwrap().bounds().width(), 239.5);
        assert_eq!(panel.region_rect(DockRegion::Left).unwrap().width(), 160.0);
        assert_eq!(
            panel.region_rect(DockRegion::Center).unwrap().width(),
            479.0
        );
        assert_eq!(panel.region_rect(DockRegion::Top), None);
        assert!(panel.apply_splitter_delta(DockRegion::Left, 240.0, true));
        assert_eq!(panel.left().unwrap().bounds().width(), 120.0);
        assert_eq!(panel.region_rect(DockRegion::Left).unwrap().width(), 240.0);
        let old_splitter = panel.splitters[0].visual;
        let mut slot = half_slot();
        slot.horizontal = Align::Start;
        slot.item.margin.left = 10.0;
        panel.set_slot(id, slot).unwrap();
        panel.arrange_in_slot(panel.bounds());
        assert_eq!(panel.splitters[0].visual, old_splitter);
        assert_eq!(panel.splitter_boundary_for_region(DockRegion::Left), 250.0);
        let hit = panel.splitters[0].hit;
        assert!(panel.captures_pointer_before_children(hit.min + hit.size() * 0.5));
        panel.update_interaction(Some(PointerState {
            position: hit.min,
            pressed: true,
            released: false,
        }));
        panel.update_interaction(Some(PointerState {
            position: hit.min + Vec2::new(20.0, 0.0),
            pressed: false,
            released: false,
        }));
        assert_eq!(panel.left.as_ref().unwrap().current, 260.0);
        assert_eq!(panel.left().unwrap().bounds().width(), 130.0);
    }

    #[test]
    fn invalid_slots_are_atomic_and_replace_remove_clear_identity() {
        let mut panel = zero_padding_panel();
        let id = panel
            .set_item_with_slot(
                DockRegion::Top,
                DockItem::new(crate::Button::new("top"), DockSize::Pixels(60.0)),
                half_slot(),
            )
            .unwrap();
        panel.mark_clean();
        let mut invalid = half_slot();
        invalid.item.margin.right = f32::NAN;
        assert!(panel.set_slot(id, invalid).is_err());
        assert_eq!(panel.slot(id), Some(&half_slot()));
        assert_eq!(panel.invalidation(), WidgetInvalidation::Clean);
        struct LegacyStub {
            id: WidgetId,
            bounds: Rect,
        }
        impl Widget for LegacyStub {
            fn id(&self) -> WidgetId { self.id }
            fn preferred_size(&self) -> Vec2 { Vec2::new(120.0, 40.0) }
            fn layout(&mut self, origin: Vec2, max_size: Vec2) {
                self.bounds = Rect::from_min_max(origin, origin + max_size);
            }
            fn bounds(&self) -> Rect { self.bounds }
            fn render(&self, _: &mut Renderer) {}
            fn invalidation(&self) -> WidgetInvalidation { WidgetInvalidation::Clean }
            fn mark_clean(&mut self) {}
            fn apply_theme(&mut self, _: &Theme) {}
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
        }
        assert!(
            panel
                .set_item_with_slot(
                    DockRegion::Top,
                    DockItem::new(
                        LegacyStub {
                            id: Uuid::new_v4(),
                            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                        },
                        DockSize::Pixels(60.0),
                    ),
                    half_slot()
                )
                .is_err()
        );
        assert_eq!(panel.top().unwrap().id(), id);
        panel.set_top(DockItem::new(
            crate::Button::new("replacement"),
            DockSize::Pixels(60.0),
        ));
        assert_eq!(panel.slot(id), None);
        let center = panel
            .set_center_widget_with_slot(Box::new(crate::Button::new("center")), half_slot())
            .unwrap();
        panel.remove(DockRegion::Center);
        assert_eq!(panel.slot(center), None);
    }

    #[test]
    fn legacy_fraction_remains_fraction_of_remaining_area() {
        let mut panel = zero_padding_panel();
        panel.set_top(
            DockItem::new(crate::Button::new("top"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_bottom(
            DockItem::new(crate::Button::new("bottom"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_left(
            DockItem::new(crate::Button::new("left"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_right(
            DockItem::new(crate::Button::new("right"), DockSize::Fraction(0.5)).min_size(0.0),
        );
        panel.set_center(crate::Button::new("center"));
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 600.0));
        assert_eq!(panel.top.as_ref().unwrap().region_bounds.height(), 300.0);
        assert_eq!(panel.bottom.as_ref().unwrap().region_bounds.height(), 150.0);
        assert_eq!(panel.left.as_ref().unwrap().region_bounds.width(), 400.0);
        assert_eq!(panel.right.as_ref().unwrap().region_bounds.width(), 200.0);
        assert_eq!(panel.content_bounds().size(), Vec2::new(200.0, 150.0));
    }

    #[test]
    fn asymmetric_padding_is_validated_and_used_for_regions() {
        let mut panel = zero_padding_panel();
        let padding = Insets {
            left: 10.0,
            top: 20.0,
            right: 30.0,
            bottom: 40.0,
        };
        panel.set_padding(padding).unwrap();
        assert!(
            panel
                .set_padding(Insets {
                    left: -1.0,
                    ..padding
                })
                .is_err()
        );
        assert_eq!(panel.padding(), padding);
        panel
            .set_center_widget_with_slot(Box::new(crate::Button::new("center")), half_slot())
            .unwrap();
        panel.layout(Vec2::ZERO, Vec2::new(240.0, 160.0));
        assert_eq!(panel.content_bounds().size(), Vec2::new(200.0, 100.0));
        assert_eq!(
            panel.center().unwrap().bounds(),
            Rect::from_min_max(Vec2::new(110.0, 20.0), Vec2::new(210.0, 120.0))
        );
    }

    #[test]
    fn finite_measure_max_is_not_a_percentage_basis() {
        let mut panel = zero_padding_panel();
        let mut slot = half_slot();
        slot.vertical = Align::Start;
        let button = crate::Button::new("intrinsic");
        let intrinsic = button.measure(LayoutConstraints::loose(Vec2::new(500.0, 200.0)));
        panel
            .set_center_widget_with_slot(Box::new(button), slot)
            .unwrap();
        let loose = panel.measure_with(MeasureInput::loose(Vec2::new(500.0, 200.0)));
        assert_eq!(loose, intrinsic);
        let known = panel.measure_with(MeasureInput {
            constraints: LayoutConstraints::loose(Vec2::new(500.0, 200.0)),
            known_outer_size: [Some(500.0), None],
        });
        assert_eq!(known.x, 250.0);
    }

    #[test]
    fn removing_a_dragged_region_releases_splitter_ownership() {
        let mut panel = zero_padding_panel();
        panel.set_left(
            DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.set_right(
            DockItem::new(crate::Button::new("right"), DockSize::Pixels(160.0)).resizable(true),
        );
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 400.0));
        let position = panel.splitters[1].hit.min;
        panel.update_interaction(Some(PointerState {
            position,
            pressed: true,
            released: false,
        }));
        assert!(panel.drag_state.is_some());
        panel.remove(DockRegion::Right);
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 400.0));
        assert!(panel.drag_state.is_none());
        panel.update_interaction(Some(PointerState {
            position,
            pressed: false,
            released: false,
        }));
        assert_eq!(panel.left.as_ref().unwrap().current, 160.0);
    }

    #[test]
    fn slot_drag_uses_region_origin_with_padding() {
        let mut panel = DockPanel::new();
        panel
            .set_item_with_slot(
                DockRegion::Left,
                DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0)).resizable(true),
                half_slot(),
            )
            .unwrap();
        panel.layout(Vec2::new(20.0, 30.0), Vec2::new(800.0, 400.0));
        let position = panel.splitters[0].hit.min;
        panel.update_interaction(Some(PointerState {
            position,
            pressed: true,
            released: false,
        }));
        panel.update_interaction(Some(PointerState {
            position: position + Vec2::new(20.0, 0.0),
            pressed: false,
            released: false,
        }));
        assert_eq!(panel.left.as_ref().unwrap().current, 180.0);
    }

    #[test]
    fn scene_drag_survives_pointer_leave_child_bubbles_and_cancels_on_escape() {
        use crate::widgets::widget::PointerCaptureRequest;
        use crate::widgets::{PointerEvent, UiEventKind, UiKeyEvent};
        use input::UiModifiers;

        let mut panel = DockPanel::new();
        let left_id = panel.set_left(
            DockItem::new(crate::Button::new("left"), DockSize::Pixels(160.0))
                .min_size(80.0)
                .max_size(Some(320.0))
                .resizable(true),
        );
        panel.set_center(crate::Button::new("center"));
        panel.layout(Vec2::ZERO, Vec2::new(800.0, 400.0));
        let start = panel.splitters[0].hit.min + Vec2::new(1.0, 40.0);
        let dock_id = panel.id();

        let dispatch =
            |panel: &mut DockPanel, phase: UiEventPhase, target: WidgetId, kind: UiEventKind| {
                let path = [dock_id, target];
                let mut ctx = EventContext::new(phase, target, dock_id, &path);
                let event = UiEvent { target, kind };
                panel.handle_event(&mut ctx, &event);
                ctx.finish().1
            };

        // 1. Primary Down on splitter captures pointer and starts drag (baseline=160).
        let down = dispatch(
            &mut panel,
            UiEventPhase::Target,
            dock_id,
            UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: PointerButton::Primary,
                position: start,
                pressed: true,
                modifiers: UiModifiers::default(),
            }),
        );
        assert_eq!(
            down.pointer_capture,
            Some(PointerCaptureRequest::Capture(dock_id))
        );
        assert!(panel.drag_state.is_some());

        // 2. PointerLeave while dragging MUST NOT drop the active drag!
        let _ = dispatch(
            &mut panel,
            UiEventPhase::Target,
            dock_id,
            UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Leave,
                button: PointerButton::Primary,
                position: Vec2::new(-50.0, 40.0),
                pressed: true,
                modifiers: UiModifiers::default(),
            }),
        );
        assert!(
            panel.drag_state.is_some(),
            "PointerLeave must not drop active drag"
        );

        // 3. Bubbled events from child widgets MUST NOT interfere with drag.
        let _ = dispatch(
            &mut panel,
            UiEventPhase::Bubble,
            left_id,
            UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Up,
                button: PointerButton::Primary,
                position: start,
                pressed: false,
                modifiers: UiModifiers::default(),
            }),
        );
        assert!(
            panel.drag_state.is_some(),
            "Bubbled child Up must not cancel drag"
        );

        // 4. Right-click Down/Up must not hijack or drop active drag.
        let _ = dispatch(
            &mut panel,
            UiEventPhase::Target,
            dock_id,
            UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: PointerButton::Secondary,
                position: start,
                pressed: true,
                modifiers: UiModifiers::default(),
            }),
        );
        assert!(panel.drag_state.is_some());

        // 5. Drag move updates size smoothly (zero padding jump even without slots!).
        let mv = dispatch(
            &mut panel,
            UiEventPhase::Target,
            dock_id,
            UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                button: PointerButton::Primary,
                position: start + Vec2::new(60.0, 0.0),
                pressed: true,
                modifiers: UiModifiers::default(),
            }),
        );
        assert_eq!(panel.left.as_ref().unwrap().current, 220.0);
        assert_eq!(mv.invalidation, WidgetInvalidation::Layout);

        // 6. Escape cancels drag, releases pointer capture, and restores baseline=160!
        let esc = dispatch(
            &mut panel,
            UiEventPhase::Target,
            dock_id,
            UiEventKind::Key(UiKeyEvent {
                key: UiKey::Escape,
                repeat_count: 1,
                modifiers: UiModifiers::default(),
            }),
        );
        assert!(panel.drag_state.is_none());
        assert_eq!(panel.left.as_ref().unwrap().current, 160.0);
        assert_eq!(esc.pointer_capture, Some(PointerCaptureRequest::Release));
    }
}
