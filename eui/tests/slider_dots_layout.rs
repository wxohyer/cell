//! Exercise the checked-in Showcase examples through the declarative factory and
//! inspect the actual shader geometry, rather than reproducing Slider stop logic.
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::{Rect, Vec2};
use std::collections::BTreeMap;

const SHOWCASE: &str = include_str!("../../examples/eui/ui_showcase/ui/showcase.eui.xml");

fn showcase_slider(name: &str) -> (DeclarativeUi, WidgetId) {
    let marker = format!("id=\"{name}\"");
    let position = SHOWCASE.find(&marker).expect("Showcase example must exist");
    let start = SHOWCASE[..position].rfind("<Slider ").unwrap();
    let end = position + SHOWCASE[position..].find("/>").unwrap() + 2;
    let ui = DeclarativeUi::new_with_theme(
        &SHOWCASE[start..end],
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id(name).unwrap();
    (ui, id)
}

fn rendered_dots(ui: &mut DeclarativeUi, id: WidgetId, size: Vec2) -> Vec<Vec2> {
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, size));
    });
    ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            let slider = widget.as_any().downcast_ref::<Slider>().unwrap();
            let radius = slider.style().dot_size * 0.5;
            let mut font = FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            slider.render(&mut renderer);
            let mesh = renderer.into_mesh();
            // Analytic filled circle quads carry their physical half extents and
            // radius in the shader payload. Each quad contributes four vertices.
            mesh.vertices
                .chunks_exact(4)
                .filter_map(|quad| {
                    let vertex = &quad[0];
                    (vertex.mode == -1.0
                        && (vertex.data[0] - radius).abs() < 0.001
                        && (vertex.data[1] - radius).abs() < 0.001
                        && (vertex.data[2] - radius).abs() < 0.001)
                        .then(|| vertex.pos - vertex.uv)
                })
                .collect()
        })
        .unwrap()
}

#[test]
fn showcase_temperature_has_only_four_explicit_mark_dots() {
    let (mut ui, id) = showcase_slider("slider-demo-marks");
    for size in [Vec2::new(420.0, 62.0), Vec2::new(120.0, 62.0)] {
        let dots = rendered_dots(&mut ui, id, size);
        assert_eq!(
            dots.len(),
            4,
            "temperature marks at size {size:?}: {dots:?}"
        );
        let span = dots[3].x - dots[0].x;
        for (dot, fraction) in dots.iter().zip([0.0, 0.26, 0.37, 1.0]) {
            assert!((dot.x - dots[0].x - fraction * span).abs() < 0.001);
        }
    }
}

#[test]
fn showcase_sparse_step_dots_are_visible_without_marks() {
    let (mut ui, id) = showcase_slider("slider-demo-dots");
    let dots = rendered_dots(&mut ui, id, Vec2::new(420.0, 40.0));
    assert_eq!(dots.len(), 11);
    assert!(dots.windows(2).all(|pair| pair[1].x - pair[0].x > 8.0));
}

#[test]
fn temperature_marks_keep_unit_keyboard_steps() {
    let (mut ui, id) = showcase_slider("slider-demo-marks");
    let size = Vec2::new(420.0, 62.0);
    ui.runtime_mut().update(size);
    ui.runtime_mut().focus_widget(id);
    let mut input = UiInputCollector::default();
    for expected in [27.0, 28.0] {
        input.key_input(UiInputKey::ArrowRight, true, false);
        input.key_input(UiInputKey::ArrowRight, false, false);
        ui.runtime_mut()
            .update_with_input(size, &input.next_frame_with_delta(None, 0.0));
        assert_eq!(
            ui.runtime().scene().with_widget(id, |w| {
                w.as_any().downcast_ref::<Slider>().unwrap().value()
            }),
            Some(expected)
        );
    }
}
