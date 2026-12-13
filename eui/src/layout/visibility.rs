//! 结构性可见性包装器；子节点保留身份和精确 Slot。
use crate::widgets::widget::WidgetSurface;
use super::{LayoutSupport, MeasureInput};
use crate::{
    LayoutConstraints, Renderer, Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetVisibility,
};
use math::{Rect, Vec2};
use uuid::Uuid;

/// 保留单个子控件身份和 Slot 的可见性包装器。
/// 隐藏仍参与必要测量，折叠退出布局；二者都不把不可见绘制当作已更新缓存。
pub struct Visibility {
    id: WidgetId,
    child: Option<WidgetRef>,
    state: WidgetVisibility,
    bounds: Rect,
    dirty: bool,
}
impl Visibility {
    /// 创建具有指定可见状态的空包装器，身份独立于可选正文。
    pub fn new(state: WidgetVisibility) -> Self {
        Self {
            id: Uuid::new_v4(),
            child: None,
            state,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }
    /// 替换唯一正文并使包装器失效，后续按当前可见状态测量和绘制。
    pub fn set_child(&mut self, child: WidgetRef) {
        self.child = Some(child);
        self.dirty = true;
    }
    /// 更新结构性可见状态；只在变化时标脏，子节点身份和内部状态继续保留。
    pub fn set_visibility(&mut self, state: WidgetVisibility) {
        if self.state != state {
            self.state = state;
            self.dirty = true;
        }
    }
    // 隐藏内容仍预留当前测量尺寸；布局变化依然有效，
    // 但绘制与动画不请求可见帧。
    fn hidden_content_needs_layout(&self) -> bool {
        fn needs_layout(widget: &dyn Widget) -> bool {
            if widget.invalidation().needs_layout() {
                return true;
            }
            let mut changed = false;
            widget.visit_children(&mut |child| changed |= needs_layout(child));
            changed
        }
        self.child
            .as_ref()
            .is_some_and(|child| needs_layout(child.as_ref()))
    }
}
impl Widget for Visibility {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if !self.state.participates_in_layout() {
            return Vec2::ZERO;
        }
        self.child
            .as_ref()
            .filter(|c| c.visibility().participates_in_layout())
            .map(|c| c.measure(constraints))
            .unwrap_or(Vec2::ZERO)
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::loose(max_size));
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.state.is_visible()
            && let Some(child) = self
                .child
                .as_ref()
                .filter(|child| child.visibility().is_visible())
        {
            renderer.render_widget(child.as_ref());
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty
            || (self.state == WidgetVisibility::Hidden && self.hidden_content_needs_layout())
        {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        if let Some(child) = &mut self.child {
            child.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.state.is_visible()
            && let Some(child) = &self.child
        {
            visitor(child.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.state.is_visible()
            && let Some(child) = &mut self.child
        {
            visitor(child.as_mut());
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            visibility: self.state,
            layout_support: LayoutSupport::Slot,
            hit_test_behavior: crate::HitTestBehavior::ChildrenOnly,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Visibility {
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.child.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index != 0 || !self.state.is_visible() {
            return None;
        }
        self.child.as_deref()
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index != 0 || !self.state.is_visible() {
            return None;
        }
        self.child
            .as_mut()
            .map(|child| child.as_mut() as &mut dyn Widget)
    }
}

impl crate::widgets::widget::WidgetSurface for Visibility {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() || !self.state.participates_in_layout() {
            return Vec2::ZERO;
        }
        self.child
            .as_ref()
            .filter(|c| c.visibility().participates_in_layout())
            .map(|c| c.measure_with(input))
            .unwrap_or(Vec2::ZERO)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        if self.state.participates_in_layout()
            && let Some(child) = self
                .child
                .as_mut()
                .filter(|c| c.visibility().participates_in_layout())
        {
            child.arrange_in_slot(rect);
        }
        self.dirty = false;
    }
    fn surface_paint_bounds(&self, font_scale: f32) -> Option<Rect> {
        if self.state.is_visible()
            && let Some(child) = self
                .child
                .as_ref()
                .filter(|child| child.visibility().is_visible())
        {
            return child.surface_paint_bounds(font_scale);
        }
        Some(self.bounds)
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = &self.child {
            visitor(child.as_ref());
        }
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = &mut self.child {
            visitor(child.as_mut());
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{BoundedSemanticsWidget, WidgetSurface};
    use super::*;

    #[test]
    fn bounded_single_slot_keeps_identity_without_exposing_hidden_child() {
        let mut wrapper = Visibility::new(WidgetVisibility::Visible);
        assert_eq!(wrapper.bounded_semantics_child_count(), Some(0));
        assert!(wrapper.bounded_semantics_child(0).is_none());
        let child = crate::InputNumber::new();
        let id = child.id();
        wrapper.set_child(Box::new(child));
        for state in [
            WidgetVisibility::Visible,
            WidgetVisibility::Hidden,
            WidgetVisibility::Collapsed,
            WidgetVisibility::Visible,
        ] {
            wrapper.set_visibility(state);
            assert_eq!(wrapper.bounded_semantics_child_count(), Some(1));
            assert_eq!(
                wrapper.bounded_semantics_child(0).map(Widget::id),
                state.is_visible().then_some(id)
            );
            assert_eq!(
                wrapper.bounded_semantics_child_mut(0).map(|w| w.id()),
                state.is_visible().then_some(id)
            );
            assert!(wrapper.bounded_semantics_child(1).is_none());
            assert!(wrapper.bounded_semantics_child_mut(usize::MAX).is_none());
            let mut retained = None;
            wrapper.visit_all_children(&mut |w| retained = Some(w.id()));
            assert_eq!(retained, Some(id));
        }
    }

    #[test]
    #[cfg(feature = "retainer")]
    fn hidden_retainer_updates_survive_unpainted_frames_and_show_fresh_mesh() {
        let before = math::Color32::from_rgb(231, 17, 19);
        let after = math::Color32::from_rgb(13, 227, 23);
        for state in [WidgetVisibility::Hidden, WidgetVisibility::Collapsed] {
            let mut label = crate::Label::new("AAAA");
            label.style_mut().text_color = before;
            label.style_mut().min_size = Some(Vec2::new(120., 28.));
            let label_id = label.id();
            // 中间容器自身保持 Clean，隐藏时也不能丢掉后代的尺寸和绘制失效。
            let content = crate::SizeBox::new().with_child(label);
            let retainer = crate::RetainerPanel::new(Box::new(content));
            let mut wrapper = Visibility::new(WidgetVisibility::Visible);
            wrapper.set_child(Box::new(retainer));
            let wrapper_id = wrapper.id();
            let wake = crate::Button::new("visible sibling");
            let wake_id = wake.id();
            let mut rows = crate::VBox::new();
            rows.push(wrapper);
            rows.push(wake);
            let mut scene = crate::UiScene::new(rows);
            let size = Vec2::new(240., 160.);
            let original = scene.update(size, crate::UiInput::default());
            assert!(
                original
                    .mesh
                    .glyphs
                    .iter()
                    .any(|glyph| glyph.color == before)
            );
            let bounds = scene.with_widget(label_id, Widget::bounds).unwrap();
            scene.with_widget_mut_preserving_structure(wrapper_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Visibility>()
                    .unwrap()
                    .set_visibility(state);
            });
            scene.update(size, crate::UiInput::default());
            scene.with_widget_mut_preserving_structure(label_id, |widget| {
                let label = widget.as_any_mut().downcast_mut::<crate::Label>().unwrap();
                label.set_text("BBBB");
                label.style_mut().text_color = after;
            });
            // 其他可见工作可能在未绘制隐藏缓存的情况下清理保留树；
            // 此时不能把旧缓存像素标为已确认。
            scene.with_widget_mut_preserving_structure(wake_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<crate::Button>()
                    .unwrap()
                    .set_enabled(false);
            });
            scene.update(size, crate::UiInput::default());
            for enabled in [true, false, true, false] {
                scene.with_widget_mut_preserving_structure(wake_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::Button>()
                        .unwrap()
                        .set_enabled(enabled);
                });
                let hidden = scene.update(size, crate::UiInput::default());
                assert_eq!(hidden.timings.layout_passes, 0);
                assert!(!hidden.animations_active);
                assert!(!hidden.mesh.glyphs.iter().any(|glyph| glyph.color == after));
            }
            scene.with_widget_mut_preserving_structure(wrapper_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Visibility>()
                    .unwrap()
                    .set_visibility(WidgetVisibility::Visible);
            });
            let shown = scene.update(size, crate::UiInput::default());
            assert!(
                shown.mesh.glyphs.iter().any(|glyph| glyph.color == after),
                "{state:?} must regenerate the changed label, not replay old mesh"
            );
            assert!(!shown.mesh.glyphs.iter().any(|glyph| glyph.color == before));
            assert_eq!(scene.with_widget(label_id, Widget::bounds), Some(bounds));
            assert_eq!(
                scene.with_widget(label_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::Label>()
                        .unwrap()
                        .text()
                        .to_owned()
                }),
                Some("BBBB".into())
            );
        }
    }

    #[test]
    #[cfg(feature = "retainer")]
    fn invisible_content_suspends_animation_but_preserves_identity_and_resumes_on_show() {
        for state in [WidgetVisibility::Hidden, WidgetVisibility::Collapsed] {
            let mut input = crate::TextInput::new();
            input.set_text("unconfirmed text");
            let input_id = input.id();
            let mut animation = crate::RetainerPanel::new(Box::new(input));
            animation.set_update_mode(crate::RetainerUpdateMode::Always);
            let mut wrapper = Visibility::new(WidgetVisibility::Visible);
            wrapper.set_child(Box::new(animation));
            let wrapper_id = wrapper.id();
            let mut scene = crate::UiScene::new(wrapper);
            let size = Vec2::new(200., 80.);
            assert!(
                scene
                    .update(size, crate::UiInput::default())
                    .animations_active
            );
            scene.with_widget_mut_preserving_structure(wrapper_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Visibility>()
                    .unwrap()
                    .set_visibility(state);
            });
            assert!(
                !scene
                    .update(size, crate::UiInput::default())
                    .animations_active
            );
            scene.request_focus(input_id);
            scene.update(size, crate::UiInput::default());
            assert_eq!(scene.focused_widget(), None);
            for _ in 0..8 {
                scene.with_widget_mut_preserving_structure(wrapper_id, |_| {});
                let frame = scene.update(size, crate::UiInput::default());
                assert!(
                    !frame.animations_active,
                    "{state:?} must not keep frames alive"
                );
                assert_eq!(frame.timings.layout_passes, 0);
            }
            assert_eq!(
                scene.with_widget(input_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<crate::TextInput>()
                        .unwrap()
                        .text()
                        .to_owned()
                }),
                Some("unconfirmed text".into())
            );
            scene.with_widget_mut_preserving_structure(wrapper_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Visibility>()
                    .unwrap()
                    .set_visibility(WidgetVisibility::Visible);
            });
            let shown = scene.update(size, crate::UiInput::default());
            assert!(shown.animations_active);
            assert_eq!(shown.timings.layout_passes, 1);
            assert!(
                scene
                    .with_widget(input_id, |widget| widget.bounds().width() > 0.)
                    .unwrap()
            );
        }
    }

    #[test]
    fn visible_child_scroll_is_paint_only_and_hidden_size_changes_still_reflow() {
        let mut tall = crate::SizeBox::new();
        tall.set_height(Some(1000.));
        let scroll = crate::widgets::ScrollView::with_content(Box::new(tall));
        let scroll_id = scroll.id();
        let mut wrapper = Visibility::new(WidgetVisibility::Visible);
        wrapper.set_child(Box::new(scroll));
        let wrapper_id = wrapper.id();
        let mut scene = crate::UiScene::new(wrapper);
        let size = Vec2::new(240., 120.);
        scene.update(size, crate::UiInput::default());
        scene.with_widget_mut_preserving_structure(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<crate::widgets::ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0., 100.));
        });
        assert_eq!(
            scene.with_widget(wrapper_id, Widget::invalidation),
            Some(WidgetInvalidation::Clean)
        );
        assert_eq!(
            scene
                .update(size, crate::UiInput::default())
                .timings
                .layout_passes,
            0
        );

        let label = crate::Label::new("before");
        let label_id = label.id();
        let mut rows = crate::VBox::new();
        rows.push(label);
        scene.with_widget_mut(wrapper_id, |widget| {
            let wrapper = widget.as_any_mut().downcast_mut::<Visibility>().unwrap();
            wrapper.set_child(Box::new(rows));
            wrapper.set_visibility(WidgetVisibility::Hidden);
        });
        scene.update(size, crate::UiInput::default());
        scene.with_widget_mut_preserving_structure(label_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<crate::Label>()
                .unwrap()
                .set_text("changed while hidden");
        });
        assert_eq!(
            scene.with_widget(wrapper_id, Widget::invalidation),
            Some(WidgetInvalidation::Layout)
        );
        assert_eq!(
            scene
                .update(size, crate::UiInput::default())
                .timings
                .layout_passes,
            1
        );
        assert_eq!(
            scene
                .update(size, crate::UiInput::default())
                .timings
                .layout_passes,
            0
        );
    }
    #[test]
    fn hidden_ancestor_suppresses_semantics_and_focus_but_keeps_lookup() {
        let child = crate::Button::new("Action");
        let id = child.id();
        let mut wrapper = Visibility::new(WidgetVisibility::Hidden);
        wrapper.set_child(Box::new(child));
        let mut scene = crate::UiScene::new(wrapper);
        scene.set_root_slot_layout(true);
        scene.update(Vec2::new(200.0, 80.0), crate::UiInput::default());
        assert!(scene.with_widget(id, |_| ()).is_some());
        assert!(scene.semantics_tree().is_none());
        scene.request_focus(id);
        scene.update(Vec2::new(200.0, 80.0), crate::UiInput::default());
        assert_eq!(scene.focused_widget(), None);
    }

    #[test]
    fn hidden_retains_child_identity_and_slot_while_collapsed_measures_zero() {
        let child = crate::Button::new("Action");
        let id = child.id();
        let mut wrapper = Visibility::new(WidgetVisibility::Hidden);
        wrapper.set_child(Box::new(child));
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(130.0, 60.0));
        wrapper.arrange_in_slot(rect);
        wrapper.visit_all_children(&mut |child| {
            assert_eq!(child.id(), id);
            assert_eq!(child.bounds(), rect);
        });
        assert_eq!(wrapper.bounds(), rect);
        assert!(
            wrapper
                .measure(LayoutConstraints::loose(Vec2::splat(200.0)))
                .x
                > 0.0
        );
        wrapper.set_visibility(WidgetVisibility::Collapsed);
        assert_eq!(
            wrapper.measure(LayoutConstraints::loose(Vec2::splat(200.0))),
            Vec2::ZERO
        );
        let mut count = 0;
        wrapper.visit_all_children(&mut |child| {
            assert_eq!(child.id(), id);
            count += 1;
        });
        assert_eq!(count, 1);
    }
}
