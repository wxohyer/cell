#[cfg(test)]
mod overlay_viewport_tests {
    use super::super::*;
    use crate::widgets::{Panel, ScrollView, Select, SizeBox, VBox};

    fn spacer(height: f32) -> SizeBox {
        let mut spacer = SizeBox::new();
        spacer.set_padding(Vec2::ZERO);
        spacer.set_height(Some(height));
        spacer
    }

    #[test]
    fn paint_only_scroll_and_popup_open_refresh_viewport_without_root_layout() {
        let select = Select::new(vec!["Desktop".into(), "Web".into()]);
        let select_id = select.id();
        let mut content = VBox::new();
        content.set_padding(Vec2::ZERO);
        content.set_spacing(0.0);
        content.push(spacer(300.0));
        content.push(select);
        content.push(spacer(300.0));
        let mut scroll = ScrollView::with_content(Box::new(content));
        scroll.set_padding(Vec2::ZERO);
        let scroll_id = scroll.id();
        let mut scene = UiScene::new(scroll);
        let size = Vec2::new(300.0, 200.0);
        scene.update(size, UiInput::default());
        let before = scene.with_widget(select_id, Widget::bounds).unwrap();
        scene
            .with_widget_mut_preserving_structure(scroll_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ScrollView>()
                    .unwrap()
                    .set_scroll_offset(Vec2::new(0.0, 300.0));
            })
            .unwrap();
        scene
            .with_widget_mut_preserving_structure(select_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Select>()
                    .unwrap()
                    .set_open(true);
            })
            .unwrap();

        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert_eq!(scene.with_widget(select_id, Widget::bounds), Some(before));
        let popup = scene
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.owner == select_id)
            .unwrap()
            .bounds;
        assert!(popup.width() > 0.0 && popup.height() > 0.0);
        assert!(popup.min.y >= before.max.y - 300.0);
        assert!(popup.max.y <= size.y);
        assert!(!scene.needs_frame());
        assert!(!scene.update(size, UiInput::default()).mesh_changed);
    }

    #[test]
    fn select_in_panel_opens_with_full_width_when_available_viewport_is_unchanged() {
        let select = Select::new(vec!["Desktop".into(), "Web".into()]);
        let select_id = select.id();
        let mut panel = Panel::new();
        panel.push(select);
        let mut scene = UiScene::new(panel);
        let size = Vec2::new(320.0, 240.0);
        scene.update(size, UiInput::default());
        let field = scene.with_widget(select_id, Widget::bounds).unwrap();
        for _ in 0..2 {
            scene
                .with_widget_mut_preserving_structure(select_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Select>()
                        .unwrap()
                        .set_open(true);
                })
                .unwrap();
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, 0);
            let popup = scene
                .overlay_manager()
                .entries()
                .iter()
                .find(|entry| entry.owner == select_id)
                .unwrap()
                .bounds;
            assert_eq!(popup.min.x, field.min.x);
            assert_eq!(popup.width(), field.width());
            assert!(popup.min.y >= field.max.y && popup.height() > 32.0);
            assert!(popup.max.x <= size.x && popup.max.y <= size.y);
            assert!(!scene.needs_frame());
            scene
                .with_widget_mut_preserving_structure(select_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Select>()
                        .unwrap()
                        .set_open(false);
                })
                .unwrap();
            scene.update(size, UiInput::default());
            assert!(scene.overlay_manager().entries().is_empty());
        }
    }
}

#[cfg(test)]
mod root_slot_compatibility {
    use super::super::*;
    #[test]
    fn legacy_root_size_is_preserved_until_viewport_slot_is_requested() {
        let button = crate::Button::new("Root");
        let mut scene = UiScene::new(button);
        let viewport = Vec2::new(800.0, 600.0);
        scene.update(viewport, UiInput::default());
        let intrinsic = scene.root().bounds();
        assert!(intrinsic.width() < viewport.x && intrinsic.height() < viewport.y);
        scene.set_root_slot_layout(true);
        scene.update(viewport, UiInput::default());
        assert_eq!(scene.root().bounds().size(), viewport);
        scene.set_root_slot_layout(false);
        scene.update(viewport, UiInput::default());
        assert_eq!(scene.root().bounds(), intrinsic);
    }
}

#[cfg(test)]
mod wheel_consumption_tests {
    use super::super::*;
    use crate::{ItemLayout, LayoutLength, LayoutSize, OverlayPanel, OverlaySlot, SizeBox};
    fn input(point: Vec2, delta: f32) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position: point,
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0., delta),
            ..Default::default()
        }
    }
    fn scroll() -> crate::widgets::ScrollView {
        let mut body = SizeBox::new().with_child(crate::Label::new("tall"));
        body.set_height(Some(600.));
        crate::widgets::ScrollView::with_content(Box::new(body))
    }
    fn slot() -> OverlaySlot {
        OverlaySlot {
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(120.),
                    height: LayoutLength::Pixels(80.),
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn actual_scroll_reports_consumption_and_boundary_returns_unconsumed() {
        let mut root = OverlayPanel::new();
        root.add_child(Box::new(scroll()), slot()).unwrap();
        let mut scene = UiScene::new(root);
        scene.set_root_slot_layout(true);
        scene.update(Vec2::new(240., 160.), UiInput::default());
        assert!(
            scene
                .update(Vec2::new(240., 160.), input(Vec2::new(20., 20.), 2000.))
                .wheel_consumed
        );
        assert!(
            !scene
                .update(Vec2::new(240., 160.), input(Vec2::new(20., 20.), 20.))
                .wheel_consumed
        );
        assert!(
            !scene
                .update(Vec2::new(240., 160.), input(Vec2::new(200., 120.), -20.))
                .wheel_consumed
        );
    }
    #[test]
    fn front_overlay_hit_does_not_scroll_covered_sibling() {
        let mut root = OverlayPanel::new();
        let scroller = scroll();
        let id = scroller.id();
        root.add_child(Box::new(scroller), slot()).unwrap();
        root.add_child(Box::new(crate::Button::new("front")), slot())
            .unwrap();
        let mut scene = UiScene::new(root);
        scene.set_root_slot_layout(true);
        scene.update(Vec2::new(240., 160.), UiInput::default());
        assert!(
            !scene
                .update(Vec2::new(240., 160.), input(Vec2::new(20., 20.), 40.))
                .wheel_consumed
        );
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()),
            Some(Vec2::ZERO)
        );
    }
}

#[cfg(test)]
mod navigation_delegate_tests {
    use super::super::*;
    use crate::widgets::widget::WidgetExt;
    use std::any::Any;
    use std::cell::Cell;
    struct Delegate {
        button: crate::Button,
        consumed: Rc<Cell<usize>>,
    }
    impl Widget for Delegate {
        fn id(&self) -> WidgetId {
            self.button.id()
        }
        fn preferred_size(&self) -> Vec2 {
            self.button.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.button.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.button.bounds()
        }
        fn render(&self, renderer: &mut crate::Renderer) {
            self.button.render(renderer);
        }
        fn mark_clean(&mut self) {
            self.button.mark_clean();
        }
        fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &UiEvent) {
            if matches!(event.kind, UiEventKind::FocusNavigation(_)) && ctx.is_focused() {
                self.consumed.set(self.consumed.get() + 1);
                ctx.stop_propagation();
            } else {
                self.button.handle_event(ctx, event);
            }
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if self.button.is_dirty() {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
        fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
            crate::widgets::widget::WidgetPolicy {
                focus_policy: if true {
                    crate::widgets::widget::FocusPolicy::Strong
                } else {
                    crate::widgets::widget::FocusPolicy::None
                },
                ..crate::widgets::widget::WidgetPolicy::DEFAULT
            }
        }
    }
    #[test]
    fn focused_delegate_consumes_navigation_and_default_widgets_keep_original_ring() {
        let count = Rc::new(Cell::new(0));
        let delegate = Delegate {
            button: crate::Button::new("delegate"),
            consumed: count.clone(),
        };
        let id = delegate.id();
        let mut root = crate::VBox::new();
        root.push(delegate);
        root.push(crate::Button::new("other"));
        let mut runtime = crate::UiRuntime::new(UiScene::new(root));
        runtime.focus_widget(id);
        runtime.update(Vec2::new(300., 150.));
        runtime.focus_next();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(count.get(), 1);
        assert_eq!(runtime.scene().focused_widget(), Some(id));
        runtime.focus_previous();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(count.get(), 2);
        let first = crate::Button::new("first");
        let first_id = first.id();
        let second = crate::Button::new("second");
        let second_id = second.id();
        let mut root = crate::VBox::new();
        root.push(first);
        root.push(second);
        let mut runtime = crate::UiRuntime::new(UiScene::new(root));
        runtime.focus_widget(first_id);
        runtime.update(Vec2::new(300., 150.));
        runtime.focus_next();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(runtime.scene().focused_widget(), Some(second_id));
        runtime.focus_previous();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(runtime.scene().focused_widget(), Some(first_id));
    }
}

#[cfg(test)]
mod font_measurement_input_gate_tests {
    use super::super::*;

    struct GatePaintProbe {
        id: WidgetId,
        bounds: Rect,
        text: String,
        dirty: WidgetInvalidation,
        renders: Rc<std::cell::Cell<usize>>,
        downs: Rc<std::cell::Cell<usize>>,
        mutate_on_down: bool,
    }
    impl Widget for GatePaintProbe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(200.0, 80.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
            self.dirty = WidgetInvalidation::Paint;
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, renderer: &mut Renderer) {
            self.renders.set(self.renders.get() + 1);
            renderer.draw_text(Vec2::ZERO, &self.text, math::Color32::white(), 18.0, None);
        }
        fn invalidation(&self) -> WidgetInvalidation {
            self.dirty
        }
        fn mark_clean(&mut self) {
            self.dirty = WidgetInvalidation::Clean;
        }
        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Target
                && matches!(&event.kind,UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Down)
            {
                self.downs.set(self.downs.get() + 1);
                if self.mutate_on_down {
                    self.text = "BC".into();
                    self.dirty = WidgetInvalidation::Paint;
                    ctx.request_paint();
                }
            }
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }
    fn down() -> UiInputTransaction {
        UiInputTransaction {
            pointer_move: false,
            input: UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
            focus: None,
            semantic: None,
            accessibility: None,
        }
    }
    fn gate_probe(
        mutate_on_down: bool,
    ) -> (
        UiScene,
        Rc<std::cell::Cell<usize>>,
        Rc<std::cell::Cell<usize>>,
    ) {
        let renders = Rc::new(std::cell::Cell::new(0));
        let downs = Rc::new(std::cell::Cell::new(0));
        let probe = GatePaintProbe {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text: "A".into(),
            dirty: WidgetInvalidation::Layout,
            renders: renders.clone(),
            downs: downs.clone(),
            mutate_on_down,
        };
        let mut atlas = FontAtlas::with_manager(crate::FontManager::new());
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        (UiScene::with_font(probe, atlas), renders, downs)
    }
    #[test]
    fn pixel_failure_is_found_before_a_text_input_can_consume_the_transaction() {
        let mut atlas = FontAtlas::with_manager(crate::FontManager::new());
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        let mut editor = crate::TextInput::new();
        editor.set_text("Unprepared glyphs");
        let id = editor.id();
        let mut scene = UiScene::with_font(editor, atlas);
        let frame = scene.update_transactions(
            Vec2::new(200.0, 80.0),
            vec![UiInputTransaction {
                pointer_move: false,
                input: UiInput {
                    text_edit: Some(crate::TextEditState {
                        insert: Some("X".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                focus: Some(UiFocusRequest::Widget(id)),
                semantic: None,
                accessibility: None,
            }],
            0.0,
        );
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<crate::TextInput>()
                .unwrap()
                .text(),
            "Unprepared glyphs"
        );
        assert!(frame.actions.is_empty());
        assert!(frame.ui_events.is_empty());
        assert!(scene.pointer_router.capture.is_none());
        assert_eq!(
            scene.font_atlas().borrow().last_error(),
            Some(crate::FontLoadError::AtlasCapacity)
        );
    }
    #[test]
    fn paint_only_change_must_prepare_before_the_next_transaction_in_the_same_batch() {
        let (mut scene, renders, downs) = gate_probe(true);
        scene.render(Vec2::new(200.0, 80.0));
        assert_eq!(renders.get(), 1);
        let frame = scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down()], 0.0);
        assert_eq!(
            downs.get(),
            1,
            "the second event must not reach an unprepared candidate"
        );
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<GatePaintProbe>()
                .unwrap()
                .text,
            "BC"
        );
        assert!(frame.actions.is_empty());
        assert!(frame.mesh.glyphs.is_empty());
        assert_eq!(
            scene.font_atlas().borrow().last_error(),
            Some(crate::FontLoadError::AtlasCapacity)
        );
    }
    #[test]
    fn clean_content_batches_reuse_prepared_pixels_and_dpr_changes_prepare_once() {
        let (mut scene, renders, downs) = gate_probe(false);
        let first =
            scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down(), down()], 0.0);
        assert_eq!(renders.get(), 1);
        assert_eq!(downs.get(), 3);
        assert!(first.mesh_changed);
        assert!(first.timings.mesh_rebuilt);
        assert!(!first.timings.base_mesh_reused);
        let rasterizations = scene.font_atlas().borrow().glyph_rasterizations();
        for _ in 0..3 {
            scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down()], 0.0);
        }
        assert_eq!(renders.get(), 1);
        assert_eq!(
            scene.font_atlas().borrow().glyph_rasterizations(),
            rasterizations
        );
        scene.set_scale_factor(2.0);
        let scaled = scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down()], 0.0);
        assert_eq!(renders.get(), 2);
        assert!(scaled.mesh_changed);
        assert_eq!(
            scene.font_atlas().borrow().glyph_rasterizations(),
            rasterizations + 1
        );
    }
    #[test]
    fn failed_measurement_rejects_pointer_and_ax_input_and_preserves_actual_focus_fact() {
        let mut atlas = FontAtlas::with_manager(crate::FontManager::new());
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        let atlas = Rc::new(RefCell::new(atlas));
        let button = crate::Button::new("Unprepared glyphs");
        let target = button.id();
        let mut scene =
            UiScene::with_shared_resources(button, atlas.clone(), UiTextureAtlas::default_shared());
        let generation = scene.focus_generation();
        let frame = scene.update_transactions(
            Vec2::new(200., 80.),
            vec![UiInputTransaction {
                pointer_move: false,
                input: UiInput {
                    window_focused: Some(true),
                    pointer: Some(PointerState {
                        position: Vec2::new(20., 20.),
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..Default::default()
                },
                focus: None,
                semantic: None,
                accessibility: Some(crate::semantics::QueuedSemanticsAction::plain(
                    crate::SemanticsActionRequest {
                        target,
                        action: crate::SemanticsAction::Activate,
                    },
                )),
            }],
            0.,
        );
        assert_eq!(
            atlas.borrow().last_error(),
            Some(crate::FontLoadError::AtlasCapacity)
        );
        assert!(frame.actions.is_empty());
        assert!(frame.ui_events.is_empty());
        assert!(frame.mesh.vertices.is_empty());
        assert!(frame.mesh.glyphs.is_empty());
        assert!(scene.is_window_focused());
        assert!(scene.focus_generation() > generation);
        assert!(scene.pointer_router.capture.is_none());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod font_source_mesh_recovery_repro {
    use super::super::*;
    use std::cell::Cell;

    struct PaintCounter {
        id: WidgetId,
        editor: crate::TextInput,
        paints: Rc<Cell<usize>>,
        at_down: Rc<Cell<usize>>,
        portal: bool,
    }
    impl Widget for PaintCounter {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            self.editor.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.editor.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.editor.bounds()
        }
        fn render(&self, renderer: &mut Renderer) {
            // 导出捕获不构成新的普通 Scene 候选；Retainer 的
            // 普通 begin_capture 不启用 recording_widgets，仍计入候选。
            if !renderer.is_recording_widgets() {
                self.paints.set(self.paints.get() + 1);
            }
            renderer.render_widget(&self.editor);
        }
        fn invalidation(&self) -> WidgetInvalidation {
            self.editor.invalidation()
        }
        fn mark_clean(&mut self) {
            self.editor.mark_clean();
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.editor);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.editor);
        }
        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Capture
                && matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Down)
            {
                self.at_down.set(self.paints.get());
            }
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
            Some(self)
        }
        fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
            Some(self)
        }
    }

    impl crate::widgets::widget::OverlayWidget for PaintCounter {
        fn overlay_descriptor(&self) -> Option<crate::OverlayDescriptor> {
            self.portal.then(|| {
                let mut descriptor =
                    crate::OverlayDescriptor::popup(crate::OverlayKind::CustomPopup, self.bounds());
                descriptor.portal = true;
                descriptor
            })
        }
    }
    fn run(mode: &str, ax: bool, export: bool) {
        let fixture = crate::font::FontSourceRecoveryFixture::new("scene-source-mesh-recovery");
        let mut editor = crate::TextInput::new();
        editor.set_text("iiiiWW");
        let editor_id = editor.id();
        let paints = Rc::new(Cell::new(0));
        let at_down = Rc::new(Cell::new(0));
        let counter = PaintCounter {
            id: WidgetId::new_v4(),
            editor,
            paints: paints.clone(),
            at_down: at_down.clone(),
            portal: mode == "portal",
        };
        let root: WidgetRef = match mode {
            #[cfg(feature = "retainer")]
            "retainer" => Box::new(crate::RetainerPanel::new(Box::new(counter))),
            #[cfg(not(feature = "retainer"))]
            "retainer" => unreachable!("Retainer 字体恢复用例需要 retainer feature"),
            _ => Box::new(counter),
        };
        let atlas = FontAtlas::with_manager(fixture.manager.clone());
        let mut scene = UiScene::from_boxed_with_font(root, atlas);
        fixture.hide();
        let (fallback_mesh, fallback_overlay) = scene.render_split(Vec2::new(260.0, 80.0));
        assert!(
            !fallback_mesh.glyphs.is_empty()
                || fallback_overlay
                    .as_ref()
                    .is_some_and(|overlay| !overlay.glyphs.is_empty())
        );
        assert_eq!(paints.get(), 1);
        let (size, padding, bounds) = scene
            .with_widget(editor_id, |widget| {
                let editor = widget.as_any().downcast_ref::<crate::TextInput>().unwrap();
                (
                    editor.style().font_size,
                    editor.style().padding,
                    editor.bounds(),
                )
            })
            .unwrap();
        let service = scene.font_atlas().borrow_mut().measurement_service();
        let stamp = service.measurement_stamp();
        // 独立像素拥有者提供度量参考，不接触 Scene 图集、
        // 失效标记、候选缓存或输入几何。
        let mut reference = FontAtlas::with_manager(fixture.manager.clone());
        let fallback = reference
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                size,
                crate::TextLayoutOptions::default(),
                &crate::FontRequest::default(),
            )
            .unwrap();
        assert!(!fallback.is_reusable());
        fixture.restore();
        assert_eq!(
            fixture
                .manager
                .resolve_fallback(&crate::FontRequest::default(), 'i')
                .font,
            Some(fixture.primary)
        );
        assert_eq!(service.measurement_stamp(), stamp);
        let primary = reference
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                size,
                crate::TextLayoutOptions::default(),
                &crate::FontRequest::default(),
            )
            .unwrap();
        assert!(primary.is_reusable());
        let x = (0..1800)
            .map(|n| n as f32 / 10.0)
            .find(|x| {
                primary.geometry.hit_test(Vec2::new(*x, 1.0))
                    != fallback.geometry.hit_test(Vec2::new(*x, 1.0))
            })
            .unwrap();
        let primary_byte = primary.geometry.hit_test(Vec2::new(x, 1.0));
        let fallback_byte = fallback.geometry.hit_test(Vec2::new(x, 1.0));
        if export {
            let snapshot = scene.mesh_snapshot(Vec2::new(260.0, 80.0));
            assert!(!snapshot.combined_mesh.glyphs.is_empty());
            assert!(
                Arc::ptr_eq(&scene.cached_mesh, &fallback_mesh),
                "export must not silently replace the normal CPU candidate"
            );
            assert_eq!(paints.get(), 1, "export is not a normal candidate repaint");
        }
        let frame = if ax {
            scene.update_with_semantics_action(
                Vec2::new(260.0, 80.0),
                UiInput::default(),
                crate::SemanticsActionRequest {
                    target: editor_id,
                    action: crate::SemanticsAction::SetTextSelection {
                        anchor: primary_byte,
                        focus: primary_byte,
                    },
                },
            )
        } else {
            scene.update_transactions(
                Vec2::new(260.0, 80.0),
                vec![UiInputTransaction {
                    pointer_move: false,
                    input: UiInput {
                        pointer: Some(PointerState {
                            position: Vec2::new(
                                bounds.min.x + padding.x + x,
                                (bounds.min.y + bounds.max.y) * 0.5,
                            ),
                            pressed: true,
                            released: false,
                        }),
                        pointer_pressed: true,
                        ..Default::default()
                    },
                    focus: None,
                    semantic: None,
                    accessibility: None,
                }],
                0.0,
            )
        };
        let cursor = scene
            .with_widget(editor_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::TextInput>()
                    .unwrap()
                    .cursor()
            })
            .unwrap();
        eprintln!(
            "{}",
            serde_json::json!({"mode":mode,"ax":ax,"export":export,"primary_source_uuid":fixture.primary_source.to_string(),
            "same_stamp":service.measurement_stamp()==stamp,"paints_before_input":at_down.get(),"paints_after_frame":paints.get(),
            "primary_hit":primary_byte,"fallback_hit":fallback_byte,"actual_cursor":cursor,
            "old_cpu_quads":fallback_mesh.glyphs.iter().map(|g|[g.min.x,g.max.x]).collect::<Vec<_>>(),
            "new_cpu_quads":frame.mesh.glyphs.iter().map(|g|[g.min.x,g.max.x]).collect::<Vec<_>>(),
            "ime_position":frame.ime_position.map(|p|[p.x,p.y])})
        );
        if ax {
            assert_eq!(cursor, primary_byte);
            return;
        }
        assert!(at_down.get() > 0, "pointer must reach the editor path");
        // 输入前重新准备候选，或继续使用实际上一候选的后备命中几何；
        // 禁止只切换几何而不更新候选。
        let expected = if at_down.get() == 1 {
            fallback_byte
        } else {
            primary_byte
        };
        assert_eq!(
            cursor, expected,
            "hit geometry changed source before its CPU candidate was repainted"
        );
    }
    #[test]
    fn plain_scene_source_restore_keeps_hit_geometry_with_the_current_cpu_mesh() {
        run("plain", false, false);
    }
    #[test]
    #[cfg(feature = "retainer")]
    fn retainer_source_restore_keeps_hit_geometry_with_the_current_cpu_mesh() {
        run("retainer", false, false);
    }
    #[test]
    fn portal_source_restore_keeps_hit_geometry_with_the_current_cpu_mesh() {
        run("portal", false, false);
    }
    #[test]
    fn ax_selection_source_restore_control() {
        run("plain", true, false);
    }
    #[test]
    fn plain_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("plain", false, true);
    }
    #[test]
    #[cfg(feature = "retainer")]
    fn retainer_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("retainer", false, true);
    }
    #[test]
    fn portal_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("portal", false, true);
    }
}

#[test]
fn damage_rect_merge_expands_clamps_caps_and_falls_back_above_50_percent() {
    use super::{DAMAGE_SHADOW_MARGIN_PX, MAX_DAMAGE_RECTS, merge_damage_rects};
    use math::{Rect, Vec2};
    let vp = Rect::from_min_max(Vec2::ZERO, Vec2::new(1000.0, 1000.0));
    // Margin expansion + clamping to viewport.
    let single = merge_damage_rects(
        [Rect::from_min_max(Vec2::new(1.0, 2.0), Vec2::new(20.0, 30.0))],
        vp,
        DAMAGE_SHADOW_MARGIN_PX,
        MAX_DAMAGE_RECTS,
    );
    assert!(!single.full_repaint);
    assert_eq!(single.rects.len(), 1);
    assert_eq!(single.rects[0].min, Vec2::new(0.0, 0.0));
    assert_eq!(single.rects[0].max, Vec2::new(24.0, 34.0));

    // Overlapping rects merge into one.
    let merged = merge_damage_rects(
        [
            Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(50.0, 50.0)),
            Rect::from_min_max(Vec2::new(52.0, 10.0), Vec2::new(90.0, 50.0)),
        ],
        vp,
        DAMAGE_SHADOW_MARGIN_PX,
        MAX_DAMAGE_RECTS,
    );
    assert!(!merged.full_repaint);
    assert_eq!(merged.rects.len(), 1);
    assert_eq!(merged.rects[0].min, Vec2::new(6.0, 6.0));
    assert_eq!(merged.rects[0].max, Vec2::new(94.0, 54.0));

    // Exceeding MAX_DAMAGE_RECTS compacts down to cap.
    let many = (0..12).map(|i| {
        let x = i as f32 * 80.0;
        Rect::from_min_max(Vec2::new(x, 10.0), Vec2::new(x + 12.0, 22.0))
    });
    let capped = merge_damage_rects(many, vp, 0.0, MAX_DAMAGE_RECTS);
    assert!(!capped.full_repaint);
    assert!(capped.rects.len() <= MAX_DAMAGE_RECTS);

    // >50% viewport coverage falls back to full_repaint.
    let large = merge_damage_rects(
        [Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(800.0, 700.0))],
        vp,
        0.0,
        MAX_DAMAGE_RECTS,
    );
    assert!(large.full_repaint);
    assert!(large.rects.is_empty());
}

#[cfg(test)]
mod perf_scenario_tests {
    use super::super::*;
    use math::{Rect, Vec2};

    struct ScenarioColorBox {
    id: WidgetId,
    bounds: Rect,
    desired: Vec2,
    color: math::Color32,
    dirty: bool,
}

impl ScenarioColorBox {
    fn new(desired: Vec2, color: math::Color32) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, desired),
            desired,
            color,
            dirty: false,
        }
    }
}

impl Widget for ScenarioColorBox {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.desired
    }
    fn measure(&self, constraints: crate::LayoutConstraints) -> Vec2 {
        constraints.constrain(self.desired)
    }
    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + self.desired);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.color), None);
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
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[test]
fn scenario_local_damage_inside_scrolled_container_translates_and_clips() {
    let mut panel = crate::layout::panel::Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    panel.style_mut().corner_radii = math::CornerRadii::ZERO;
    panel.style_mut().border_width = 0.0;
    let first_id = panel.push(ScenarioColorBox::new(
        Vec2::new(200.0, 120.0),
        math::Color32::from_rgb(50, 90, 160),
    ));
    let second_id = panel.push(ScenarioColorBox::new(
        Vec2::new(200.0, 80.0),
        math::Color32::from_rgb(80, 140, 200),
    ));
    panel.push(ScenarioColorBox::new(
        Vec2::new(200.0, 400.0),
        math::Color32::from_rgb(100, 100, 100),
    ));
    let mut scene = UiScene::new(panel);
    let vp = Vec2::new(400.0, 300.0);
    let _ = scene.update(vp, UiInput::default());

    // Scroll by 40px then dirty only the second box (screen y: 120-40..200-40 = 80..160).
    let panel_id = scene.root().id();
    scene.with_widget_mut_preserving_structure(panel_id, |w| {
        let p = w.as_any_mut().downcast_mut::<crate::layout::panel::Panel>().unwrap();
        p.scroll_by(Vec2::new(0.0, 40.0));
    });
    let _ = scene.update(vp, UiInput::default());

    scene.with_widget_mut_preserving_structure(second_id, |w| {
        let b = w.as_any_mut().downcast_mut::<ScenarioColorBox>().unwrap();
        b.color = math::Color32::from_rgb(240, 60, 60);
        b.dirty = true;
    });
    let frame = scene.update(vp, UiInput::default());
    assert!(frame.mesh_changed);
    let dmg = scene.last_damage_report();
    assert!(!dmg.full_repaint, "small local dirty box must emit partial damage");
    assert_eq!(dmg.rects.len(), 1);
    let r = dmg.rects[0];
    // Expanded by DAMAGE_SHADOW_MARGIN_PX (4px) around translated [0..200, 80..160].
    assert_eq!(r.min, Vec2::new(0.0, 76.0));
    assert_eq!(r.max, Vec2::new(204.0, 164.0));
    let _ = first_id;
}

#[test]
fn scenario_panel_pure_scroll_hits_transform_only_fast_path() {
    let mut panel = crate::layout::panel::Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    panel.style_mut().corner_radii = math::CornerRadii::ZERO;
    panel.style_mut().border_width = 0.0;
    for i in 0..8 {
        panel.push(ScenarioColorBox::new(
            Vec2::new(200.0, 100.0),
            math::Color32::from_rgb((i * 25) as u8, 120, 200),
        ));
    }
    let mut scene = UiScene::new(panel);
    let vp = Vec2::new(200.0, 200.0);
    let first = scene.update(vp, UiInput::default());
    assert!(first.mesh_changed);
    assert!(first.mesh.transform_slots.len() >= 2);
    let _ = scene.take_pending_transform_updates();

    let panel_id = scene.root().id();
    scene.with_widget_mut_preserving_structure(panel_id, |w| {
        let p = w.as_any_mut().downcast_mut::<crate::layout::panel::Panel>().unwrap();
        assert!(p.scroll_by(Vec2::new(0.0, 18.0)));
    });
    let second = scene.update(vp, UiInput::default());
    assert!(!second.mesh_changed, "Panel pure scroll must take Transform-Only fast path");
    assert!(scene.last_frame_transform_only());
    let updates = scene.take_pending_transform_updates();
    assert!(!updates.is_empty());
    assert_eq!(updates[0].1, cell_graphics::UiTransformSlot::translation(0.0, -18.0));
}

#[test]
fn scenario_nested_scroll_views_render_and_scroll_safely() {
    let inner_content = ScenarioColorBox::new(
        Vec2::new(200.0, 500.0),
        math::Color32::from_rgb(70, 180, 120),
    );
    let mut inner = crate::widgets::ScrollView::with_content(Box::new(inner_content));
    inner.set_padding(Vec2::ZERO);
    inner.set_allow_horizontal_scroll(false);
    inner.style_mut().corner_radii = math::CornerRadii::ZERO;
    inner.style_mut().border_width = 0.0;
    let inner_id = inner.id();

    let mut inner_box = crate::widgets::SizeBox::new();
    inner_box.set_padding(Vec2::ZERO);
    inner_box.set_width(Some(200.0));
    inner_box.set_height(Some(160.0));
    inner_box.set_child(Box::new(inner));

    let mut outer_content = crate::widgets::VBox::new();
    outer_content.set_padding(Vec2::ZERO);
    outer_content.set_spacing(0.0);
    outer_content.push(inner_box);
    outer_content.push(ScenarioColorBox::new(
        Vec2::new(200.0, 300.0),
        math::Color32::from_rgb(90, 90, 140),
    ));

    let mut outer = crate::widgets::ScrollView::with_content(Box::new(outer_content));
    outer.set_padding(Vec2::ZERO);
    outer.set_allow_horizontal_scroll(false);
    outer.style_mut().corner_radii = math::CornerRadii::ZERO;
    outer.style_mut().border_width = 0.0;

    let mut scene = UiScene::new(outer);
    let vp = Vec2::new(200.0, 200.0);
    let first = scene.update(vp, UiInput::default());
    assert!(first.mesh_changed);

    // Inner scroll view has a tighter clip than outer, so neither allocates a nested GPU slot.
    scene.with_widget_mut_preserving_structure(inner_id, |w| {
        let sv = w
            .as_any_mut()
            .downcast_mut::<crate::widgets::ScrollView>()
            .unwrap();
        assert!(sv.scroll_by(Vec2::new(0.0, 30.0)));
    });
    let second = scene.update(vp, UiInput::default());
    assert!(second.mesh.transform_slots.len() <= 1);
    assert!(!scene.last_frame_transform_only());
    let inner_offset = scene
        .with_widget(inner_id, |w| {
            w.as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
        })
        .unwrap();
    assert_eq!(inner_offset, Vec2::new(0.0, 30.0));
}

#[test]
fn scenario_pure_wheel_scroll_skips_index_rebuild_and_mesh_recompile() {
    let mut panel = crate::layout::panel::Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    panel.style_mut().corner_radii = math::CornerRadii::ZERO;
    panel.style_mut().border_width = 0.0;
    for i in 0..8 {
        panel.push(ScenarioColorBox::new(
            Vec2::new(200.0, 100.0),
            math::Color32::from_rgb((i * 25) as u8, 120, 200),
        ));
    }
    let mut scene = UiScene::new(panel);
    let vp = Vec2::new(200.0, 200.0);
    let mut hover = UiInput::default();
    hover.pointer = Some(crate::PointerState {
        position: Vec2::new(100.0, 100.0),
        pressed: false,
        released: false,
    });
    let _ = scene.update(vp, hover);
    assert!(!scene.widget_index_dirty);

    let mut wheel = UiInput::default();
    wheel.pointer = Some(crate::PointerState {
        position: Vec2::new(100.0, 100.0),
        pressed: false,
        released: false,
    });
    wheel.scroll_delta = Vec2::new(0.0, 24.0);
    let frame = scene.update(vp, wheel);
    assert!(frame.wheel_consumed);
    assert!(!scene.widget_index_dirty);
    assert_eq!(frame.timings.layout_passes, 0);
}

struct NarrowClippedBox {
    id: WidgetId,
    bounds: Rect,
    size: Vec2,
    color: math::Color32,
}

impl NarrowClippedBox {
    fn new(size: Vec2, color: math::Color32) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            size,
            color,
        }
    }
}

impl Widget for NarrowClippedBox {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.size
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        let inset = Rect::from_min_max(
            self.bounds.min + Vec2::new(4.0, 4.0),
            self.bounds.max - Vec2::new(4.0, 4.0),
        );
        renderer.push_clip(inset);
        renderer.draw_rect(inset, Some(self.color), None);
        renderer.pop_clip();
    }
    fn invalidation(&self) -> WidgetInvalidation {
        WidgetInvalidation::Clean
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[test]
fn regression_unslotted_content_with_visible_scrollbar_never_freezes_on_scroll_or_drag() {
    let mut sv = crate::widgets::ScrollView::with_content(Box::new(NarrowClippedBox::new(
        Vec2::new(200.0, 600.0),
        math::Color32::from_rgb(220, 60, 60),
    )));
    sv.set_padding(Vec2::ZERO);
    sv.style_mut().corner_radii = math::CornerRadii::ZERO;
    sv.style_mut().border_width = 0.0;
    let sv_id = sv.id();

    let mut scene = UiScene::new(sv);
    let vp = Vec2::new(200.0, 200.0);

    // Hover container and advance frames until scrollbar fades in to full opacity.
    let mut hover = UiInput::default();
    hover.pointer = Some(crate::PointerState {
        position: Vec2::new(100.0, 100.0),
        pressed: false,
        released: false,
    });
    let _ = scene.update(vp, hover);
    for _ in 0..20 {
        let mut step = UiInput::default();
        step.delta_seconds = 0.016;
        let _ = scene.update(vp, step);
    }

    // Grab the first red content vertex's min.y before scrolling.
    let red_min_y = |mesh: &cell_graphics::UiMesh| -> f32 {
        mesh.vertices
            .iter()
            .filter(|v| v.color.r() == 220 && v.color.g() == 60 && v.color.b() == 60)
            .map(|v| v.pos.y)
            .fold(f32::INFINITY, f32::min)
    };
    let initial = scene.update(vp, UiInput::default());
    let y0 = red_min_y(&initial.mesh);
    assert!(y0.is_finite());

    // Wheel scroll: must NOT take transform-only fast path with an orphaned thumb slot;
    // mesh must rebuild and content vertices must shift up by 40px.
    let mut wheel = UiInput::default();
    wheel.pointer = Some(crate::PointerState {
        position: Vec2::new(100.0, 100.0),
        pressed: false,
        released: false,
    });
    wheel.scroll_delta = Vec2::new(0.0, 40.0);
    let after_wheel = scene.update(vp, wheel);
    assert!(after_wheel.wheel_consumed);
    assert!(!scene.last_frame_transform_only());
    assert!(after_wheel.mesh_changed);
    assert!((red_min_y(&after_wheel.mesh) - (y0 - 40.0)).abs() < 1.0);

    // Drag scrollbar thumb down: content vertices must follow the thumb synchronously.
    let thumb_center = Vec2::new(196.0, 24.0);
    let mut down = UiInput::default();
    down.pointer = Some(crate::PointerState {
        position: thumb_center,
        pressed: true,
        released: false,
    });
    down.pointer_pressed = true;
    let _ = scene.update(vp, down);

    let mut drag = UiInput::default();
    drag.pointer = Some(crate::PointerState {
        position: Vec2::new(196.0, 100.0),
        pressed: true,
        released: false,
    });
    let after_drag = scene.update(vp, drag);
    let offset_after_drag = scene
        .with_widget(sv_id, |w| {
            w.as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
                .y
        })
        .unwrap();
    assert!(offset_after_drag > 100.0);
    assert!(!scene.last_frame_transform_only());
    assert!(after_drag.mesh_changed);
    assert!(
        (red_min_y(&after_drag.mesh) - (y0 - offset_after_drag)).abs() < 1.0,
        "content must move synchronously with dragged scrollbar thumb"
    );
}

#[test]
fn scene_overscroll_follows_motion_presets_and_settles_to_idle() {
    for (preset, expect_bounce, expect_overshoot) in [
        (crate::MotionPreset::Tool, true, false),
        (crate::MotionPreset::Expressive, true, true),
        (crate::MotionPreset::Reduced, false, false),
    ] {
        let mut sv = crate::widgets::ScrollView::with_content(Box::new(ScenarioColorBox::new(
            Vec2::new(200.0, 400.0),
            math::Color32::from_rgb(80, 160, 240),
        )));
        sv.set_padding(Vec2::ZERO);
        sv.style_mut().corner_radii = math::CornerRadii::ZERO;
        sv.style_mut().border_width = 0.0;
        let sv_id = sv.id();

        let mut scene = UiScene::new(sv);
        let mut theme = scene.theme().clone();
        theme.motion = crate::MotionTheme::from_preset(preset);
        scene.set_theme(theme).unwrap();

        let vp = Vec2::new(200.0, 200.0);
        let _ = scene.update(vp, UiInput::default());

        // Jump straight to the bottom edge.
        let max_scroll = scene
            .with_widget_mut_preserving_structure(sv_id, |w| {
                let sv = w
                    .as_any_mut()
                    .downcast_mut::<crate::widgets::ScrollView>()
                    .unwrap();
                let max = sv.vertical_scroll_range();
                sv.set_scroll_offset(Vec2::new(0.0, max));
                max
            })
            .unwrap();
        let _ = scene.update(vp, UiInput::default());

        // Hover container and settle scrollbar fade-in so `needs_frame()` only reflects overscroll.
        let pointer = Some(crate::PointerState {
            position: Vec2::new(100.0, 100.0),
            pressed: false,
            released: false,
        });
        let mut hover = UiInput::default();
        hover.pointer = pointer;
        let _ = scene.update(vp, hover);
        for _ in 0..20 {
            let mut step = UiInput::default();
            step.pointer = pointer;
            step.delta_seconds = 1.0 / 60.0;
            let _ = scene.update(vp, step);
        }
        assert!(!scene.needs_frame());

        // Scroll past the bottom edge.
        let mut wheel = UiInput::default();
        wheel.pointer = pointer;
        wheel.delta_seconds = 1.0 / 60.0;
        wheel.scroll_delta = Vec2::new(0.0, 80.0);
        let _ = scene.update(vp, wheel);

        let (logical, visual) = scene
            .with_widget(sv_id, |w| {
                let sv = w
                    .as_any()
                    .downcast_ref::<crate::widgets::ScrollView>()
                    .unwrap();
                (sv.scroll_offset().y, sv.visual_scroll_offset().y)
            })
            .unwrap();
        assert_eq!(logical, max_scroll);
        if !expect_bounce {
            assert_eq!(visual, max_scroll);
            assert!(!scene.needs_frame());
            continue;
        }
        assert!(visual > max_scroll, "{preset:?} should pull past bottom edge");
        assert!(scene.needs_frame());

        let mut min_visual = visual;
        let mut settled = false;
        for _ in 0..160 {
            let mut step = UiInput::default();
            step.pointer = pointer;
            step.delta_seconds = 1.0 / 60.0;
            let _ = scene.update(vp, step);
            let v = scene
                .with_widget(sv_id, |w| {
                    w.as_any()
                        .downcast_ref::<crate::widgets::ScrollView>()
                        .unwrap()
                        .visual_scroll_offset()
                        .y
                })
                .unwrap();
            min_visual = min_visual.min(v);
            if !scene.needs_frame() {
                settled = true;
                break;
            }
        }
        assert!(settled, "{preset:?} overscroll must settle to idle");
        if expect_overshoot {
            assert!(
                min_visual < max_scroll - 0.5,
                "Expressive overscroll should overshoot slightly, min_visual={min_visual}, max_scroll={max_scroll}"
            );
        } else {
            assert!(
                min_visual >= max_scroll,
                "Tool overscroll must not overshoot, min_visual={min_visual}, max_scroll={max_scroll}"
            );
        }
        let final_visual = scene
            .with_widget(sv_id, |w| {
                w.as_any()
                    .downcast_ref::<crate::widgets::ScrollView>()
                    .unwrap()
                    .visual_scroll_offset()
                    .y
            })
            .unwrap();
        assert_eq!(final_visual, max_scroll);
    }
}

#[test]
fn overscroll_bottom_edge_hard_pull_has_zero_vertex_jitter_and_smooth_rebound() {
    for slotted in [true, false] {
        let content: crate::widgets::widget::WidgetRef = if slotted {
            Box::new(ScenarioColorBox::new(
                Vec2::new(200.0, 500.0),
                math::Color32::from_rgb(220, 60, 60),
            ))
        } else {
            Box::new(NarrowClippedBox::new(
                Vec2::new(200.0, 500.0),
                math::Color32::from_rgb(220, 60, 60),
            ))
        };
        let mut sv = crate::widgets::ScrollView::with_content(content);
        sv.set_padding(Vec2::ZERO);
        sv.style_mut().corner_radii = math::CornerRadii::ZERO;
        sv.style_mut().border_width = 0.0;
        let sv_id = sv.id();

        let mut scene = UiScene::new(sv);
        let mut theme = scene.theme().clone();
        theme.motion = crate::MotionTheme::expressive();
        scene.set_theme(theme).unwrap();

        let vp = Vec2::new(200.0, 200.0);
        let _ = scene.update(vp, UiInput::default());
        let max_scroll = scene
            .with_widget_mut_preserving_structure(sv_id, |w| {
                let sv = w
                    .as_any_mut()
                    .downcast_mut::<crate::widgets::ScrollView>()
                    .unwrap();
                let max = sv.vertical_scroll_range();
                sv.set_scroll_offset(Vec2::new(0.0, max));
                max
            })
            .unwrap();
        let pointer = Some(crate::PointerState {
            position: Vec2::new(100.0, 100.0),
            pressed: false,
            released: false,
        });
        let base_frame = scene.update(vp, {
            let mut input = UiInput::default();
            input.pointer = pointer;
            input.delta_seconds = 1.0 / 60.0;
            input
        });

        let red_min_y = |mesh: &cell_graphics::UiMesh| -> f32 {
            mesh.vertices
                .iter()
                .filter(|v| v.color.r() == 220 && v.color.g() == 60 && v.color.b() == 60)
                .map(|v| v.pos.y)
                .fold(f32::INFINITY, f32::min)
        };
        let y_at_bottom = red_min_y(&base_frame.mesh);
        let mut prev_visual = max_scroll;
        let mut prev_y = y_at_bottom;
        let mut peak_visual = max_scroll;
        let mut max_backward_vertex_jump = 0.0_f32;

        // Hard sustained pull at the bottom edge (25px/frame for 25 frames, then pinned).
        for f in 0..40 {
            let mut input = UiInput::default();
            input.pointer = pointer;
            input.delta_seconds = 1.0 / 60.0;
            input.touchpad_scroll = true;
            input.scroll_delta = Vec2::new(0.0, if f % 3 == 0 { 25.0 } else { 15.0 });
            let frame = scene.update(vp, input);
            let visual = scene
                .with_widget(sv_id, |w| {
                    w.as_any()
                        .downcast_ref::<crate::widgets::ScrollView>()
                        .unwrap()
                        .visual_scroll_offset()
                        .y
                })
                .unwrap();
            assert!(
                visual >= prev_visual - 1.0e-4,
                "slotted={slotted} frame={f}: visual jittered backward {prev_visual} -> {visual}"
            );
            prev_visual = visual;
            peak_visual = peak_visual.max(visual);
            if !slotted {
                let y = red_min_y(&frame.mesh);
                // Moving deeper down means content vertices move strictly upward (smaller Y).
                let backward = y - prev_y;
                max_backward_vertex_jump = max_backward_vertex_jump.max(backward);
                prev_y = y;
            }
        }
        assert!(
            (peak_visual - (max_scroll + 64.0)).abs() < 0.01,
            "slotted={slotted}: expected crisp saturation at +64px, got {}",
            peak_visual - max_scroll
        );
        assert!(
            max_backward_vertex_jump <= 1.0e-3,
            "slotted={slotted}: vertex y jittered backward by {max_backward_vertex_jump}px"
        );

        // Release and verify smooth settle to idle.
        let mut settled = false;
        for _ in 0..160 {
            let mut input = UiInput::default();
            input.pointer = pointer;
            input.delta_seconds = 1.0 / 60.0;
            let _ = scene.update(vp, input);
            if !scene.needs_frame() {
                settled = true;
                break;
            }
        }
        assert!(settled, "slotted={slotted}: overscroll must settle to idle");
    }
}

#[test]
fn macos_trackpad_lift_rebounds_on_first_frame_even_with_high_speed_momentum() {
    let mut sv = crate::widgets::ScrollView::with_content(Box::new(NarrowClippedBox::new(
        Vec2::new(200.0, 500.0),
        math::Color32::from_rgb(220, 60, 60),
    )));
    sv.set_padding(Vec2::ZERO);
    sv.style_mut().corner_radii = math::CornerRadii::ZERO;
    sv.style_mut().border_width = 0.0;
    let sv_id = sv.id();

    let mut runtime = crate::UiRuntime::new(UiScene::new(sv));
    let mut theme = runtime.scene().theme().clone();
    theme.motion = crate::MotionTheme::tool();
    runtime.scene_mut().set_theme(theme).unwrap();

    let vp = Vec2::new(200.0, 200.0);
    let mut collector = input::UiInputCollector::default();
    let ptr = Vec2::new(100.0, 100.0);
    collector.pointer_moved(ptr);
    let _ = runtime.update_with_input(vp, &collector.next_frame_with_delta(Some(ptr), 1.0 / 60.0));

    let max_scroll = runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(sv_id, |w| {
            let sv = w
                .as_any_mut()
                .downcast_mut::<crate::widgets::ScrollView>()
                .unwrap();
            let max = sv.vertical_scroll_range();
            sv.set_scroll_offset(Vec2::new(0.0, max));
            max
        })
        .unwrap();
    let _ = runtime.update_with_input(vp, &collector.next_frame_with_delta(Some(ptr), 1.0 / 60.0));

    // Direct fingers touch down and pull hard past bottom edge (50px/frame).
    collector.gesture(input::UiGesture::Scroll, input::UiGesturePhase::Started);
    for _ in 0..10 {
        collector.touchpad_scroll(Vec2::new(0.0, 50.0));
        let _ = runtime.update_with_input(
            vp,
            &collector.next_frame_with_delta(Some(ptr), 1.0 / 60.0),
        );
    }
    let peak = runtime
        .scene()
        .with_widget(sv_id, |w| {
            w.as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .visual_scroll_offset()
                .y
        })
        .unwrap();
    assert!((peak - (max_scroll + 64.0)).abs() < 0.01);

    // Fingers lift off (Ended) AND macOS immediately starts 45px/frame momentum in the very next frame!
    collector.gesture(input::UiGesture::Scroll, input::UiGesturePhase::Ended);
    let _ = runtime.update_with_input(vp, &collector.next_frame_with_delta(Some(ptr), 1.0 / 60.0));
    let first_frame_after_lift = runtime
        .scene()
        .with_widget(sv_id, |w| {
            w.as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .visual_scroll_offset()
                .y
        })
        .unwrap();
    assert!(
        first_frame_after_lift < peak - 1.0,
        "rebound must begin immediately on the lift frame: peak={peak}, first_frame={first_frame_after_lift}"
    );

    collector.gesture(
        input::UiGesture::ScrollMomentum,
        input::UiGesturePhase::Started,
    );
    let mut prev = first_frame_after_lift;
    for i in 0..50 {
        let momentum = (45.0 * 0.90_f32.powi(i)).max(0.15);
        collector.touchpad_scroll(Vec2::new(0.0, momentum));
        let _ = runtime.update_with_input(
            vp,
            &collector.next_frame_with_delta(Some(ptr), 1.0 / 60.0),
        );
        let cur = runtime
            .scene()
            .with_widget(sv_id, |w| {
                w.as_any()
                    .downcast_ref::<crate::widgets::ScrollView>()
                    .unwrap()
                    .visual_scroll_offset()
                    .y
            })
            .unwrap();
        assert!(
            cur <= prev + 1.0e-3,
            "high-speed momentum must not stall rebound after lift: i={i}, prev={prev}, cur={cur}"
        );
        prev = cur;
    }
    collector.gesture(
        input::UiGesture::ScrollMomentum,
        input::UiGesturePhase::Ended,
    );
    let _ = runtime.update_with_input(vp, &collector.next_frame_with_delta(Some(ptr), 1.0 / 60.0));
    assert_eq!(prev, max_scroll);
}

#[test]
fn nested_scroll_at_inner_edge_scrolls_outer_instead_of_bouncing_inner() {
    let mut inner = crate::widgets::ScrollView::with_content(Box::new(ScenarioColorBox::new(
        Vec2::new(200.0, 500.0),
        math::Color32::from_rgb(120, 120, 220),
    )));
    inner.set_padding(Vec2::ZERO);
    let inner_id = inner.id();

    let mut inner_box = crate::widgets::SizeBox::new();
    inner_box.set_padding(Vec2::ZERO);
    inner_box.set_height(Some(160.0));
    inner_box.set_child(Box::new(inner));

    let mut outer_content = crate::widgets::VBox::new();
    outer_content.set_padding(Vec2::ZERO);
    outer_content.set_spacing(0.0);
    outer_content.push(inner_box);
    outer_content.push(ScenarioColorBox::new(
        Vec2::new(200.0, 300.0),
        math::Color32::from_rgb(120, 220, 120),
    ));

    let mut outer = crate::widgets::ScrollView::with_content(Box::new(outer_content));
    outer.set_padding(Vec2::ZERO);
    let outer_id = outer.id();

    let mut scene = UiScene::new(outer);
    let vp = Vec2::new(200.0, 200.0);
    let _ = scene.update(vp, UiInput::default());

    // Push inner straight to its bottom edge.
    scene.with_widget_mut_preserving_structure(inner_id, |w| {
        let sv = w
            .as_any_mut()
            .downcast_mut::<crate::widgets::ScrollView>()
            .unwrap();
        sv.set_scroll_offset(Vec2::new(0.0, f32::MAX));
    });
    let _ = scene.update(vp, UiInput::default());

    // Scrolling down further over inner must chain to outer, NOT overscroll inner.
    let mut wheel = UiInput::default();
    wheel.pointer = Some(crate::PointerState {
        position: Vec2::new(100.0, 80.0),
        pressed: false,
        released: false,
    });
    wheel.scroll_delta = Vec2::new(0.0, 40.0);
    let frame = scene.update(vp, wheel);
    assert!(frame.wheel_consumed);

    let (inner_logical, inner_visual) = scene
        .with_widget(inner_id, |w| {
            let sv = w
                .as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap();
            (sv.scroll_offset().y, sv.visual_scroll_offset().y)
        })
        .unwrap();
    let outer_offset = scene
        .with_widget(outer_id, |w| {
            w.as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
                .y
        })
        .unwrap();
    assert_eq!(inner_visual, inner_logical);
    assert_eq!(outer_offset, 40.0);
}
}
