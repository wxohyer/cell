use super::*;
use crate::blueprint_paint::WireFusion;
use crate::blueprint_surface::BlueprintViews;
use blueprint_editor::{BlueprintEditor, NodeTemplate, PinDirection, PinType};
use eui::UiScene;
use math::Vec2;
use std::sync::Arc;

#[test]
fn pin_effect_defaults_preserve_fusion_and_expose_repulsion_controls() {
    let tuning = PinEffectsTuning::DEFAULT;
    let shape = WireFusion::at_with_config(12.0, 1.0, tuning.fusion);
    assert_eq!(shape.cursor_radius, 5.5);
    assert!((shape.target_radius - 6.27).abs() < 0.0001);
    assert!((shape.softness - 12.8).abs() < 0.0001);
    assert_eq!(shape.strength, 1. - 12. / 18.5);
    assert!(shape.connected);
    let zoomed_out = WireFusion::at_with_config(12.0, 0.25, tuning.fusion);
    assert_eq!(zoomed_out.strength, 0.);
    assert_eq!(zoomed_out.cursor_radius, 1.375);

    let repulsion: Vec<_> = PinEffectParameter::ALL
        .iter()
        .copied()
        .filter(|parameter| parameter.group() == PinEffectGroup::Repulsion)
        .map(|parameter| (parameter.key(), tuning.value(parameter)))
        .collect();
    assert_eq!(
        repulsion,
        [
            ("repulsion_range", 20.0),
            ("repulsion_min_gap", 0.1),
            ("repulsion_brush_size", 38.0),
            ("repulsion_brush_limit", 15.083334),
            ("repulsion_brush_pressure", 67.0),
            ("repulsion_fusion_pressure", 74.0),
            ("repulsion_coefficient", 0.77),
            ("repulsion_iterations", 2.0),
        ]
    );
    assert_eq!(PinEffectParameter::RepulsionRange.range(), (20.0, 80.0));
    let fusion_pressure = PinEffectParameter::RepulsionFusionPressure;
    assert_eq!(fusion_pressure.range(), (0.0, 100.0));
    assert_eq!(fusion_pressure.step(), 1.0);
    assert_eq!(fusion_pressure.label(), "融合时排斥压力比例 (%)");
    let mut adjusted = tuning;
    assert!(adjusted.set(PinEffectParameter::RepulsionIterations, 4.7));
    assert_eq!(adjusted.value(PinEffectParameter::RepulsionIterations), 5.0);
}

#[test]
fn pin_effect_parameters_clamp_finite_values_and_reject_non_finite_values() {
    for &parameter in PinEffectParameter::ALL {
        let mut tuning = PinEffectsTuning::DEFAULT;
        let (min, max) = parameter.range();
        let default = tuning.value(parameter);
        assert!(min.is_finite() && max.is_finite() && min < max);
        assert!((min..=max).contains(&default), "{}", parameter.label());
        assert!(!tuning.set(parameter, default));

        tuning.set(parameter, f32::MAX);
        assert_eq!(tuning.value(parameter), max, "{}", parameter.label());
        assert!(!tuning.set(parameter, f32::MAX));
        assert!(tuning.set(parameter, -f32::MAX));
        assert_eq!(tuning.value(parameter), min, "{}", parameter.label());
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!tuning.set(parameter, invalid), "{}", parameter.label());
            assert_eq!(tuning.value(parameter), min, "{}", parameter.label());
        }

        assert!(tuning.set(parameter, max));
        for &other in PinEffectParameter::ALL {
            if other != parameter {
                assert_eq!(tuning.value(other), PinEffectsTuning::DEFAULT.value(other));
            }
        }
    }
}

#[test]
fn retained_read_only_preview_repaints_and_resets_without_author_actions() {
    let mut graph = BlueprintEditor::new();
    let source_node = graph.add_node(NodeTemplate::String, Vec2::new(40., 100.));
    let target_node = graph.add_node(NodeTemplate::PrintString, Vec2::new(400., 40.));
    let pins = graph.node(target_node).unwrap().pins();
    let input = |data_type| {
        pins.iter()
            .position(|pin| pin.direction == PinDirection::Input && pin.data_type == data_type)
            .unwrap()
    };
    let preview = |data_type, distance: f32| PinEffectsPreview {
        source_node,
        source_pin: 0,
        target_node,
        target_pin: input(data_type),
        offset: Vec2::new(-distance, 0.),
    };
    let graph = Arc::new(graph);

    let views = BlueprintViews::new();
    views.sync(Some(Arc::clone(&graph)), None, String::new());
    views.set_edit_context(None, true, false);
    let mut scene = UiScene::from_boxed(views.canvas_widget());
    let viewport = Vec2::new(900., 600.);
    scene.update(viewport, Default::default());
    // At the sensing boundary the droplets are still separate. The SDF
    // replaces both normal marker passes until the target leaves range.
    let surface = eui::Theme::dark().palette.surface;
    let mut marker_vertices = |distance| {
        views.set_pin_effects_preview(Some(preview(PinType::String, distance)));
        views.invalidate_changed_views(&mut scene);
        scene
            .render(viewport)
            .vertices
            .iter()
            .filter(|v| v.mode == -1. && v.color == surface)
            .count()
    };
    let outside = marker_vertices(19.);
    assert!(!WireFusion::at(18.5, 1.).connected);
    assert_eq!(marker_vertices(18.5), outside - 8);
    assert_eq!(marker_vertices(16.), outside - 8);
    assert_eq!(marker_vertices(19.), outside);
    views.set_pin_effects_preview(None);
    let mut draw = |tuning| {
        views.set_pin_effects_tuning(tuning);
        views.invalidate_changed_views(&mut scene);
        let mesh = scene.render(viewport);
        let fusion = mesh
            .vertices
            .iter()
            .filter(|vertex| {
                vertex.mode < -3.5
                    && !((-17.5..=-9.5).contains(&vertex.mode)
                        && (vertex.mode - vertex.mode.round()).abs() < 1.0e-3)
            })
            .copied()
            .collect::<Vec<_>>();
        (fusion, mesh.post_process.clone())
    };

    let (fusion, repulsion) = draw(PinEffectsTuning::DEFAULT);
    assert!(fusion.is_empty() && repulsion.is_empty());
    views.set_pin_effects_preview(Some(preview(PinType::String, 14.)));
    let (baseline, _) = draw(PinEffectsTuning::DEFAULT);
    assert_eq!(baseline.len(), 4);

    let mut tuning = PinEffectsTuning::DEFAULT;
    let parameter = PinEffectParameter::Softness;
    assert!(tuning.set(parameter, parameter.range().0));
    let (adjusted, _) = draw(tuning);
    assert_eq!(adjusted.len(), 4);
    assert_ne!(adjusted[0].mode, baseline[0].mode);
    assert_eq!(draw(PinEffectsTuning::default()).0, baseline);

    views.set_pin_effects_preview(Some(preview(PinType::Boolean, 16.)));
    let (fusion, baseline) = draw(PinEffectsTuning::DEFAULT);
    assert!(fusion.is_empty());
    assert!(!baseline.is_empty());
    let mut tuning = PinEffectsTuning::DEFAULT;
    assert!(tuning.set(PinEffectParameter::RepulsionCoefficient, 0.11));
    let (_, adjusted) = draw(tuning);
    assert!(!adjusted.is_empty());
    assert_ne!(adjusted, baseline);
    assert_eq!(draw(PinEffectsTuning::default()).1, baseline);

    views.set_pin_effects_preview(None);
    let (fusion, repulsion) = draw(PinEffectsTuning::DEFAULT);
    assert!(fusion.is_empty() && repulsion.is_empty());
    assert!(views.operation_owner_context().is_none());
    assert!(views.take_edit_actions().is_empty());
    assert!(graph.connections.is_empty());
}

#[test]
fn fusion_is_zoom_invariant_in_graph_units() {
    let mut font = eui::FontAtlas::default();
    for range in [12., 48., 120.] {
        let mut config = PinEffectsTuning::DEFAULT.fusion;
        config.range = range;
        for distance in [0., 6., 12., 24., 30., 31., 32., 40., 48., 60., 120.] {
            let reference = WireFusion::at_with_config(distance, 1., config);
            let point = Vec2::new(distance, 0.);
            let expected_tip = WireFusion::magnetic_tip_with_config(point, Vec2::ZERO, 1., config);
            for scale in [0.005, 0.1, 0.25, 0.5, 1., 2., 3., 8., 160.] {
                let actual = WireFusion::at_with_config(distance * scale, scale, config);
                assert_eq!(
                    distance * scale <= WireFusion::scaled_range(range, scale),
                    distance <= range
                );
                assert_eq!(actual.connected, reference.connected);
                assert!((actual.strength - reference.strength).abs() < 0.00001);
                assert!((actual.target_radius / scale - reference.target_radius).abs() < 0.0001);
                let tip =
                    WireFusion::magnetic_tip_with_config(point * scale, Vec2::ZERO, scale, config);
                assert!((tip / scale).distance(expected_tip) < 0.0001);
                let mut renderer = eui::Renderer::new(&mut font, None);
                renderer.draw_sdf_fusion(
                    point * scale,
                    Vec2::ZERO,
                    actual.cursor_radius,
                    actual.target_radius,
                    actual.softness,
                    math::Color32::white(),
                );
                let mesh = renderer.into_mesh();
                let encoded_softness = -mesh.vertices[0].mode - 4.;
                assert!((encoded_softness / scale - reference.softness).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn flow_uses_original_fusion_without_changing_data_pins() {
    let base = PinEffectsTuning::DEFAULT.fusion;
    let data = base.for_pin(PinType::String);
    let flow = base.for_pin(PinType::Flow);
    assert_eq!(data, base);
    assert_eq!(data.range, 18.5);
    assert_eq!(flow.range, 48.);
    assert_eq!(flow.magnetic_pull, 0.28);
    for zoom in [0.5, 1., 2.] {
        let at = |d, config| WireFusion::at_with_config(d * zoom, zoom, config);
        assert_eq!(at(30., data).strength, 0.);
        let neck = at(30., flow);
        assert!(neck.connected);
        assert!((neck.softness / zoom - 42.).abs() < 0.0001);
        assert!((neck.target_radius / zoom - 6.6).abs() < 0.0001);
        assert!(!at(40., flow).connected);
        assert_eq!(at(48., flow).strength, 0.);
    }
}
