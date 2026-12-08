use super::*;
use crate::{LayoutParticipation, UiInput, UiScene, widgets::ScrollView};
use std::{cell::Cell, rc::Rc};

struct Row {
    id: WidgetId,
    bounds: Rect,
    paints: Rc<Cell<usize>>,
    overlay: bool,
}
impl Widget for Row {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(200., 20.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        self.paints.set(self.paints.get() + 1);
        renderer.draw_rect(
            self.bounds,
            Some(math::Color32::from_rgb(255, 255, 255)),
            None,
        );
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_participation: {

        if self.overlay {
            LayoutParticipation::Overlay
        } else {
            LayoutParticipation::Flow
        }
    
},
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
}

#[test]
fn clipped_rows_scroll_in_source_space_without_retiring_widgets_or_full_export() {
    let mut rows = VBox::new();
    rows.set_viewport_culling(true);
    rows.set_padding(Vec2::ZERO);
    rows.set_spacing(0.);
    let mut probes = Vec::new();
    for _ in 0..400 {
        let paints = Rc::new(Cell::new(0));
        let id = uuid::Uuid::new_v4();
        rows.push(Row {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            paints: paints.clone(),
            overlay: false,
        });
        probes.push((id, paints));
    }
    let mut scroll = ScrollView::with_content(Box::new(rows));
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    let size = Vec2::new(240., 120.);
    scene.update(size, UiInput::default());
    let original = scene.with_widget(probes[200].0, Widget::bounds).unwrap();
    assert!(probes[0].1.get() > 0);
    assert!(
        probes[7].1.get() > 0,
        "near-edge rows retain room for focus/shadow paint"
    );
    assert_eq!(probes[50].1.get(), 0);
    assert!(probes.iter().filter(|(_, n)| n.get() > 0).count() <= 10);

    for (_, n) in &probes {
        n.set(0);
    }
    scene.with_widget_mut_preserving_structure(scroll_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap()
            .set_scroll_offset(Vec2::new(0., 1000.));
    });
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert_eq!(probes[0].1.get(), 0, "the old viewport must stop painting");
    assert!(
        probes[50].1.get() > 0,
        "inverse-shifted clip must expose scrolled rows"
    );
    assert!(probes.iter().filter(|(_, n)| n.get() > 0).count() <= 12);
    assert_eq!(
        scene.with_widget(probes[200].0, Widget::bounds),
        Some(original)
    );
    assert!(
        probes
            .iter()
            .all(|(id, _)| scene.with_widget(*id, |_| ()).is_some())
    );

    for (_, n) in &probes {
        n.set(0);
    }
    let _snapshot = scene.mesh_snapshot(size);
    assert!(
        probes.iter().all(|(_, n)| n.get() > 0),
        "DCC capture retains every painted Widget"
    );
}

#[test]
fn nested_translated_clips_cull_in_the_innermost_source_space() {
    let mut rows = VBox::new();
    rows.set_viewport_culling(true);
    rows.set_padding(Vec2::ZERO);
    rows.set_spacing(0.);
    let mut paints = Vec::new();
    for _ in 0..40 {
        let count = Rc::new(Cell::new(0));
        rows.push(Row {
            id: uuid::Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            paints: count.clone(),
            overlay: false,
        });
        paints.push(count);
    }
    rows.layout(Vec2::ZERO, Vec2::new(240., 2000.));
    let mut font = crate::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.render_translated_clipped(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 100.)),
        Vec2::new(0., -200.),
        |renderer| {
            renderer.render_translated_clipped(
                Rect::from_min_max(Vec2::new(0., 200.), Vec2::new(240., 300.)),
                Vec2::new(0., -400.),
                |renderer| rows.render(renderer),
            )
        },
    );
    assert_eq!(paints[0].get(), 0);
    assert_eq!(paints[15].get(), 0);
    assert!(paints[30].get() > 0);
    assert!(paints.iter().filter(|n| n.get() > 0).count() < 12);
}

#[test]
fn viewport_policy_keeps_unclipped_and_overlay_paint_and_defaults_to_full_paint() {
    let mut rows = VBox::new();
    rows.set_padding(Vec2::ZERO);
    rows.set_spacing(0.);
    let paints = Rc::new(Cell::new(0));
    for _ in 0..40 {
        rows.push(Row {
            id: uuid::Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            paints: paints.clone(),
            overlay: false,
        });
    }
    let overlay = Rc::new(Cell::new(0));
    rows.push(Row {
        id: uuid::Uuid::new_v4(),
        bounds: Rect::from_min_max(Vec2::splat(5000.), Vec2::splat(5020.)),
        paints: overlay.clone(),
        overlay: true,
    });
    rows.layout(Vec2::ZERO, Vec2::new(240., 2000.));
    let mut font = crate::FontAtlas::default();
    {
        let mut renderer = Renderer::new(&mut font, None);
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 100.)));
        rows.render(&mut renderer);
    }
    assert_eq!(
        paints.get(),
        40,
        "ordinary VBox overflow behavior is unchanged"
    );
    paints.set(0);
    rows.set_viewport_culling(true);
    {
        let mut renderer = Renderer::new(&mut font, None);
        rows.render(&mut renderer);
    }
    assert_eq!(paints.get(), 40, "no clip means all rows are eligible");
    paints.set(0);
    overlay.set(0);
    {
        let mut renderer = Renderer::new(&mut font, None);
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 100.)));
        rows.render(&mut renderer);
    }
    assert!(paints.get() < 10);
    assert_eq!(overlay.get(), 1, "overlay children are not flow-row culled");
}
