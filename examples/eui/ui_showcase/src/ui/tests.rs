//! UI 展示应用的页面路由、主题切换、宿主指标与交互回归测试。

use super::*;
use eui::{FrameContainer, SizeBox, Typography, Widget, WidgetId, WrapBox};

fn typography_id(widget: &dyn Widget, prefix: &str) -> Option<WidgetId> {
    if widget
        .as_any()
        .downcast_ref::<Typography>()
        .is_some_and(|typography| typography.text_content().starts_with(prefix))
    {
        return Some(widget.id());
    }
    let mut found = None;
    widget.visit_all_children(&mut |child| {
        if found.is_none() {
            found = typography_id(child, prefix);
        }
    });
    found
}

fn nearest_frame(
    widget: &dyn Widget,
    target: WidgetId,
    ancestor: Option<(WidgetId, math::Rect)>,
) -> Option<(WidgetId, math::Rect)> {
    let ancestor = widget
        .as_any()
        .downcast_ref::<FrameContainer>()
        .map(|frame| (frame.id(), frame.bounds()))
        .or(ancestor);
    if widget.id() == target {
        return ancestor;
    }
    let mut found = None;
    widget.visit_all_children(&mut |child| {
        if found.is_none() {
            found = nearest_frame(child, target, ancestor);
        }
    });
    found
}

#[test]
fn breadcrumb_examples_and_stable_key_action_are_registered() {
    let mut showcase = UiShowcase::build();
    assert_eq!(search_route("breadcrumb"), Some((3, "Navigation")));
    assert_eq!(search_route("面包屑"), Some((3, "Navigation")));
    for (name, count, enabled) in [
        ("breadcrumb-default", 1, true),
        ("breadcrumb-interactive", 3, true),
        ("breadcrumb-disabled", 3, false),
        ("breadcrumb-empty", 0, true),
        ("breadcrumb-long", 6, true),
    ] {
        let id = showcase.declarative.output().id(name).unwrap();
        let actual = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let breadcrumb = widget.as_any().downcast_ref::<eui::Breadcrumb>().unwrap();
                (breadcrumb.items().len(), breadcrumb.is_enabled())
            });
        assert_eq!(actual, Some((count, enabled)), "{name}");
    }
    let id = showcase
        .declarative
        .output()
        .id("breadcrumb-interactive")
        .unwrap();
    let value = UiActionValue::Selection {
        index: 1,
        key: Some(eui::UiSelectionKey::Text("assets".into())),
    };
    assert!(showcase.show_breadcrumb_activation(id, &value));
    assert_eq!(
        showcase.declarative.view_model().get("breadcrumb.status"),
        Some(&UiValue::Text(
            "Breadcrumb::Activated · key = Text(\"assets\")".into()
        ))
    );
    assert!(!showcase.show_breadcrumb_activation(showcase.ids.theme_selector, &value));
}

#[test]
fn showcase_builds_all_product_pages_and_native_factories() {
    let showcase = UiShowcase::build();
    let scene = showcase.declarative.runtime().scene();
    assert!(
        scene
            .with_widget(showcase.ids.root, |widget| widget.as_any().is::<SizeBox>())
            .unwrap_or(false)
    );
    let page_count = scene
        .with_widget(showcase.ids.page_tabs, |widget| {
            widget
                .as_any()
                .downcast_ref::<TabView>()
                .map(|tabs| tabs.pages().len())
        })
        .flatten()
        .unwrap();
    assert_eq!(page_count, 16);
    let inspector_id = showcase
        .declarative
        .output()
        .id("showcase-inspector")
        .unwrap();
    let inspector_state = scene
        .with_widget(inspector_id, |widget| {
            let inspector = widget.as_any().downcast_ref::<eui::Inspector>().unwrap();
            (
                inspector.categories_len(),
                inspector.visible_property_count(),
                inspector.show_advanced(),
            )
        })
        .unwrap();
    assert_eq!(inspector_state, (2, 4, true));
    assert!(
        scene
            .with_widget(showcase.ids.live_stat_overlay, |widget| {
                widget.as_any().is::<StatOverlay>()
            })
            .unwrap_or(false)
    );
    assert!(
        scene
            .with_widget(showcase.ids.feedback_overlay_stage, |widget| {
                widget.as_any().is::<FeedbackOverlayStage>()
            })
            .unwrap_or(false)
    );
    assert!(
        scene
            .with_widget(showcase.ids.dynamic_wrap_preview, |widget| {
                widget.as_any().is::<WrapBox>()
            })
            .unwrap_or(false)
    );
    assert!(
        scene
            .with_widget(showcase.ids.console_drawer, |widget| {
                widget.as_any().is::<ConsoleDrawer>()
            })
            .unwrap_or(false)
    );
    assert!(
        scene
            .with_widget(showcase.ids.showcase_drawer, |widget| {
                widget.as_any().is::<Drawer>()
            })
            .unwrap_or(false)
    );
}

#[test]
fn showcase_routes_sidebar_commands_to_hidden_pages() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.execute("nav-composites"));
    let active_page = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(showcase.ids.page_tabs, |widget| {
            let tabs = widget.as_any().downcast_ref::<TabView>().unwrap();
            (tabs.active(), tabs.pages()[8].id())
        })
        .unwrap();
    assert_eq!(active_page.0, Some(active_page.1));
    let collapse_state = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(showcase.ids.sidebar_navigation, |widget| {
            let collapse = widget.as_any().downcast_ref::<Collapse>().unwrap();
            (
                collapse.accordion(),
                collapse
                    .active_keys()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap();
    assert!(collapse_state.0);
    assert_eq!(collapse_state.1, vec!["composites".to_owned()]);
}

#[test]
fn showcase_search_routes_component_names_and_reports_unknown_queries() {
    let mut showcase = UiShowcase::build();
    showcase.set_model_text("filters.query", "ColorPicker");
    assert!(showcase.sync_search_route());
    let active_page = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(showcase.ids.page_tabs, |widget| {
            let tabs = widget.as_any().downcast_ref::<TabView>().unwrap();
            (tabs.active(), tabs.pages()[4].id())
        })
        .unwrap();
    assert_eq!(active_page.0, Some(active_page.1));

    showcase.set_model_text("filters.query", "不存在的组件");
    assert!(showcase.sync_search_route());
    assert_eq!(
        showcase.declarative.view_model().get("status.text"),
        Some(&UiValue::Text("未找到组件 · 不存在的组件".into()))
    );
}

#[test]
fn slot_stage_fills_available_width_and_keeps_anchors_after_resize() {
    let mut showcase = UiShowcase::build();
    showcase.execute("nav-slot-layout");
    let surface = showcase
        .declarative
        .output()
        .id("slot-scene-surface")
        .unwrap();
    let corner = showcase
        .declarative
        .output()
        .id("slot-corner-tool")
        .unwrap();
    let bottom = showcase
        .declarative
        .output()
        .id("slot-bottom-tool")
        .unwrap();
    for size in [Vec2::new(1600.0, 1000.0), Vec2::new(1180.0, 720.0)] {
        showcase.declarative.runtime_mut().render(size);
        let scene = showcase.declarative.runtime().scene();
        let surface = scene.with_widget(surface, |w| w.bounds()).unwrap();
        let corner = scene.with_widget(corner, |w| w.bounds()).unwrap();
        let bottom = scene.with_widget(bottom, |w| w.bounds()).unwrap();
        assert!(
            surface.width() > 300.0,
            "stage must not collapse to the label width"
        );
        let clip = scene
            .with_widget(
                showcase
                    .declarative
                    .output()
                    .id("slot-page-scroll")
                    .unwrap(),
                |w| w.hit_test_children_clip().unwrap(),
            )
            .unwrap();
        assert!(surface.max.x <= clip.max.x && surface.min.x >= clip.min.x);
        let host_clip = scene
            .with_widget(
                showcase
                    .declarative
                    .output()
                    .id("showcase-content-host")
                    .unwrap(),
                |w| w.hit_test_children_clip().unwrap(),
            )
            .unwrap();
        assert!(
            surface.max.x <= host_clip.max.x && surface.min.x >= host_clip.min.x,
            "hidden tab labels must not widen the document host"
        );
        assert!((corner.max.x - (surface.max.x - 16.0)).abs() < 0.01);
        assert!((bottom.width() - surface.width() * 0.5).abs() < 0.01);
    }
}

#[test]
fn showcase_produces_visible_first_frame() {
    let mut showcase = UiShowcase::build();
    let mesh = showcase.declarative.runtime_mut().render(INITIAL_SIZE);
    assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
}

#[test]
fn expanded_typography_stays_inside_its_showcase_frame() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.execute("nav-foundations"));
    showcase.declarative.runtime_mut().render(INITIAL_SIZE);

    let typography = typography_id(
        showcase.declarative.runtime().scene().root(),
        "Ellipsis 将长段落",
    )
    .expect("ellipsis typography");
    showcase
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(typography, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Typography>()
                .unwrap()
                .set_expanded(true);
        });
    showcase.declarative.runtime_mut().render(INITIAL_SIZE);

    let scene = showcase.declarative.runtime().scene();
    let typography_bounds = scene
        .with_widget(typography, Widget::bounds)
        .expect("typography bounds");
    let (frame_id, frame_bounds) =
        nearest_frame(scene.root(), typography, None).expect("typography frame ancestor");
    let measured_frame = scene
        .with_widget(frame_id, |widget| {
            widget.measure(eui::LayoutConstraints::loose(Vec2::new(
                frame_bounds.width(),
                f32::INFINITY,
            )))
        })
        .expect("measured frame");
    assert!(
        typography_bounds.min.x >= frame_bounds.min.x - 0.5,
        "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
    );
    assert!(
        typography_bounds.max.x <= frame_bounds.max.x + 0.5,
        "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
    );
    assert!(
        typography_bounds.min.y >= frame_bounds.min.y - 0.5,
        "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
    );
    assert!(
        typography_bounds.max.y <= frame_bounds.max.y + 0.5,
        "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
    );
}

#[test]
fn showcase_steady_frame_reuses_the_retained_mesh() {
    let mut showcase = UiShowcase::build();
    let mut first = showcase.benchmark_frame(0.0);
    for _ in 0..120 {
        if !first.animations_active {
            break;
        }
        first = showcase.benchmark_frame(1.0 / 60.0);
    }
    assert!(!first.animations_active);
    let steady = showcase.benchmark_frame(0.0);

    assert!(!steady.mesh_changed, "timings={:?}", steady.timings);
    assert!(std::sync::Arc::ptr_eq(&first.mesh, &steady.mesh));
    assert!(steady.timings.base_mesh_reused);
    assert_eq!(steady.timings.tree_nodes_visited, 0);
    assert_eq!(steady.timings.widgets_advanced, 0);
}

#[test]
fn drawer_command_wakes_dirty_mode_and_animation_is_paint_only_after_entry_layout() {
    let mut showcase = UiShowcase::build();
    let mut settled = showcase.benchmark_frame(0.0);
    for _ in 0..120 {
        if !settled.animations_active {
            break;
        }
        settled = showcase.benchmark_frame(1.0 / 60.0);
    }
    assert!(!settled.animations_active);

    assert!(showcase.execute("drawer-right"));
    assert!(showcase.declarative.runtime().needs_frame());

    let mut previous_x = f32::INFINITY;
    let mut finished = false;
    for index in 0..20 {
        let frame = showcase.benchmark_frame(1.0 / 60.0);
        if index == 0 {
            assert_eq!(frame.timings.layout_passes, 1);
        } else {
            assert_eq!(frame.timings.layout_passes, 0);
        }
        let (open, panel_x) = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.showcase_drawer, |widget| {
                let drawer = widget.as_any().downcast_ref::<Drawer>().unwrap();
                (drawer.is_open(), drawer.panel_bounds().min.x)
            })
            .unwrap();
        assert!(open, "the opening transition must not flash closed");
        assert!(panel_x <= previous_x + 0.01);
        previous_x = panel_x;
        if !frame.animations_active {
            finished = true;
            break;
        }
    }
    assert!(finished);
    assert!(!showcase.declarative.runtime().needs_frame());
}

#[test]
fn console_toggles_and_executes_standard_frame_commands() {
    let mut showcase = UiShowcase::build();
    assert!(!showcase.console_open());
    assert!(showcase.execute("toggle-console"));
    assert!(showcase.console_open());

    assert!(showcase.submit_console("ui.frame fixed 30"));
    assert_eq!(showcase.frame_control.policy(), FramePolicy::fixed(30));
    assert!(showcase.submit_console("ui.frame max"));
    assert_eq!(showcase.frame_control.policy(), FramePolicy::Max);
    assert!(showcase.submit_console("ui.frame dirty"));
    assert_eq!(showcase.frame_control.policy(), FramePolicy::Dirty);
    assert!(
        showcase.console_session.output().any(|line| {
            line.kind == ConsoleLineKind::Success && line.text.contains("dirty")
        })
    );
}

#[test]
fn console_completion_is_filtered_and_closes_after_accept_or_submit() {
    let mut showcase = UiShowcase::build();
    showcase.with_console_drawer_mut(|drawer| drawer.set_command_text("ui.frame f"));
    showcase.refresh_console_suggestions();
    let completed = showcase
        .with_console_drawer_mut(ConsoleDrawer::accept_command_completion)
        .flatten();
    assert_eq!(completed.as_deref(), Some("ui.frame fixed 30"));

    assert!(showcase.submit_console("ui.frame fixed 30"));
    let next = showcase
        .with_console_drawer_mut(ConsoleDrawer::accept_command_completion)
        .flatten();
    assert!(next.is_none());
}

#[test]
fn host_metrics_are_published_from_real_observer_values() {
    let mut showcase = UiShowcase::build();
    let mut stats = HostFrameStats {
        frame_interval_ms: 250.0,
        cpu_frame_ms: 2.5,
        ..HostFrameStats::default()
    };
    stats.ui.draw_calls = 3;
    stats.ui.primitive_ranges = 18;
    showcase.observe_host_frame(stats);
    let snapshot = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(showcase.ids.live_stat_overlay, |widget| {
            widget
                .as_any()
                .downcast_ref::<StatOverlay>()
                .map(StatOverlay::snapshot)
        })
        .flatten()
        .unwrap();
    assert_eq!(snapshot.ui_draw_calls, 3);
    assert_eq!(snapshot.ui_primitive_ranges, 18);
}

#[test]
fn gpu_host_cache_hits_do_not_reinvalidate_vector_diagnostics() {
    let mut showcase = UiShowcase::build();
    let mut stats = HostFrameStats::default();
    stats.ui.vector.vector_preparations = 1;
    stats.ui.vector.geometry_upload_bytes = 1200;
    showcase.observe_host_frame(stats);
    assert_eq!(showcase.last_vector_gpu, [1, 1200, 0, 0, 0, 0]);
    showcase
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(showcase.ids.vector_lab, |widget| {
            widget.mark_clean()
        });
    stats.ui.vector.cache_hits += 1000;
    showcase.observe_host_frame(stats);
    assert!(
        !showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.vector_lab, |widget| widget.is_dirty())
            .unwrap()
    );
}

#[test]
fn host_metrics_publish_the_sampling_window_average() {
    let mut showcase = UiShowcase::build();
    showcase.observe_host_frame(HostFrameStats {
        frame_interval_ms: 125.0,
        cpu_frame_ms: 2.0,
        ..HostFrameStats::default()
    });
    showcase.observe_host_frame(HostFrameStats {
        frame_interval_ms: 125.0,
        cpu_frame_ms: 12.0,
        ..HostFrameStats::default()
    });

    let snapshot = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(showcase.ids.live_stat_overlay, |widget| {
            widget
                .as_any()
                .downcast_ref::<StatOverlay>()
                .map(StatOverlay::snapshot)
        })
        .flatten()
        .unwrap();
    assert_eq!(snapshot.fps, 8.0);
    assert_eq!(snapshot.cpu_frame_ms, 7.0);
}

#[test]
fn host_metric_refresh_reuses_the_static_showcase_mesh() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.execute("nav-composites"));
    let mut frame = showcase.benchmark_frame(0.0);
    for _ in 0..120 {
        if !frame.animations_active {
            break;
        }
        frame = showcase.benchmark_frame(1.0 / 60.0);
    }

    showcase.observe_host_frame(HostFrameStats {
        frame_interval_ms: 250.0,
        cpu_frame_ms: 4.0,
        ..HostFrameStats::default()
    });
    let activated = showcase.benchmark_frame(1.0 / 60.0);
    assert!(activated.mesh_changed);
    showcase.observe_host_frame(HostFrameStats {
        frame_interval_ms: 250.0,
        cpu_frame_ms: 5.0,
        ..HostFrameStats::default()
    });
    let refreshed = showcase.benchmark_frame(1.0 / 60.0);

    assert!(refreshed.mesh_changed);
    assert!(
        refreshed.timings.base_mesh_reused,
        "timings={:?}",
        refreshed.timings
    );
    assert_eq!(refreshed.timings.layout_passes, 0);
}

#[test]
fn showcase_defaults_to_event_driven_redraw() {
    let showcase = UiShowcase::build();
    assert_eq!(showcase.frame_control.policy(), FramePolicy::Dirty);
    assert_eq!(
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.live_stat_overlay, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<StatOverlay>()
                    .map(|overlay| overlay.rate_label().to_owned())
            })
            .flatten(),
        Some("Redraw Hz".to_owned())
    );
}

#[test]
fn text_input_demo_matrix_uses_real_widgets_and_theme_round_trip_keeps_values() {
    let mut showcase = UiShowcase::build();
    let toggle = showcase
        .declarative
        .output()
        .id("text-input-demo-toggle")
        .unwrap();
    assert_eq!(
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(toggle, |widget| widget.activation_focus_policy()),
        Some(eui::ActivationFocusPolicy::Preserve)
    );
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
    ] {
        showcase.set_appearance(mode, density);
        for (name, height) in [
            ("text-input-demo-small", 24.),
            ("text-input-demo-medium", 32.),
            ("text-input-demo-large", 40.),
        ] {
            let id = showcase.declarative.output().id(name).unwrap();
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                    assert_eq!(input.style().min_size.y, height, "{name}");
                    assert_eq!(
                        input.style().text_color,
                        showcase.declarative.theme().palette.text
                    );
                })
                .unwrap();
        }
        for (name, variant) in [
            ("outlined", eui::TextInputVariant::Outlined),
            ("filled", eui::TextInputVariant::Filled),
            ("borderless", eui::TextInputVariant::Borderless),
            ("underlined", eui::TextInputVariant::Underlined),
        ] {
            let id = showcase
                .declarative
                .output()
                .id(&format!("text-input-demo-{name}"))
                .unwrap();
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    assert_eq!(
                        widget
                            .as_any()
                            .downcast_ref::<eui::TextInput>()
                            .unwrap()
                            .variant(),
                        variant
                    );
                })
                .unwrap();
        }
        for name in ["text-input-demo-controlled", "text-input-demo-mirror"] {
            let id = showcase.declarative.output().id(name).unwrap();
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    assert_eq!(
                        widget
                            .as_any()
                            .downcast_ref::<eui::TextInput>()
                            .unwrap()
                            .text(),
                        "A🔥中"
                    );
                })
                .unwrap();
        }
        let id = showcase
            .declarative
            .output()
            .id("text-input-demo-password")
            .unwrap();
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                assert!(input.is_password() && input.has_password_reveal());
                assert!(widget.semantics().sensitive);
                assert!(widget.semantics().value.is_none());
            })
            .unwrap();
    }
}

#[test]
fn showcase_updates_semantic_css_in_place_for_light_comfortable_appearance() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.set_appearance(ThemeMode::Light, ThemeDensity::Comfortable));

    let theme = showcase.declarative.theme();
    assert_eq!(theme.mode, ThemeMode::Light);
    assert_eq!(theme.density, ThemeDensity::Comfortable);
    assert_eq!(theme.metrics.control_height, 36.0);
    let canvas = showcase
        .declarative
        .runtime()
        .scene()
        .root()
        .as_any()
        .downcast_ref::<FrameContainer>()
        .and_then(|root| root.frame().fill());
    assert_eq!(canvas, Some(theme.palette.canvas));
    assert_eq!(
        showcase.declarative.view_model().get("runtime.appearance"),
        Some(&UiValue::Text("Light / Comfortable".into()))
    );
}

#[test]
fn appearance_change_preserves_retina_font_scale_and_widget_identity() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.declarative.runtime_mut().set_scale_factor(2.0));
    let root_id = showcase.declarative.runtime().scene().root().id();
    let font_identity = showcase
        .declarative
        .runtime()
        .font_atlas()
        .borrow()
        .texture_version()
        .identity;

    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Light] {
        assert!(showcase.set_appearance(mode, ThemeDensity::Compact));
        assert_eq!(showcase.declarative.runtime().scene().root().id(), root_id);
        assert_eq!(
            showcase
                .declarative
                .runtime()
                .font_atlas()
                .borrow()
                .texture_version()
                .identity,
            font_identity
        );
        assert_eq!(
            showcase
                .declarative
                .runtime()
                .font_atlas()
                .borrow()
                .scale_factor(),
            2.0
        );
    }
}

#[test]
fn theme_round_trip_keeps_search_text_and_resolves_its_color() {
    let mut showcase = UiShowcase::build();
    let id = showcase.declarative.output().id("global-search").unwrap();
    showcase.set_model_text("filters.query", "abc");
    showcase.declarative.apply_bindings();
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        showcase.set_appearance(mode, ThemeDensity::Compact);
        showcase
            .declarative
            .runtime_mut()
            .update(Vec2::new(1280.0, 720.0));
        let theme = showcase.declarative.theme();
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                assert_eq!(input.text(), "abc");
                assert_eq!(input.style().text_color, theme.palette.text);
            })
            .unwrap();
    }
}

#[test]
fn showcase_commands_open_overlays_and_reflow_dynamic_container() {
    let mut showcase = UiShowcase::build();

    assert!(showcase.execute("feedback-open-popover"));
    assert!(
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.feedback_overlay_stage, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FeedbackOverlayStage>()
                    .is_some_and(FeedbackOverlayStage::popover_visible)
            })
            .unwrap_or(false)
    );

    for (command, placement) in [
        ("drawer-left", DrawerPlacement::Left),
        ("drawer-right", DrawerPlacement::Right),
        ("drawer-top", DrawerPlacement::Top),
        ("drawer-bottom", DrawerPlacement::Bottom),
    ] {
        assert!(showcase.execute(command));
        assert!(
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(showcase.ids.showcase_drawer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Drawer>()
                        .is_some_and(|drawer| {
                            drawer.is_open() && drawer.placement() == placement
                        })
                })
                .unwrap_or(false)
        );
    }
    assert!(showcase.execute("drawer-close"));

    assert!(showcase.execute("layout-add-item"));
    let child_count = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(showcase.ids.dynamic_wrap_preview, |widget| {
            widget
                .as_any()
                .downcast_ref::<WrapBox>()
                .map(|wrap| wrap.children().len())
        })
        .flatten()
        .unwrap();
    assert_eq!(child_count, 7);
    assert_eq!(
        showcase.declarative.view_model().get("layout.item-count"),
        Some(&UiValue::Text("7 items".into()))
    );

    assert!(showcase.execute("layout-remove-item"));
    assert!(showcase.execute("layout-open-window"));
    assert!(
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.floating_window_stage, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingWindowStage>()
                    .is_some_and(FloatingWindowStage::window_is_open)
            })
            .unwrap_or(false)
    );
}
#[test]
fn data_entry_slider_bindings_keep_live_leases_and_cancel_the_shared_model() {
    use input::{UiInputCollector, UiInputKey};
    let mut app = UiShowcase::build();
    assert!(app.navigate(4, "Data Entry"));
    let size = INITIAL_SIZE;
    let mut input = UiInputCollector::default();
    let drive = |app: &mut UiShowcase, input: &mut UiInputCollector| {
        let frame = EuiApplication::update(app, &input.next_frame_with_delta(None, 0.0), size);
        EuiApplication::process_frame(app, frame.clone(), size);
        frame
    };
    drive(&mut app, &mut input);
    let scalar = app.declarative.output().id("slider-demo-bound").unwrap();
    let number = app.declarative.output().id("slider-demo-input").unwrap();
    let range = app.declarative.output().id("slider-demo-range").unwrap();
    let point = |app: &UiShowcase, id, fraction| {
        let scene = app.declarative.runtime().scene();
        // Semantic bounds include every ancestor's scroll translation.
        let b = scene.semantics_tree().unwrap().find(id).unwrap().bounds;
        let point = scene
            .with_widget(id, |w| {
                let slider = w.as_any().downcast_ref::<eui::Slider>().unwrap();
                Vec2::new(
                    b.min.x
                        + slider.style().padding.x
                        + (b.width() - 2.0 * slider.style().padding.x) * fraction,
                    (b.min.y + b.max.y) * 0.5,
                )
            })
            .unwrap();
        assert_eq!(scene.hit_test_widget(point), Some(id));
        point
    };
    let bounds = |app: &UiShowcase, id| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| w.bounds())
            .unwrap()
    };
    let scroll_into_view = |app: &mut UiShowcase, input: &mut UiInputCollector, id| {
        app.declarative
            .runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: id,
                action: eui::SemanticsAction::ScrollIntoView,
            });
        let scrolled = drive(app, input);
        assert!(
            scrolled.actions.is_empty(),
            "scrolling must not edit a value"
        );
    };
    scroll_into_view(&mut app, &mut input, scalar);
    let original_bounds = [bounds(&app, scalar), bounds(&app, number)];
    input.pointer_moved(point(&app, scalar, 0.35));
    input.primary_pressed();
    let begin = drive(&mut app, &mut input);
    assert_eq!(
        begin
            .actions
            .iter()
            .filter(|a| a.source == scalar && a.kind == UiActionKind::EditStarted)
            .count(),
        1
    );
    for fraction in [0.45, 0.55] {
        input.pointer_moved(point(&app, scalar, fraction));
        let moved = drive(&mut app, &mut input);
        let expected = f64::from((fraction * 100.0).round());
        assert_eq!(
            app.declarative.view_model()["demo.slider-value"],
            UiValue::Number(expected)
        );
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(number, |w| w
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value())
                .unwrap(),
            expected
        );
        assert_eq!(
            app.declarative.output().id("slider-demo-input"),
            Some(number)
        );
        assert_eq!(
            [bounds(&app, scalar), bounds(&app, number)],
            original_bounds
        );
        assert_eq!(
            moved.timings.layout_passes, 0,
            "scalar binding updates should stay paint-only"
        );
        assert!(!moved.actions.iter().any(|a| a.source == scalar
            && matches!(
                a.kind,
                UiActionKind::EditStarted | UiActionKind::EditCancelled
            )));
    }
    input.key_input(UiInputKey::Escape, true, false);
    drive(&mut app, &mut input);
    assert_eq!(
        app.declarative.view_model()["demo.slider-value"],
        UiValue::Number(35.0)
    );
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(number, |w| w
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .value())
            .unwrap(),
        35.0
    );
    input.primary_released();
    drive(&mut app, &mut input);
    scroll_into_view(&mut app, &mut input, range);
    input.pointer_moved(point(&app, range, 0.2));
    input.primary_pressed();
    let begin = drive(&mut app, &mut input);
    assert_eq!(
        begin
            .actions
            .iter()
            .filter(|a| a.source == range && a.kind == UiActionKind::EditStarted)
            .count(),
        1
    );
    for fraction in [0.3, 0.4] {
        input.pointer_moved(point(&app, range, fraction));
        let moved = drive(&mut app, &mut input);
        assert_eq!(
            app.declarative.view_model()["demo.slider-range"],
            UiValue::Range {
                start: f64::from((fraction * 100.0).round()),
                end: 80.0
            }
        );
        assert_eq!(
            app.declarative.output().id("slider-demo-range"),
            Some(range)
        );
        assert!(!moved.actions.iter().any(|a| a.source == range
            && matches!(
                a.kind,
                UiActionKind::EditStarted | UiActionKind::EditCancelled
            )));
    }
    input.key_input(UiInputKey::Escape, true, false);
    drive(&mut app, &mut input);
    assert_eq!(
        app.declarative.view_model()["demo.slider-range"],
        UiValue::Range {
            start: 20.0,
            end: 80.0
        }
    );
}
