#![cfg(feature = "border-beam")]
//! BorderBeam 的独立消费方合同回归；真实 Native/Web 视觉另行验收。
use eui::*;
use math::Vec2;

const VIEWPORT: Vec2 = Vec2::new(320., 160.);

fn scene(config: BorderBeamConfig) -> (UiRuntime, WidgetId, WidgetId) {
    let child = Checkbox::new("子控件仍可点击");
    let child_id = child.id();
    let mut beam = BorderBeam::new(Box::new(child));
    beam.set_config(config).unwrap();
    let beam_id = beam.id();
    (UiRuntime::new(UiScene::new(beam)), beam_id, child_id)
}

#[test]
fn decorative_wrapper_preserves_child_click_and_emits_no_own_action() {
    let (mut runtime, beam, child) = scene(BorderBeamConfig::default());
    runtime.update(VIEWPORT);
    let point = runtime
        .scene()
        .with_widget(child, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    let frame = runtime.update(VIEWPORT);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == child && a.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    assert!(frame.actions.iter().all(|a| a.source != beam));
}

#[test]
fn invalid_configuration_is_rejected_atomically() {
    let mut beam = BorderBeam::new(Box::new(Checkbox::new("child")));
    let initial = beam.config().clone();
    let candidates = [
        BorderBeamConfig {
            count: 0,
            ..initial.clone()
        },
        BorderBeamConfig {
            count: 17,
            ..initial.clone()
        },
        BorderBeamConfig {
            duration: f32::NAN,
            ..initial.clone()
        },
        BorderBeamConfig {
            duration: 0.,
            ..initial.clone()
        },
        BorderBeamConfig {
            size: f32::INFINITY,
            ..initial.clone()
        },
        BorderBeamConfig {
            line_width: -1.,
            ..initial.clone()
        },
        BorderBeamConfig {
            radius: Some(-1.),
            ..initial.clone()
        },
        BorderBeamConfig {
            outset: Some(f32::NAN),
            ..initial.clone()
        },
    ];
    for candidate in candidates {
        assert!(beam.set_config(candidate).is_err());
        assert_eq!(
            beam.config(),
            &initial,
            "invalid candidate must retain previous valid config"
        );
    }
}

#[test]
fn stopped_and_reduced_motion_beams_settle_without_continuous_wakeups() {
    for config in [
        BorderBeamConfig {
            enabled: false,
            ..Default::default()
        },
        BorderBeamConfig {
            size: 0.,
            ..Default::default()
        },
        BorderBeamConfig {
            line_width: 0.,
            ..Default::default()
        },
    ] {
        let (mut runtime, _, _) = scene(config);
        runtime.update(VIEWPORT);
        runtime.advance_time(1.);
        runtime.update(VIEWPORT);
        assert!(!runtime.needs_frame());
        let previous = runtime.update(VIEWPORT);
        let idle = runtime.update(VIEWPORT);
        assert_eq!(idle.timings.layout_passes, 0);
        assert!(std::sync::Arc::ptr_eq(&previous.mesh, &idle.mesh));
    }
    let (mut runtime, _, _) = scene(Default::default());
    runtime
        .scene_mut()
        .set_theme(Theme::dark().with_reduced_motion(true))
        .unwrap();
    runtime.update(VIEWPORT);
    runtime.advance_time(1.);
    let reduced = runtime.update(VIEWPORT);
    assert!(!runtime.needs_frame());
    assert!(reduced.actions.is_empty());
}

#[test]
fn hidden_ancestor_stops_animation_and_restoring_visibility_resumes_it() {
    let beam = BorderBeam::new(Box::new(Checkbox::new("retained")));
    let beam_id = beam.id();
    let mut visibility = Visibility::new(WidgetVisibility::Visible);
    visibility.set_child(Box::new(beam));
    let wrapper = visibility.id();
    let mut runtime = UiRuntime::new(UiScene::new(visibility));
    runtime.update(VIEWPORT);
    assert!(runtime.needs_frame());
    for state in [WidgetVisibility::Hidden, WidgetVisibility::Collapsed] {
        runtime.scene_mut().with_widget_mut(wrapper, |w| {
            w.as_any_mut()
                .downcast_mut::<Visibility>()
                .unwrap()
                .set_visibility(state);
        });
        runtime.update(VIEWPORT);
        runtime.advance_time(0.2);
        runtime.update(VIEWPORT);
        assert!(
            !runtime.needs_frame(),
            "hidden ancestor must stop continuous wakeups"
        );
        assert!(
            runtime.scene().with_widget(beam_id, |_| ()).is_some(),
            "retained identity survives hiding"
        );
    }
    runtime.scene_mut().with_widget_mut(wrapper, |w| {
        w.as_any_mut()
            .downcast_mut::<Visibility>()
            .unwrap()
            .set_visibility(WidgetVisibility::Visible);
    });
    runtime.update(VIEWPORT);
    assert!(runtime.needs_frame());
}

#[test]
fn viewport_culling_stops_beam_frame_requests_and_reentry_resumes() {
    let mut beam = BorderBeam::new(Box::new(Checkbox::new("child")));
    beam.arrange(math::Rect::from_min_max(Vec2::ZERO, VIEWPORT));
    beam.prepare_overlay(math::Rect::from_min_max(Vec2::ZERO, VIEWPORT));
    assert!(beam.needs_frame());
    beam.prepare_overlay(math::Rect::from_min_max(
        Vec2::splat(1000.),
        Vec2::splat(1200.),
    ));
    assert!(!beam.needs_frame());
    beam.prepare_overlay(math::Rect::from_min_max(Vec2::ZERO, VIEWPORT));
    assert!(beam.needs_frame());
}

#[test]
fn gradient_budget_order_and_finite_percent_are_shared_config_invariants() {
    use math::Color32;
    let stop = |percent| BorderBeamGradientStop {
        percent,
        color: Color32::white(),
    };
    for stops in [
        vec![],
        vec![stop(0.); 17],
        vec![stop(80.), stop(20.)],
        vec![stop(f32::NAN)],
        vec![stop(101.)],
    ] {
        assert!(
            BorderBeamConfig {
                color: BorderBeamColor::Gradient(stops),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
    assert!(
        BorderBeamConfig {
            color: BorderBeamColor::Gradient(vec![stop(0.), stop(50.), stop(50.), stop(100.)]),
            ..Default::default()
        }
        .validate()
        .is_ok(),
        "ordered coincident stops support a hard color edge"
    );
}

#[test]
fn published_rust_example_compiles_against_the_public_prelude() -> Result<(), BorderBeamConfigError>
{
    use eui::prelude::*;
    let content: WidgetRef = Box::new(Button::new("打开项目"));
    let mut beam = BorderBeam::new(content);
    let mut config = beam.config().clone();
    config.count = 2;
    config.duration = 6.0;
    config.outset = Some(0.0);
    config.radius = Some(8.0);
    beam.set_config(config)?;
    Ok(())
}

#[test]
fn fully_transparent_colors_do_not_request_invisible_animation() {
    use math::Color32;
    for color in [
        BorderBeamColor::Solid(Color32::transparent()),
        BorderBeamColor::Gradient(vec![BorderBeamGradientStop {
            percent: 0.,
            color: Color32::transparent(),
        }]),
    ] {
        let (mut runtime, _, _) = scene(BorderBeamConfig {
            color,
            ..Default::default()
        });
        runtime.update(VIEWPORT);
        assert!(!runtime.needs_frame());
    }
    let mut beam = BorderBeam::new(Box::new(Label::new("child")));
    beam.arrange(math::Rect::from_min_max(
        Vec2::ZERO,
        Vec2::new(0.00001, 100.),
    ));
    assert!(!beam.needs_frame());
}

fn geometry_mesh(size: f32, count: usize, width: f32) -> cell_graphics::UiMesh {
    let mut beam = BorderBeam::new(Box::new(Label::new("")));
    beam.set_config(BorderBeamConfig {
        color: BorderBeamColor::Solid(math::Color32::from_rgb(255, 0, 255)),
        size,
        count,
        line_width: width,
        outset: Some(0.),
        radius: Some(0.),
        ..Default::default()
    })
    .unwrap();
    let beam_id = beam.id();
    let mut container = SizeBox::new().with_child(beam);
    container.set_padding(Vec2::ZERO);
    container.set_width(Some(200.));
    container.set_height(Some(80.));
    let mut runtime = UiRuntime::new(UiScene::new(container));
    let frame = runtime.update(Vec2::new(200., 80.));
    assert_eq!(
        runtime
            .scene()
            .with_widget(beam_id, |w| w.bounds().size())
            .unwrap(),
        Vec2::new(200., 80.),
        "legacy parent allocation is authoritative for wrapper bounds"
    );
    frame.mesh.as_ref().clone()
}

#[test]
fn square_size_can_reach_opposite_edges_and_zero_outset_clips_every_vertex() {
    let small = geometry_mesh(20., 1, 4.);
    let large = geometry_mesh(400., 1, 4.);
    let visible_on_bottom = |mesh: &cell_graphics::UiMesh| {
        mesh.vertices
            .iter()
            .any(|v| v.color.a() > 0 && v.pos.y > 76.)
    };
    assert!(
        !visible_on_bottom(&small),
        "small square cannot reach the opposite 80px edge"
    );
    assert!(
        visible_on_bottom(&large),
        "large square intersects opposite edge, unlike a fixed arc-length highlight"
    );
    for mesh in [small, large, geometry_mesh(4096., 16, 256.)] {
        assert!(
            mesh.vertices.len() < 100_000,
            "maximum legal config stays within finite geometry budget"
        );
        assert!(
            mesh.indices
                .iter()
                .all(|i| (*i as usize) < mesh.vertices.len())
        );
        for v in mesh.vertices {
            assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
            assert!(v.clip_min.x >= 0. && v.clip_min.y >= 0.);
            assert!(v.clip_max.x <= 200. && v.clip_max.y <= 80.);
        }
    }
}

#[test]
fn formal_slot_allocation_keeps_wrapper_and_content_identity() {
    let child = Label::new("");
    let child_id = child.id();
    let mut beam = BorderBeam::new(Box::new(child));
    let id = beam.id();
    let bounds = math::Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(210., 100.));
    beam.arrange_in_slot(bounds);
    assert_eq!(beam.bounds(), bounds);
    assert_eq!(beam.id(), id);
    assert_eq!(beam.content().id(), child_id);
}

#[test]
fn subpixel_degenerate_size_keeps_author_value_without_invisible_wakeups() {
    let (mut runtime, id, _) = scene(BorderBeamConfig {
        size: 1e-20,
        ..Default::default()
    });
    runtime.update(VIEWPORT);
    assert!(!runtime.needs_frame());
    runtime
        .scene()
        .with_widget(id, |w| {
            assert_eq!(
                w.as_any()
                    .downcast_ref::<BorderBeam>()
                    .unwrap()
                    .config()
                    .size,
                1e-20
            )
        })
        .unwrap();
}
