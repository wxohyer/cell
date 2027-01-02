use super::types::zero_rect;
use super::*;
use eui::widgets::ScrollView;
use eui::{
    EventContext, FocusPolicy, PointerEventKind, PointerState, Select, SizeBox, TextInput, UiEvent,
    UiEventKind, UiEventPhase, UiInput, UiScene, VBox,
};
use std::{cell::Cell, rc::Rc};

struct AnimatedCapture {
    id: WidgetId,
    bounds: Rect,
    cancelled: Rc<Cell<usize>>,
}

#[cfg(feature = "retainer")]
#[test]
fn collapsed_view_retainer_repaints_changed_content_after_visible_sibling_frames() {
    let before = Color32::from_rgb(231, 17, 19);
    let after = Color32::from_rgb(13, 227, 23);
    let mut label = eui::Label::new("AAAA");
    label.style_mut().text_color = before;
    label.style_mut().min_size = Some(Vec2::new(120., 28.));
    let label_id = label.id();
    let retainer = eui::RetainerPanel::new(Box::new(label));
    let wake = eui::Button::new("visible sibling");
    let wake_id = wake.id();
    let mut host = SideBarHost::new();
    host.add_page("main", "Main", Box::new(wake));
    host.add_page("retained", "Retained", Box::new(retainer));
    let retained = host.take_page("retained").unwrap();
    assert!(host.merge_page_into("main", retained, SideBarViewPlacement::Bottom));
    let host_id = host.id();
    let mut scene = UiScene::new(host);
    let size = Vec2::new(320., 500.);
    let original = scene.update(size, UiInput::default());
    assert!(
        original
            .mesh
            .glyphs
            .iter()
            .any(|glyph| glyph.color == before)
    );
    let bounds = scene.with_widget(label_id, Widget::bounds).unwrap();
    scene.with_widget_mut_preserving_structure(host_id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_view_expanded("main", "retained", false)
        );
    });
    scene.update(size, UiInput::default());
    scene.with_widget_mut_preserving_structure(label_id, |widget| {
        let label = widget.as_any_mut().downcast_mut::<eui::Label>().unwrap();
        label.set_text("BBBB");
        label.style_mut().text_color = after;
    });
    for enabled in [false, true, false, true] {
        scene.with_widget_mut_preserving_structure(wake_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(enabled);
        });
        let hidden = scene.update(size, UiInput::default());
        assert_eq!(hidden.timings.layout_passes, 0);
        assert!(!hidden.animations_active);
        assert!(!hidden.mesh.glyphs.iter().any(|glyph| glyph.color == after));
    }
    scene.with_widget_mut_preserving_structure(host_id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_view_expanded("main", "retained", true)
        );
    });
    let shown = scene.update(size, UiInput::default());
    assert!(shown.mesh.glyphs.iter().any(|glyph| glyph.color == after));
    assert!(!shown.mesh.glyphs.iter().any(|glyph| glyph.color == before));
    assert_eq!(scene.with_widget(label_id, Widget::bounds), Some(bounds));
}
impl Widget for AnimatedCapture {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(100., 48.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {}
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            match pointer.kind {
                PointerEventKind::Down => {
                    ctx.capture_pointer();
                    ctx.request_focus();
                }
                PointerEventKind::Cancel => {
                    self.cancelled.set(self.cancelled.get() + 1);
                    ctx.release_pointer();
                }
                _ => {}
            }
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if false {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            needs_frame: true,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
}

#[test]
fn collapsed_view_suspends_frames_overlay_and_capture_but_retains_content_identity() {
    let cancelled = Rc::new(Cell::new(0));
    let capture_id = WidgetId::new_v4();
    let mut content = VBox::new();
    content.push(AnimatedCapture {
        id: capture_id,
        bounds: zero_rect(),
        cancelled: cancelled.clone(),
    });
    let mut input = TextInput::new();
    input.set_text("retained unsaved input");
    let input_id = input.id();
    content.push(input);
    let mut select = Select::new(vec!["one".into(), "two".into()]);
    select.set_open(true);
    let select_id = select.id();
    content.push(select);
    let mut host = SideBarHost::new();
    host.add_page("main", "Main", Box::new(eui::Label::new("main")));
    host.add_page("animated", "Animated", Box::new(content));
    let animated = host.take_page("animated").unwrap();
    assert!(host.merge_page_into("main", animated, SideBarViewPlacement::Bottom));
    let host_id = host.id();
    let mut scene = UiScene::new(host);
    let size = Vec2::new(360., 600.);
    assert!(scene.update(size, UiInput::default()).animations_active);
    assert!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .any(|entry| entry.owner == select_id)
    );
    let position = scene
        .with_widget(capture_id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    scene.with_widget_mut_preserving_structure(select_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Select>()
            .unwrap()
            .set_open(false);
    });
    scene.update(size, UiInput::default());
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(capture_id));
    assert_eq!(cancelled.get(), 0);
    scene.with_widget_mut_preserving_structure(host_id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_view_expanded("main", "animated", false)
        );
    });
    let frame = scene.update(size, UiInput::default());
    assert!(!frame.animations_active);
    assert_eq!(cancelled.get(), 1, "retire the old captured gesture once");
    assert!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .all(|entry| entry.owner != select_id)
    );
    assert_eq!(scene.focused_widget(), None);
    assert!(scene.with_widget(capture_id, |_| ()).is_some());
    assert_eq!(
        scene.with_widget(input_id, |w| w
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("retained unsaved input".into())
    );
    for _ in 0..8 {
        scene.with_widget_mut_preserving_structure(host_id, |_| {});
        let frame = scene.update(size, UiInput::default());
        assert!(!frame.animations_active);
        assert_eq!(frame.timings.layout_passes, 0);
    }
    scene.with_widget_mut_preserving_structure(host_id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_view_expanded("main", "animated", true)
        );
    });
    assert!(scene.update(size, UiInput::default()).animations_active);
    assert!(
        scene
            .with_widget(capture_id, |w| w.bounds().height() > 0.)
            .unwrap()
    );
    assert_eq!(cancelled.get(), 1);
    // Opening a popup normally retires a different child's pointer capture.
    // Exercise popup collapse separately, with the same retained View owners.
    scene.with_widget_mut_preserving_structure(select_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Select>()
            .unwrap()
            .set_open(true);
    });
    scene.update(size, UiInput::default());
    assert!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .any(|entry| entry.owner == select_id)
    );
    scene.with_widget_mut_preserving_structure(host_id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_view_expanded("main", "animated", false)
        );
    });
    assert!(!scene.update(size, UiInput::default()).animations_active);
    assert!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .all(|entry| entry.owner != select_id)
    );
    assert!(scene.with_widget(select_id, |_| ()).is_some());
}

#[test]
fn unchanged_view_expansion_does_not_invalidate_the_parent_tabs() {
    let mut host = SideBarHost::new();
    host.add_page("main", "Main", Box::new(eui::Label::new("main")));
    host.add_page("other", "Other", Box::new(eui::Label::new("other")));
    let other = host.take_page("other").unwrap();
    assert!(host.merge_page_into("main", other, SideBarViewPlacement::Bottom));
    let id = host.id();
    let mut scene = UiScene::new(host);
    let size = Vec2::new(320., 400.);
    scene.update(size, UiInput::default());
    for _ in 0..8 {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            assert!(!host.set_view_expanded("main", "other", true));
            assert!(!host.set_view_expanded("main", "missing", false));
        });
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(frame.timings.base_mesh_reused);
    }
}

fn paint_only_body_scroll(wrapper: impl FnOnce(WidgetRef) -> WidgetRef) {
    let mut tall = SizeBox::new();
    tall.set_height(Some(2000.));
    let scroll = ScrollView::with_content(Box::new(tall));
    let scroll_id = scroll.id();
    let root = wrapper(Box::new(scroll));
    let root_id = root.id();
    let mut scene = UiScene::from_boxed(root);
    let size = Vec2::new(320., 240.);
    scene.update(size, UiInput::default());
    for offset in [50., 150., 300., 0.] {
        scene.with_widget_mut_preserving_structure(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0., offset));
        });
        assert_eq!(
            scene.with_widget(root_id, Widget::invalidation),
            Some(WidgetInvalidation::Clean)
        );
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.animations_active);
    }
}

#[test]
fn hidden_side_bar_and_floating_panel_suspend_content_frames_and_resume_on_show() {
    for floating in [false, true] {
        let child = AnimatedCapture {
            id: WidgetId::new_v4(),
            bounds: zero_rect(),
            cancelled: Rc::new(Cell::new(0)),
        };
        let child_id = child.id();
        let root: WidgetRef = if floating {
            Box::new(crate::FloatingToolPanel::new(Box::new(child)))
        } else {
            let mut host = SideBarHost::new();
            host.add_page("animated", "Animated", Box::new(child));
            Box::new(host)
        };
        let root_id = root.id();
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(320., 240.);
        assert!(scene.update(size, UiInput::default()).animations_active);
        let visibility = |widget: &mut dyn Widget, visible: bool| {
            if floating {
                widget
                    .as_any_mut()
                    .downcast_mut::<crate::FloatingToolPanel>()
                    .unwrap()
                    .set_visible(visible);
            } else {
                widget
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .unwrap()
                    .set_visible(visible);
            }
        };
        scene.with_widget_mut_preserving_structure(root_id, |widget| visibility(widget, false));
        assert!(!scene.update(size, UiInput::default()).animations_active);
        assert!(scene.with_widget(child_id, |_| ()).is_some());
        for _ in 0..8 {
            scene.with_widget_mut_preserving_structure(root_id, |_| {});
            let frame = scene.update(size, UiInput::default());
            assert!(!frame.animations_active);
            assert_eq!(frame.timings.layout_passes, 0);
        }
        scene.with_widget_mut_preserving_structure(root_id, |widget| visibility(widget, true));
        assert!(scene.update(size, UiInput::default()).animations_active);
        assert!(
            scene
                .with_widget(child_id, |widget| widget.bounds().height() > 0.)
                .unwrap()
        );
    }
}

#[test]
fn tool_wrappers_keep_body_scroll_paint_only_and_geometry_changes_still_layout() {
    paint_only_body_scroll(|body| Box::new(crate::EditToolbar::new(body)));
    paint_only_body_scroll(|body| Box::new(crate::FloatingToolPanel::new(body)));
    let mut panel = crate::FloatingToolPanel::new(Box::new(eui::Label::new("tools")));
    panel.layout(Vec2::ZERO, Vec2::new(300., 200.));
    panel.mark_clean();
    panel.set_enabled(false);
    assert_eq!(panel.invalidation(), WidgetInvalidation::Paint);
    panel.mark_clean();
    panel.set_direction(crate::FloatingToolDirection::Vertical);
    assert_eq!(panel.invalidation(), WidgetInvalidation::Layout);
    let mut toolbar = crate::EditToolbar::new(Box::new(eui::Label::new("tools")));
    toolbar.mark_clean();
    assert!(!toolbar.set_width(640.));
    assert_eq!(toolbar.invalidation(), WidgetInvalidation::Clean);
    assert!(toolbar.set_width(320.));
    assert_eq!(toolbar.invalidation(), WidgetInvalidation::Layout);
}
