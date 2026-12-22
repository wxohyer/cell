//! Progress 及共享连续 AA 路径的可观察几何与帧调度回归。
use eui::*;
use math::{Color32, Rect, Vec2};

fn render_progress(
    kind: ProgressKind,
    value: f32,
    steps: Option<ProgressSteps>,
) -> cell_graphics::UiMesh {
    let mut progress = ProgressBar::new(0., 100.);
    progress
        .set_config(ProgressConfig {
            kind,
            show_info: Some(false),
            animate: false,
            steps,
            stroke: ProgressStroke::Solid(Color32::from_rgb(20, 110, 220)),
            ..Default::default()
        })
        .unwrap();
    progress.set_value(value);
    let mut runtime = UiRuntime::new(UiScene::new(progress));
    runtime.update(Vec2::new(160., 100.)).mesh.as_ref().clone()
}

#[test]
fn every_geometry_and_budget_boundary_renders_finite_clipped_nonempty_meshes() {
    for kind in [
        ProgressKind::Line,
        ProgressKind::Circle,
        ProgressKind::Dashboard,
    ] {
        for value in [0., 0.001, 25., 99.999, 100.] {
            for count in [None, Some(1), Some(PROGRESS_MAX_STEPS)] {
                let mesh = render_progress(
                    kind,
                    value,
                    count.map(|count| ProgressSteps { count, gap: 0.5 }),
                );
                assert!(!mesh.vertices.is_empty());
                assert!(
                    mesh.vertices.len() < 1_000_000,
                    "bounded config must have bounded output"
                );
                assert!(
                    mesh.indices
                        .iter()
                        .all(|index| (*index as usize) < mesh.vertices.len())
                );
                for vertex in &mesh.vertices {
                    assert!(vertex.pos.x.is_finite() && vertex.pos.y.is_finite());
                    assert!(vertex.clip_min.x >= 0. && vertex.clip_min.y >= 0.);
                    assert!(vertex.clip_max.x <= 160. && vertex.clip_max.y <= 100.);
                }
            }
        }
    }
}

#[test]
fn zero_and_complete_are_real_fill_changes_and_small_circle_keeps_semantics() {
    for kind in [
        ProgressKind::Line,
        ProgressKind::Circle,
        ProgressKind::Dashboard,
    ] {
        let empty = render_progress(kind, 0., None);
        let complete = render_progress(kind, 100., None);
        assert_ne!(empty.vertices, complete.vertices);
    }
    let mut progress = ProgressBar::new(0., 100.);
    progress.set_kind(ProgressKind::Circle);
    progress.set_value(75.);
    let id = progress.id();
    let mut runtime = UiRuntime::new(UiScene::new(progress));
    let frame = runtime.update(Vec2::splat(20.));
    assert!(
        frame.mesh.glyphs.is_empty(),
        "tiny circles use tooltip/semantics rather than clipped inner text"
    );
    let tree = runtime.scene().semantics_tree().unwrap();
    assert_eq!(
        tree.find(id).unwrap().semantics.value.as_deref(),
        Some("75%")
    );
}

#[test]
fn progress_value_animation_is_paint_only_and_settles_to_an_idle_reused_mesh() {
    let mut progress = ProgressBar::new(0., 100.);
    progress.set_value(20.);
    let id = progress.id();
    let mut runtime = UiRuntime::new(UiScene::new(progress));
    runtime.update(Vec2::new(240., 40.));
    runtime.scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProgressBar>()
            .unwrap()
            .set_value(80.)
    });
    let changed = runtime.update(Vec2::new(240., 40.));
    assert_eq!(changed.timings.layout_passes, 0);
    assert!(changed.actions.is_empty());
    for _ in 0..40 {
        runtime.advance_time(0.1);
        runtime.update(Vec2::new(240., 40.));
    }
    assert!(!runtime.needs_frame());
    let settled = runtime.update(Vec2::new(240., 40.));
    let idle = runtime.update(Vec2::new(240., 40.));
    assert_eq!(idle.timings.layout_passes, 0);
    assert!(std::sync::Arc::ptr_eq(&settled.mesh, &idle.mesh));
    runtime.scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProgressBar>()
            .unwrap()
            .set_status(ProgressStatus::Active)
    });
    runtime.advance_time(0.1);
    let active = runtime.update(Vec2::new(240., 40.));
    assert_eq!(active.timings.layout_passes, 0);
    assert!(runtime.needs_frame());
    runtime
        .scene_mut()
        .set_theme(Theme::dark().with_reduced_motion(true))
        .unwrap();
    let reduced = runtime.update(Vec2::new(240., 40.));
    assert_eq!(reduced.timings.layout_passes, 0);
    assert!(!runtime.needs_frame());
    assert_ne!(
        active.mesh.vertices, reduced.mesh.vertices,
        "reduced motion must remove the previously drawn active highlight"
    );
    runtime.scene_mut().set_theme(Theme::dark()).unwrap();
    let restored = runtime.update(Vec2::new(240., 40.));
    assert!(runtime.needs_frame());
    assert_ne!(reduced.mesh.vertices, restored.mesh.vertices);
}

fn colored_mesh(
    points: &[(Vec2, Color32)],
    width: f32,
    closed: bool,
    round: bool,
    clip: Option<Rect>,
) -> cell_graphics::UiMesh {
    let mut builder = cell_graphics::UiMeshBuilder::new();
    builder.add_colored_polyline_aa_with_clip(points, width, 1., closed, round, round, clip);
    builder.finish()
}

#[test]
fn colored_aa_rejects_the_entire_invalid_or_overbudget_input() {
    let color = Color32::white();
    let valid = [(Vec2::new(10., 20.), color), (Vec2::new(80., 20.), color)];
    for points in [
        vec![
            (Vec2::new(10., 20.), color),
            (Vec2::new(f32::NAN, 30.), color),
            (Vec2::new(80., 20.), color),
        ],
        vec![
            (Vec2::new(10., 20.), color),
            (Vec2::new(f32::INFINITY, 30.), color),
        ],
        (0..2049)
            .map(|i| (Vec2::new(i as f32, 20.), color))
            .collect(),
        vec![(Vec2::new(10., 20.), color); 3],
    ] {
        assert!(
            colored_mesh(&points, 4., false, false, None)
                .vertices
                .is_empty()
        );
    }
    for width in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(
            colored_mesh(&valid, width, false, false, None)
                .vertices
                .is_empty()
        );
    }
    let clip = Rect::from_min_max(Vec2::ZERO, Vec2::new(100., 50.));
    assert!(
        colored_mesh(
            &[
                (Vec2::new(200., 200.), color),
                (Vec2::new(300., 200.), color)
            ],
            4.,
            false,
            false,
            Some(clip)
        )
        .vertices
        .is_empty()
    );
    let clipped = colored_mesh(&valid, 4., false, false, Some(clip));
    assert!(!clipped.vertices.is_empty());
    assert!(
        clipped
            .vertices
            .iter()
            .all(|v| v.clip_min == clip.min && v.clip_max == clip.max)
    );
}

#[test]
fn continuous_translucent_join_has_one_interior_cover_and_closed_caps_are_ignored() {
    let color = Color32::from_rgba_unmultiplied(40, 120, 210, 128);
    let path = [
        (Vec2::new(20., 40.), color),
        (Vec2::new(80., 40.), color),
        (Vec2::new(80., 90.), color),
    ];
    let mesh = colored_mesh(&path, 10., false, false, None);
    assert!(mesh.vertices.iter().any(|v| v.color.a() == 0));
    assert!(mesh.vertices.iter().any(|v| v.color.a() == 128));
    let point = Vec2::new(78.2, 41.3);
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let covers = mesh
        .indices
        .chunks_exact(3)
        .filter(|t| {
            let [a, b, c] = [
                mesh.vertices[t[0] as usize].pos,
                mesh.vertices[t[1] as usize].pos,
                mesh.vertices[t[2] as usize].pos,
            ];
            let signs = [
                cross(b - a, point - a),
                cross(c - b, point - b),
                cross(a - c, point - c),
            ];
            signs.iter().all(|v| *v > 0.0001) || signs.iter().all(|v| *v < -0.0001)
        })
        .count();
    assert_eq!(
        covers, 1,
        "interior joins must not double-blend a translucent stroke"
    );
    let ring = [
        (Vec2::new(20., 20.), color),
        (Vec2::new(80., 20.), color),
        (Vec2::new(80., 80.), color),
        (Vec2::new(20., 80.), color),
    ];
    let butt = colored_mesh(&ring, 6., true, false, None);
    let round = colored_mesh(&ring, 6., true, true, None);
    assert_eq!(butt.vertices, round.vertices);
    assert_eq!(butt.indices, round.indices);
}

#[test]
fn renderer_aa_feather_is_physical_pixel_stable_and_legacy_long_paths_keep_working() {
    let mut extents = Vec::new();
    for dpr in [1., 2.] {
        let mut font = FontAtlas::default();
        font.set_scale_factor(dpr);
        let mut renderer = Renderer::new(&mut font, None);
        renderer.draw_colored_polyline_aa(
            &[
                (Vec2::new(20., 40.), Color32::white()),
                (Vec2::new(80., 40.), Color32::white()),
            ],
            10.,
            false,
            false,
            false,
        );
        let mesh = renderer.into_mesh();
        extents.push(
            (mesh
                .vertices
                .iter()
                .map(|v| v.pos.y)
                .fold(f32::NEG_INFINITY, f32::max)
                - 45.)
                * dpr,
        );
    }
    assert!(extents[0] > 0.);
    assert!((extents[0] - extents[1]).abs() < 0.001);
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let points: Vec<_> = (0..3000).map(|i| Vec2::new(i as f32 * 0.1, 30.)).collect();
    renderer.draw_polyline_aa(&points, StrokeStyle::new(Color32::white(), 2.));
    assert!(
        !renderer.into_mesh().vertices.is_empty(),
        "legacy Plot paths must not inherit the new bounded-color API cap"
    );
}

#[test]
fn terminal_and_stepped_statuses_do_not_schedule_unseen_active_frames() {
    for (kind, status, value, steps, expected) in [
        (ProgressKind::Line, ProgressStatus::Active, 100., None, true),
        (ProgressKind::Line, ProgressStatus::Active, 0., None, false),
        (
            ProgressKind::Line,
            ProgressStatus::Active,
            50.,
            Some(ProgressSteps { count: 5, gap: 2. }),
            false,
        ),
        (
            ProgressKind::Circle,
            ProgressStatus::Active,
            50.,
            None,
            false,
        ),
        (
            ProgressKind::Dashboard,
            ProgressStatus::Active,
            50.,
            None,
            false,
        ),
        (ProgressKind::Line, ProgressStatus::Auto, 100., None, false),
        (
            ProgressKind::Line,
            ProgressStatus::Success,
            20.,
            None,
            false,
        ),
        (
            ProgressKind::Line,
            ProgressStatus::Exception,
            20.,
            None,
            false,
        ),
    ] {
        let mut progress = ProgressBar::new(0., 100.);
        progress
            .set_config(ProgressConfig {
                kind,
                status,
                steps,
                ..Default::default()
            })
            .unwrap();
        progress.set_value(value);
        let mut runtime = UiRuntime::new(UiScene::new(progress));
        runtime.update(Vec2::new(160., 120.));
        assert_eq!(
            runtime.needs_frame(),
            expected,
            "{kind:?}/{status:?}/{value}/{steps:?}"
        );
    }
}

#[test]
fn tiny_circle_hover_tooltip_is_bounded_pass_through_and_does_not_steal_focus() {
    let mut progress = ProgressBar::new(0., 100.);
    progress.set_kind(ProgressKind::Circle);
    progress.set_value(60.);
    let id = progress.id();
    let mut size = SizeBox::new().with_child(progress);
    size.set_padding(Vec2::ZERO);
    size.set_width(Some(20.));
    size.set_height(Some(20.));
    let mut root = VBox::new();
    root.push(size);
    let button = root.push(Button::new("Continue"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    let viewport = Vec2::new(240., 160.);
    runtime.scene_mut().set_theme(Theme::light()).unwrap();
    runtime.update(viewport);
    runtime.focus_widget(button);
    runtime.update(viewport);
    let point = runtime
        .scene()
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    runtime.pointer_moved(point);
    let hovered = runtime.update(viewport);
    assert_eq!(hovered.timings.layout_passes, 0);
    assert_eq!(runtime.scene().focused_widget(), Some(button));
    assert!(hovered.actions.iter().all(|a| a.source != id));
    let tooltip_style = SliderStyle::from_theme(&Theme::light());
    let hovered_mesh = hovered.compose_mesh();
    assert!(
        hovered_mesh
            .vertices
            .iter()
            .any(|v| v.color == tooltip_style.tooltip_background)
    );
    assert!(
        hovered_mesh
            .glyphs
            .iter()
            .any(|g| g.color == tooltip_style.tooltip_text_color)
    );
    let overlays = runtime.scene().overlay_manager().entries();
    assert_eq!(overlays.len(), 1);
    let popup = &overlays[0];
    assert_eq!(popup.owner, id);
    assert_eq!(popup.pointer_policy, OverlayPointerPolicy::PassThrough);
    assert!(!popup.focus_scope);
    assert!(popup.bounds.min.x >= 0. && popup.bounds.min.y >= 0.);
    assert!(popup.bounds.max.x <= viewport.x && popup.bounds.max.y <= viewport.y);
    runtime.pointer_moved(Vec2::new(230., 150.));
    runtime.update(viewport);
    assert!(runtime.scene().overlay_manager().entries().is_empty());
    let tree = runtime.scene().semantics_tree().unwrap();
    assert_eq!(
        tree.find(id).unwrap().semantics.value.as_deref(),
        Some("60%")
    );
}

#[test]
fn inner_line_status_keeps_digits_and_sizes_preserve_explicit_geometry() {
    for status in [
        ProgressStatus::Normal,
        ProgressStatus::Success,
        ProgressStatus::Exception,
    ] {
        let mut progress = ProgressBar::new(0., 100.);
        progress.set_value(70.);
        progress
            .set_config(ProgressConfig {
                status,
                animate: false,
                percent_position: ProgressPercentPosition {
                    placement: ProgressInfoPlacement::Inner,
                    align: ProgressInfoAlign::End,
                },
                ..Default::default()
            })
            .unwrap();
        let mut runtime = UiRuntime::new(UiScene::new(progress));
        let frame = runtime.update(Vec2::new(240., 30.));
        assert!(
            !frame.mesh.glyphs.is_empty(),
            "inner line must show the primary digits for {status:?}"
        );
    }
    let mut progress = ProgressBar::new(0., 100.);
    progress.set_kind(ProgressKind::Circle);
    assert_eq!(progress.preferred_size(), Vec2::splat(120.));
    progress.set_size(ProgressSize::Small);
    assert_eq!(progress.preferred_size(), Vec2::splat(60.));
    progress.style_mut().preferred_size = Vec2::new(77., 33.);
    progress.set_size(ProgressSize::Default);
    assert_eq!(progress.preferred_size(), Vec2::new(77., 33.));
}

#[test]
fn successful_ring_segment_does_not_double_cover_translucent_primary() {
    let red = Color32::from_rgba_unmultiplied(220, 20, 30, 128);
    let green = Color32::from_rgba_unmultiplied(20, 180, 30, 128);
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    for kind in [ProgressKind::Circle, ProgressKind::Dashboard] {
        let mut progress = ProgressBar::new(0., 100.);
        progress.set_value(80.);
        progress
            .set_config(ProgressConfig {
                kind,
                status: ProgressStatus::Normal,
                show_info: Some(false),
                animate: false,
                stroke: ProgressStroke::Solid(red),
                success_percent: Some(30.),
                success_color: Some(green),
                ..Default::default()
            })
            .unwrap();
        let id = progress.id();
        let mut runtime = UiRuntime::new(UiScene::new(progress));
        let frame = runtime.update(Vec2::splat(120.));
        let bounds = runtime.scene().with_widget(id, Widget::bounds).unwrap();
        let center = (bounds.min + bounds.max) * 0.5;
        let radius = (bounds.width().min(bounds.height()) - 8.) * 0.5;
        let gap = if kind == ProgressKind::Dashboard {
            75f32.to_radians()
        } else {
            0.
        };
        let start = if gap > 0. {
            std::f32::consts::FRAC_PI_2 + gap * 0.5
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        for (fraction, expected) in [(0.107, green), (0.607, red)] {
            let angle = start + (std::f32::consts::TAU - gap) * fraction;
            let point = center + Vec2::new(angle.cos(), angle.sin()) * radius;
            let mut colors = Vec::new();
            for triangle in frame.mesh.indices.chunks_exact(3) {
                let verts = [
                    &frame.mesh.vertices[triangle[0] as usize],
                    &frame.mesh.vertices[triangle[1] as usize],
                    &frame.mesh.vertices[triangle[2] as usize],
                ];
                let [a, b, c] = verts.map(|v| v.pos);
                let signs = [
                    cross(b - a, point - a),
                    cross(c - b, point - b),
                    cross(a - c, point - c),
                ];
                if signs.iter().all(|v| *v > 0.0001) || signs.iter().all(|v| *v < -0.0001) {
                    if verts.iter().all(|v| v.color == red) {
                        colors.push(red);
                    }
                    if verts.iter().all(|v| v.color == green) {
                        colors.push(green);
                    }
                }
            }
            assert_eq!(
                colors,
                vec![expected],
                "{kind:?} at {fraction}: success/main must be adjacent rather than blended twice"
            );
        }
    }
}

#[test]
fn stepped_shapes_ignore_linecaps_and_ring_gaps_scale_from_the_viewbox() {
    let red = Color32::from_rgb(220, 20, 30);
    for kind in [
        ProgressKind::Line,
        ProgressKind::Circle,
        ProgressKind::Dashboard,
    ] {
        let mut meshes = Vec::new();
        for linecap in [
            ProgressLinecap::Round,
            ProgressLinecap::Butt,
            ProgressLinecap::Square,
        ] {
            let mut progress = ProgressBar::new(0., 100.);
            progress.set_value(100.);
            progress
                .set_config(ProgressConfig {
                    kind,
                    status: ProgressStatus::Normal,
                    show_info: Some(false),
                    animate: false,
                    linecap,
                    steps: Some(ProgressSteps { count: 5, gap: 8. }),
                    stroke: ProgressStroke::Solid(red),
                    ..Default::default()
                })
                .unwrap();
            let mut runtime = UiRuntime::new(UiScene::new(progress));
            meshes.push(runtime.update(Vec2::splat(120.)).mesh);
        }
        for mesh in &meshes[1..] {
            assert_eq!(
                mesh.vertices, meshes[0].vertices,
                "{kind:?} steps have fixed square/butt ends"
            );
            assert_eq!(mesh.indices, meshes[0].indices);
        }
    }
    for (diameter, degrees, expected) in
        [(120., -11.1, false), (60., -17.5, true), (20., -29.5, true)]
    {
        let mut progress = ProgressBar::new(0., 100.);
        progress.set_value(100.);
        progress
            .set_config(ProgressConfig {
                kind: ProgressKind::Circle,
                status: ProgressStatus::Normal,
                show_info: Some(false),
                animate: false,
                stroke_width: Some(8.),
                steps: Some(ProgressSteps { count: 4, gap: 10. }),
                stroke: ProgressStroke::Solid(red),
                ..Default::default()
            })
            .unwrap();
        let mut runtime = UiRuntime::new(UiScene::new(progress));
        let frame = runtime.update(Vec2::splat(diameter));
        let angle = (degrees as f32).to_radians();
        let point =
            Vec2::splat(diameter * 0.5) + Vec2::new(angle.cos(), angle.sin()) * (diameter * 0.46);
        let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
        let covered = frame.mesh.indices.chunks_exact(3).any(|t| {
            let verts = [
                &frame.mesh.vertices[t[0] as usize],
                &frame.mesh.vertices[t[1] as usize],
                &frame.mesh.vertices[t[2] as usize],
            ];
            if !verts.iter().all(|v| v.color == red) {
                return false;
            }
            let [a, b, c] = verts.map(|v| v.pos);
            let signs = [
                cross(b - a, point - a),
                cross(c - b, point - b),
                cross(a - c, point - c),
            ];
            signs.iter().all(|v| *v > 0.0001) || signs.iter().all(|v| *v < -0.0001)
        });
        assert_eq!(
            covered, expected,
            "diameter={diameter}, probe={degrees}: gap uses viewBox units rather than fixed physical pixels"
        );
    }
}

#[test]
fn ring_default_stroke_uses_six_percent_with_three_pixel_floor_and_explicit_width_has_no_floor() {
    let red = Color32::from_rgb(220, 20, 30);
    for kind in [ProgressKind::Circle, ProgressKind::Dashboard] {
        for (diameter, explicit, expected) in [
            (120., None, 7.2),
            (60., None, 3.6),
            (20., None, 3.),
            (20., Some(6.), 1.2),
        ] {
            let mut progress = ProgressBar::new(0., 100.);
            progress.set_value(100.);
            progress
                .set_config(ProgressConfig {
                    kind,
                    status: ProgressStatus::Normal,
                    show_info: Some(false),
                    animate: false,
                    stroke: ProgressStroke::Solid(red),
                    stroke_width: explicit,
                    ..Default::default()
                })
                .unwrap();
            let mut runtime = UiRuntime::new(UiScene::new(progress));
            let frame = runtime.update(Vec2::splat(diameter));
            let center = Vec2::splat(diameter * 0.5);
            let inside = frame
                .mesh
                .vertices
                .iter()
                .filter(|v| v.color == red)
                .map(|v| (v.pos - center).length())
                .fold(f32::INFINITY, f32::min);
            // AA 的完全覆盖内边界向中心线缩进半个物理像素；只测真实网格，不读取私有几何。
            let measured = diameter * 0.5 - inside + 0.5;
            assert!(
                (measured - expected).abs() < 0.12,
                "{kind:?} diameter={diameter} explicit={explicit:?}: {measured} != {expected}"
            );
        }
    }
}

#[test]
fn success_can_exceed_primary_without_changing_primary_value_or_percentage_label() {
    let red = Color32::from_rgb(220, 20, 30);
    let green = Color32::from_rgb(20, 180, 30);
    for kind in [
        ProgressKind::Line,
        ProgressKind::Circle,
        ProgressKind::Dashboard,
    ] {
        for (primary, success) in [(0., 30.), (30., 100.), (100., 30.)] {
            let mut progress = ProgressBar::new(0., 100.);
            progress.set_value(primary);
            progress
                .set_config(ProgressConfig {
                    kind,
                    status: ProgressStatus::Normal,
                    show_info: Some(false),
                    animate: false,
                    stroke: ProgressStroke::Solid(red),
                    success_percent: Some(success),
                    success_color: Some(green),
                    ..Default::default()
                })
                .unwrap();
            let id = progress.id();
            let mut runtime = UiRuntime::new(UiScene::new(progress));
            let frame = runtime.update(Vec2::splat(120.));
            assert!(
                frame.mesh.vertices.iter().any(|v| v.color == green),
                "{kind:?} {primary}/{success} must draw independent success"
            );
            if kind != ProgressKind::Line && success >= primary {
                assert!(
                    !frame.mesh.vertices.iter().any(|v| v.color == red),
                    "completed ring must not retain hidden primary underpaint"
                );
            }
            runtime
                .scene()
                .with_widget(id, |w| {
                    let p = w.as_any().downcast_ref::<ProgressBar>().unwrap();
                    assert_eq!(p.value(), primary);
                    assert!((p.percent() - primary).abs() < 0.001);
                })
                .unwrap();
            let tree = runtime.scene().semantics_tree().unwrap();
            assert_eq!(
                tree.find(id).unwrap().semantics.value,
                Some(format!("{primary:.0}%"))
            );
        }
    }
}

fn progress_text_bounds(mut progress: ProgressBar, diameter: f32) -> Vec<(Vec2, Vec2)> {
    progress.set_kind(ProgressKind::Circle);
    progress.set_status(ProgressStatus::Normal);
    progress.set_animate(false);
    progress.set_value(50.);
    // 通过公开 Slot 入口给实际直径，避免把自然 120px 当成 240px 视口。
    progress.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::splat(diameter)));
    assert_eq!(progress.bounds().size(), Vec2::splat(diameter));
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    progress.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(!mesh.glyphs.is_empty());
    mesh.glyphs.iter().map(|g| (g.min, g.max)).collect()
}

#[test]
fn ring_default_font_matches_diameter_formula_and_explicit_fourteen_remains_explicit() {
    for (diameter, expected) in [(120., 24.), (60., 15.), (240., 42.)] {
        let automatic = progress_text_bounds(ProgressBar::new(0., 100.), diameter);
        let explicit = ProgressBar::with_style(
            0.,
            100.,
            ProgressBarStyle {
                font_size: expected,
                ..Default::default()
            },
        );
        assert_eq!(
            automatic,
            progress_text_bounds(explicit, diameter),
            "diameter={diameter}: auto font must use diameter*.15+6"
        );
    }
    let mut edited = ProgressBar::new(0., 100.);
    edited.style_mut().font_size = 14.;
    assert_eq!(
        progress_text_bounds(edited, 120.),
        progress_text_bounds(
            ProgressBar::with_style(
                0.,
                100.,
                ProgressBarStyle {
                    font_size: 14.,
                    ..Default::default()
                }
            ),
            120.
        )
    );
}
