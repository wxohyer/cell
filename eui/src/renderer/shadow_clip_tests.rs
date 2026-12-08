use super::*;
use crate::{Widget, WidgetId, widgets::ScrollView};
use std::{cell::Cell, rc::Rc};

struct ShadowProbe {
    id: WidgetId,
    bounds: Rect,
    rounded: bool,
    outside: bool,
    observed_clip: Rc<Cell<Option<Rect>>>,
}
impl Widget for ShadowProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(100., 300.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn render(&self, renderer: &mut Renderer) {
        let origin = self.bounds.min;
        let local_clip = Rect::from_min_max(origin, origin + Vec2::splat(40.));
        renderer.push_clip(local_clip);
        self.observed_clip.set(renderer.clip_rect());
        let p = origin
            + if self.outside {
                Vec2::splat(60.)
            } else {
                Vec2::new(28., 16.)
            };
        let shadow = Some(Shadow {
            offset: Vec2::new(2., 1.),
            spread: 2.,
            blur: 4.,
            color: Color32::from_rgba_unmultiplied(20, 80, 140, 192),
        });
        if self.rounded {
            renderer.draw_rounded_rect_with_shadow(
                Rect::from_min_max(p, p + Vec2::splat(20.)),
                math::CornerRadii {
                    top_left: 1.,
                    top_right: 2.,
                    bottom_right: 3.,
                    bottom_left: 4.,
                },
                None,
                None,
                shadow,
            );
        } else {
            renderer.draw_polygon_with_shadow(
                &[p, p + Vec2::new(20., 0.), p + Vec2::new(10., 20.)],
                None,
                None,
                shadow,
            );
        }
        renderer.pop_clip();
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if false {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
}

#[test]
fn polygon_and_mixed_corner_shadows_preserve_nested_ancestor_clip_in_a_real_scroll_view() {
    let mut font = crate::FontAtlas::default();
    let mut correct = true;
    for rounded in [false, true] {
        for outside in [false, true] {
            for offset in [0., 10.] {
                let observed_clip = Rc::new(Cell::new(None));
                let content = ShadowProbe {
                    id: WidgetId::new_v4(),
                    bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                    rounded,
                    outside,
                    observed_clip: observed_clip.clone(),
                };
                let mut scroll = ScrollView::with_content(Box::new(content));
                scroll.set_padding(Vec2::ZERO);
                scroll.set_allow_horizontal_scroll(false);
                scroll.style_mut().background = None;
                scroll.style_mut().border_color = None;
                scroll.style_mut().shadow = None;
                scroll.layout(Vec2::new(20., 30.), Vec2::splat(100.));
                scroll.set_scroll_offset(Vec2::new(0., offset));
                let mut renderer = Renderer::new(&mut font, None);
                renderer.render_widget(&scroll);
                assert_eq!(renderer.clip_rect(), None);
                let mesh = renderer.into_mesh();
                let source_clip = observed_clip
                    .get()
                    .expect("content sees the nested current clip");
                let delta = Vec2::new(0., -scroll.scroll_offset().y);
                let expected = Rect::from_min_max(source_clip.min + delta, source_clip.max + delta);
                let passed = if outside {
                    mesh.is_empty()
                } else {
                    !mesh.is_empty()
                        && mesh
                            .vertices
                            .iter()
                            .all(|v| (v.clip_min, v.clip_max) == (expected.min, expected.max))
                };
                eprintln!(
                    "shadow-scroll rounded={rounded} outside={outside} offset={offset} vertices={} indices={} expected_clip={expected:?} passed={passed}",
                    mesh.vertices.len(),
                    mesh.indices.len()
                );
                correct &= passed;
            }
        }
    }
    assert!(
        correct,
        "polygon/mixed-corner shadows must keep current nested ancestor clipping, including after scroll translation"
    );
}
