//! IconLab 单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Panel, PointerState, UiInput, UiScene, VBox};

    fn lab() -> IconLab {
        let mut registry = IconRegistry::default();
        registry
            .register_pack(cell_icons::builtin::pack().unwrap())
            .unwrap();
        registry
            .register_pack(cell_icons::fixtures::pack().unwrap())
            .unwrap();
        IconLab::new(eui::IconResourceContext::shared(registry))
    }

    fn input_id(widget: &dyn Widget, text: &str) -> Option<WidgetId> {
        if let Some(input) = widget.as_any().downcast_ref::<TextInput>() {
            return (input.text() == text).then(|| input.id());
        }
        let mut result = None;
        widget.visit_all_children(&mut |child| {
            if result.is_none() {
                result = input_id(child, text);
            }
        });
        result
    }

    #[test]
    fn catalog_search_preserves_widget_identity_and_separates_test_assets() {
        let mut lab = lab();
        assert_eq!(
            lab.catalog.len(),
            cell_icons::builtin::pack().unwrap().icons.len()
                + cell_icons::fixtures::pack().unwrap().icons.len()
        );
        let ids: Vec<_> = lab.catalog.iter().map(|i| i.button.id()).collect();
        lab.search.set_text("test/");
        let action = UiAction::new(lab.search.id(), UiActionKind::ValueChanged);
        assert!(lab.handle_actions(&[action]));
        assert_eq!(lab.visible.len(), 3);
        assert!(
            lab.visible.iter().all(|i| lab.catalog[*i]
                .descriptor
                .key
                .as_str()
                .starts_with("test/"))
        );
        assert_eq!(
            ids,
            lab.catalog
                .iter()
                .map(|i| i.button.id())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn all_three_workbench_destinations_keep_the_same_input_and_icon() {
        let mut lab = lab();
        let expected = input_id(&lab.workbench, "移动后保留这段输入").unwrap();
        for destination in [Slot::Secondary, Slot::Panel, Slot::Primary] {
            lab.move_fixture(destination);
            assert_eq!(
                input_id(host(&lab.workbench, destination), "移动后保留这段输入"),
                Some(expected)
            );
            let page = host(&lab.workbench, destination)
                .pages()
                .iter()
                .find(|p| p.key == "moving")
                .unwrap();
            assert_eq!(
                page.icon.as_ref().and_then(ActivityIcon::icon_ref),
                Some(&COLOR)
            );
        }
    }

    #[test]
    fn invalid_replacement_and_budget_errors_preserve_shared_registry() {
        let mut lab = lab();
        let registry = lab.resources.borrow().registry();
        let before = registry.borrow().revision();
        let source = registry.borrow().get(&LIVE).unwrap().source.bytes.clone();
        lab.run_scenario(Scenario::Invalid);
        lab.run_scenario(Scenario::Budget);
        assert_eq!(registry.borrow().revision(), before);
        assert_eq!(registry.borrow().get(&LIVE).unwrap().source.bytes, source);
        lab.run_scenario(Scenario::Replace);
        assert!(registry.borrow().revision() > before);
        assert_eq!(lab.selected.as_ref(), Some(&LIVE));
    }

    #[test]
    fn dpi_theme_and_copy_keep_draft_state_and_use_real_resource_keys() {
        let mut lab = lab();
        lab.search.set_text("pending query");
        lab.set_size(IconSize::Xl);
        lab.set_dpr(2.0);
        lab.apply_theme(&Theme::light());
        assert_eq!(lab.search.text(), "pending query");
        assert!(
            lab.labels[META]
                .text()
                .contains("DPR 2.00 = 64 physical px")
        );
        lab.queue_copy(2);
        assert_eq!(
            lab.take_copy_text().as_deref(),
            Some("<Icon icon-ref=\"cell/actions/save\" size=\"32\" />")
        );
        assert!(lab.take_copy_text().is_none());
    }

    #[test]
    fn natural_height_contains_final_controls_at_target_width() {
        let mut lab = lab();
        let measured = lab.measure(LayoutConstraints::loose(Vec2::new(950.0, f32::INFINITY)));
        lab.layout(Vec2::ZERO, measured);
        assert!(lab.refresh.bounds().max.y <= lab.bounds().max.y);
        assert!(lab.repeat.bounds().max.y <= lab.bounds().max.y);
        assert!(lab.workbench.bounds().max.x <= lab.bounds().max.x);
    }

    #[test]
    fn menu_popup_and_collapse_preserve_draft_and_final_controls_across_themes() {
        let mut lab = lab();
        let lab_id = lab.id();
        let draft = lab.collapse.items_mut()[0]
            .content_mut()
            .as_any_mut()
            .downcast_mut::<TextInput>()
            .unwrap();
        draft.set_text("折叠后保留草稿");
        let draft_id = draft.id();
        let resources = lab.resources.clone();
        let mut scene = UiScene::new(lab);
        scene.set_icon_resources(resources.clone());
        let viewport = Vec2::new(950.0, 2000.0);
        for theme in [Theme::dark(), Theme::light()] {
            scene.set_theme(theme.with_reduced_motion(true)).unwrap();
            for expanded in [false, true] {
                scene
                    .with_widget_mut(lab_id, |widget| {
                        let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                        lab.collapse.set_expanded("svg", expanded);
                        lab.collapse.set_expanded("png", expanded);
                        lab.menu.set_open("resources", expanded);
                    })
                    .unwrap();
                scene.update(
                    viewport,
                    UiInput {
                        delta_seconds: 1.0,
                        ..UiInput::default()
                    },
                );
                scene.render(viewport);
                scene
                    .with_widget(lab_id, |widget| {
                        let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                        assert_eq!(input_id(&lab.collapse, "折叠后保留草稿"), Some(draft_id));
                        assert_eq!(lab.collapse.items()[0].icon_ref(), Some(&SAVE));
                        assert_eq!(lab.collapse.items()[1].icon_ref(), Some(&BITMAP));
                        assert_eq!(lab.menu.popup_bounds().is_some(), expanded);
                        if let Some(popup) = lab.menu.popup_bounds() {
                            assert!(popup.width() > 0.0 && popup.height() > 0.0);
                        }
                        assert!(
                            lab.collapse.bounds().max.y <= lab.labels[WORKSPACE].bounds().min.y
                        );
                        assert!(lab.collapse.preferred_size().y <= MENU_COLLAPSE_HEIGHT - 40.0);
                        assert!(lab.repeat.bounds().max.y <= lab.bounds().max.y);
                    })
                    .unwrap();
            }
        }
        assert_eq!(resources.borrow().stats().failures, 0);
    }

    fn find_id(widget: &dyn Widget, predicate: &dyn Fn(&dyn Widget) -> bool) -> Option<WidgetId> {
        if predicate(widget) {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = find_id(child, predicate);
            }
        });
        found
    }

    #[derive(Debug)]
    struct HitAncestor {
        id: WidgetId,
        kind: &'static str,
        bounds: Rect,
        clip: Option<Rect>,
    }

    /// Match the scene's retained child translation, including every scroll
    /// ancestor. Local widget bounds alone do not describe screen hit geometry.
    fn hit_ancestry(
        widget: &dyn Widget,
        target: WidgetId,
        translation: Vec2,
    ) -> Option<Vec<HitAncestor>> {
        let translate =
            |rect: Rect| Rect::from_min_max(rect.min + translation, rect.max + translation);
        let current = HitAncestor {
            id: widget.id(),
            kind: widget.type_name(),
            bounds: translate(widget.bounds()),
            clip: widget.hit_test_children_clip().map(translate),
        };
        if widget.id() == target {
            return Some(vec![current]);
        }
        let mut found = None;
        widget.visit_children(&mut |child| {
            if found.is_none() {
                found = hit_ancestry(child, target, translation + widget.children_translation());
            }
        });
        found.map(|mut path| {
            path.insert(0, current);
            path
        })
    }

    fn contains(rect: Rect, point: Vec2) -> bool {
        point.x >= rect.min.x
            && point.x <= rect.max.x
            && point.y >= rect.min.y
            && point.y <= rect.max.y
    }

    fn font_gate_diagnostics(scene: &UiScene, phase: &str, frame: Option<&eui::UiFrame>) {
        let font = scene.font_atlas();
        let font = font.borrow();
        let version = font.texture_version();
        eprintln!(
            "ICON_FONT_GATE {}",
            serde_json::json!({"phase":phase,
            "last_error":format!("{:?}",font.last_error()),
            "font_qualification":{"atlas_identity":version.identity.to_string(),"generation":version.generation,
                "content_epoch":version.content_epoch,"revision":version.revision,"dpr":font.scale_factor(),
                "registered_faces":font.font_manager().database().len(),
                "primary":format!("{:?}",font.font_manager().resolve_font(&eui::FontRequest::default())),
                "measurement_stamp":"crate-private; public texture/catalog/DPR diagnostics above"},
            "atlas_dimensions":font.texture_dimensions(),"atlas_bytes":font.texture_data().len(),
            "rasterizations":font.glyph_rasterizations(),"logical_cache":font.text_layout_cache_stats(),
            "logical_cache_memory":font.text_layout_cache_memory(),
            "backend_cache":format!("{:?}",font.font_manager().backend_cache_stats()),
            "window_focused":scene.is_window_focused(),"focus_generation":scene.focus_generation(),
            "focused_widget":format!("{:?}",scene.focused_widget()),"overlays":format!("{:?}",scene.overlay_manager().entries()),
            "frame":frame.map(|frame|serde_json::json!({"actions":frame.actions.len(),"events":frame.ui_events.len(),
                "mesh_vertices":frame.mesh.vertices.len(),"mesh_glyphs":frame.mesh.glyphs.len(),
                "mesh_changed":frame.mesh_changed,"timings":format!("{:?}",frame.timings)}))})
        );
    }

    fn click_scene_button(scene: &mut UiScene, viewport: Vec2, lab_id: WidgetId, button: WidgetId) {
        font_gate_diagnostics(scene, "click_before_render", None);
        scene.render(viewport);
        font_gate_diagnostics(scene, "click_after_render", None);
        let path = hit_ancestry(scene.root(), button, Vec2::ZERO)
            .expect("the final button must belong to the active child tree");
        let rect = path.last().unwrap().bounds;
        let position = (rect.min + rect.max) * 0.5;
        assert!(contains(Rect::from_min_max(Vec2::ZERO, viewport), position));
        for (index, ancestor) in path.iter().enumerate() {
            assert!(
                contains(ancestor.bounds, position),
                "{} bounds exclude final button at {position:?}; path={path:#?}",
                ancestor.kind
            );
            if index + 1 < path.len() {
                assert!(
                    ancestor.clip.is_none_or(|clip| contains(clip, position)),
                    "{} clip excludes final button at {position:?}; path={path:#?}",
                    ancestor.kind
                );
            }
        }
        let mut activated = false;
        let mut handled = false;
        let mut records = Vec::new();
        for pressed in [true, false] {
            let frame = scene.update(
                viewport,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed,
                        released: !pressed,
                    }),
                    pointer_pressed: pressed,
                    ..UiInput::default()
                },
            );
            font_gate_diagnostics(
                scene,
                if pressed { "click_down" } else { "click_up" },
                Some(&frame),
            );
            activated |= frame
                .actions
                .iter()
                .any(|action| action.source == button && action.kind == UiActionKind::Activated);
            records.extend(frame.ui_events);
            // Keep the same action-to-model callback boundary as UiShowcase.
            if !frame.actions.is_empty() {
                handled |= scene
                    .with_widget_mut(lab_id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<IconLab>()
                            .unwrap()
                            .handle_actions(&frame.actions)
                    })
                    .unwrap();
            }
            scene.render(viewport);
        }
        assert!(
            activated,
            "no Activated action at {position:?}; path={path:#?}; events={records:#?}"
        );
        assert!(handled, "IconLab did not handle its final button action");
    }

    fn exercise_scrolled_final_buttons(scene: &mut UiScene, viewport: Vec2, lab_id: WidgetId) {
        scene.set_scale_factor(2.0);
        let (resources, refresh, repeat) =
            scene
                .with_widget_mut(lab_id, |widget| {
                    let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                    lab.set_dpr(2.0);
                    lab.search.set_text("sample");
                    assert!(lab.handle_actions(&[UiAction::new(
                        lab.search.id(),
                        UiActionKind::ValueChanged
                    )]));
                    assert_eq!(lab.visible.len(), 3);
                    lab.run_scenario(Scenario::Missing);
                    (lab.resources.clone(), lab.refresh.id(), lab.repeat.id())
                })
                .unwrap();
        scene.set_icon_resources(resources.clone());
        scene.render(viewport);
        let path = hit_ancestry(scene.root(), lab_id, Vec2::ZERO).unwrap();
        let panel_id = path
            .iter()
            .rev()
            .find(|ancestor| {
                scene
                    .with_widget(ancestor.id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Panel>()
                            .is_some_and(|panel| panel.vertical_scroll_range() > 0.0)
                    })
                    .unwrap()
            })
            .unwrap_or_else(|| panic!("the lab needs an outer scrolling Panel; path={path:#?}"))
            .id;
        scene
            .with_widget_mut(panel_id, |widget| {
                let panel = widget.as_any_mut().downcast_mut::<Panel>().unwrap();
                assert!(panel.vertical_scroll_range() > 0.0);
                panel.set_vertical_scroll_offset(panel.vertical_scroll_range());
            })
            .unwrap();
        scene.render(viewport);
        let failures = resources.borrow().stats().failures;
        assert!(
            failures > 0,
            "the missing icon request must have been prepared"
        );
        click_scene_button(scene, viewport, lab_id, refresh);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(
                    lab.labels[STATS]
                        .text()
                        .contains(&format!("失败 {failures}"))
                );
            })
            .unwrap();
        scene
            .with_widget_mut(lab_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<IconLab>()
                    .unwrap()
                    .select(Some(SAVE));
            })
            .unwrap();
        click_scene_button(scene, viewport, lab_id, repeat);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(lab.labels[STATUS].text().contains("1000"));
            })
            .unwrap();
    }

    #[test]
    fn final_buttons_activate_through_scrolled_panel_and_vbox_at_dpr_two() {
        let lab = lab();
        let lab_id = lab.id();
        let mut page = VBox::new();
        page.set_padding(Vec2::new(28.0, 26.0));
        page.set_spacing(14.0);
        page.push(Label::new("ICON RESOURCES · SVG / PNG"));
        page.push(Label::new("图标资源"));
        page.push(Label::new("分类管理、稳定引用与真实控件验证。"));
        page.push(lab);
        let mut panel = Panel::new();
        panel.set_padding(0.0);
        panel.set_spacing(0.0);
        panel.push(page);
        let mut scene = UiScene::new(panel);
        exercise_scrolled_final_buttons(&mut scene, Vec2::new(950.0, 740.0), lab_id);
    }

    fn configure_showcase_icons(showcase: &mut crate::ui::UiShowcase, viewport: Vec2) -> WidgetId {
        use eui_winit::EuiApplication;
        let scene = showcase.runtime_mut().scene_mut();
        let root_size =
            find_id(scene.root(), &|widget| widget.as_any().is::<eui::SizeBox>()).unwrap();
        scene
            .with_widget_mut(root_size, |widget| {
                let root = widget.as_any_mut().downcast_mut::<eui::SizeBox>().unwrap();
                root.set_width(Some(viewport.x));
                root.set_height(Some(viewport.y));
            })
            .unwrap();
        let tabs_id = find_id(scene.root(), &|widget| {
            widget
                .as_any()
                .downcast_ref::<TabView>()
                .is_some_and(|tabs| tabs.pages().iter().any(|page| page.title() == "图标资源"))
        })
        .unwrap();
        scene
            .with_widget_mut(tabs_id, |widget| {
                let tabs = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
                let page_id = tabs
                    .pages()
                    .iter()
                    .find(|page| page.title() == "图标资源")
                    .unwrap()
                    .id();
                tabs.set_active(page_id);
            })
            .unwrap();
        find_id(scene.root(), &|widget| widget.as_any().is::<IconLab>()).unwrap()
    }

    #[test]
    fn final_buttons_activate_in_full_showcase_at_reported_web_viewport() {
        use eui_winit::EuiApplication;
        let mut showcase = crate::ui::UiShowcase::new();
        let viewport = Vec2::new(1710.0, 952.0);
        let lab_id = configure_showcase_icons(&mut showcase, viewport);
        let scene = showcase.runtime_mut().scene_mut();
        exercise_scrolled_final_buttons(scene, viewport, lab_id);
    }

    #[test]
    fn moved_panel_tab_preserves_primary_on_idle_hover_and_first_ordered_drag() {
        use eui_winit::EuiApplication;
        use input::UiInputCollector;

        let mut showcase = crate::ui::UiShowcase::new();
        let viewport = Vec2::new(1710.0, 952.0);
        let lab_id = configure_showcase_icons(&mut showcase, viewport);
        let runtime = showcase.runtime_mut();
        runtime.set_scale_factor(2.0);
        let (workbench_id, input_id_before) = runtime
            .scene_mut()
            .with_widget_mut(lab_id, |widget| {
                let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                lab.set_dpr(2.0);
                lab.search.set_text("sample");
                lab.filter_catalog();
                assert_eq!(lab.visible.len(), 3);
                let input = input_id(&lab.workbench, "移动后保留这段输入").unwrap();
                lab.move_fixture(Slot::Panel);
                assert!(lab.workbench.layout_state().primary_side_bar_visible);
                (lab.workbench.id(), input)
            })
            .unwrap();
        runtime.render(viewport);
        font_gate_diagnostics(runtime.scene(), "drag_initial_render", None);
        let scene = runtime.scene_mut();
        let path = hit_ancestry(scene.root(), lab_id, Vec2::ZERO).unwrap();
        let panel_id = path
            .iter()
            .rev()
            .find(|ancestor| {
                scene
                    .with_widget(ancestor.id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Panel>()
                            .is_some_and(|panel| panel.vertical_scroll_range() > 0.0)
                    })
                    .unwrap()
            })
            .unwrap()
            .id;
        scene
            .with_widget_mut(panel_id, |widget| {
                let panel = widget.as_any_mut().downcast_mut::<Panel>().unwrap();
                panel.set_vertical_scroll_offset(panel.vertical_scroll_range());
            })
            .unwrap();
        scene.render(viewport);

        font_gate_diagnostics(scene, "drag_after_scroll_render", None);

        let (source, target, local_source, tab_id) = scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                let workbench_screen = hit_ancestry(scene.root(), workbench_id, Vec2::ZERO)
                    .unwrap()
                    .last()
                    .unwrap()
                    .bounds;
                let translation = workbench_screen.min - lab.workbench.bounds().min;
                let source = host(&lab.workbench, Slot::Panel)
                    .page_tab_bounds("moving")
                    .unwrap();
                let target = host(&lab.workbench, Slot::Secondary).tab_bar_bounds();
                let local_source = (source.min + source.max) * 0.5;
                (
                    local_source + translation,
                    (target.min + target.max) * 0.5 + translation,
                    local_source,
                    host(&lab.workbench, Slot::Panel).tab_id(),
                )
            })
            .unwrap();
        assert!(contains(Rect::from_min_max(Vec2::ZERO, viewport), source));
        assert!(contains(Rect::from_min_max(Vec2::ZERO, viewport), target));
        let mut collector = UiInputCollector::default();
        for (stage, cursor) in [("idle", None), ("hover", Some(source))] {
            if let Some(position) = cursor {
                collector.pointer_moved(position);
            }
            let frame =
                runtime.update_with_input(viewport, &collector.next_frame_with_delta(cursor, 0.0));
            font_gate_diagnostics(runtime.scene(), stage, Some(&frame));
            runtime.scene().with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                let activity = lab.workbench.activity_bar().unwrap().as_any()
                    .downcast_ref::<ActivityBar>().unwrap();
                assert!(lab.workbench.layout_state().primary_side_bar_visible,
                    "Primary unexpectedly collapsed during {stage}; activity visible={} active={:?}; events={:#?}",
                    activity.sidebar_visible(), activity.active_key(), frame.ui_events);
            }).unwrap();
        }
        collector.primary_pressed();
        let down = runtime.update_with_input(
            viewport,
            &collector.next_frame_with_delta(Some(source), 0.0),
        );
        font_gate_diagnostics(runtime.scene(), "ordered_drag_down", Some(&down));
        assert!(down.ui_events.iter().any(|record| record.event.target == tab_id
            && matches!(record.event.kind, eui::UiEventKind::Pointer(pointer)
                if pointer.kind == eui::PointerEventKind::Down && pointer.position == local_source)),
            "Down must target the actual moved Panel tab; events={:#?}", down.ui_events);
        collector.pointer_moved(source + Vec2::new(15.0, -12.0));
        collector.pointer_moved(target);
        let moving = runtime.update_with_input(
            viewport,
            &collector.next_frame_with_delta(Some(target), 0.0),
        );
        assert!(
            runtime
                .scene()
                .overlay_manager()
                .entries()
                .iter()
                .any(|entry| {
                    entry.owner == workbench_id && entry.kind == eui::OverlayKind::DragPreview
                }),
            "the first ordered move must produce a ghost; events={:#?}",
            moving.ui_events
        );
        collector.primary_released();
        let released = runtime.update_with_input(
            viewport,
            &collector.next_frame_with_delta(Some(target), 0.0),
        );
        assert!(
            released
                .actions
                .iter()
                .any(|action| action.source == workbench_id && action.kind == UiActionKind::Moved),
            "release actions={:?}",
            released.actions
        );
        runtime
            .scene()
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(lab.workbench.layout_state().primary_side_bar_visible);
                assert!(
                    !host(&lab.workbench, Slot::Panel)
                        .pages()
                        .iter()
                        .any(|page| page.key == "moving")
                );
                let secondary = host(&lab.workbench, Slot::Secondary);
                let page = secondary
                    .pages()
                    .iter()
                    .find(|page| page.key == "moving")
                    .unwrap();
                assert!(
                    matches!(page.icon.as_ref(), Some(ActivityIcon::Ref(icon)) if *icon == COLOR)
                );
                assert_eq!(
                    input_id(secondary, "移动后保留这段输入"),
                    Some(input_id_before)
                );
            })
            .unwrap();
    }
    #[test]
    fn menu_gallery_button_filters_nine_real_icons_and_keeps_size_selection_and_copy_actions() {
        let mut lab = lab();
        lab.search.set_text("no-such-icon-before-menu-gallery");
        lab.filter_catalog();
        assert!(lab.visible.is_empty());
        let lab_id = lab.id();
        let quick = lab.menu_gallery.id();
        let viewport = Vec2::new(1200., 1000.);
        let mut scene = UiScene::new(lab);
        click_scene_button(&mut scene, viewport, lab_id, quick);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(lab.search.text().is_empty());
                assert_eq!(lab.category.value(), Some("menu"));
                assert_eq!(lab.visible.len(), 9);
                assert!(lab.visible.iter().all(|index| {
                    lab.catalog[*index]
                        .descriptor
                        .key
                        .as_str()
                        .starts_with("cell/menu/")
                }));
                assert_eq!(lab.size, IconSize::Lg);
                assert_eq!(lab.size.pixels(), 24);
                assert_eq!(
                    lab.selected.as_ref(),
                    Some(&cell_icons::builtin::menu::GRID_2X2)
                );
            })
            .unwrap();
        let long_key = cell_icons::builtin::menu::MAGNIFYING_GLASS_CHART;
        let catalog_button = scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                lab.catalog
                    .iter()
                    .find(|item| item.descriptor.key.as_str() == long_key.as_str())
                    .unwrap()
                    .button
                    .id()
            })
            .unwrap();
        click_scene_button(&mut scene, viewport, lab_id, catalog_button);
        for size in SIZES {
            let button = scene
                .with_widget(lab_id, |widget| {
                    let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                    lab.size_buttons
                        .iter()
                        .find(|(value, _)| *value == size)
                        .unwrap()
                        .1
                        .id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, button);
            scene
                .with_widget(lab_id, |widget| {
                    let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                    assert_eq!(lab.visible.len(), 9);
                    assert_eq!(lab.size, size);
                    assert_eq!(lab.selected.as_ref(), Some(&long_key));
                    assert!(
                        lab.labels[KEY].text().contains(long_key.as_str()),
                        "details must show the complete key rather than the shortened catalog label"
                    );
                })
                .unwrap();
            for index in 0..3 {
                let copy = scene
                    .with_widget(lab_id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<IconLab>()
                            .unwrap()
                            .copy_buttons[index]
                            .id()
                    })
                    .unwrap();
                click_scene_button(&mut scene, viewport, lab_id, copy);
                scene.with_widget_mut(lab_id, |widget| {
                    let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                    let expected = match index {
                        0 => long_key.to_string(),
                        1 => format!("Icon::from_ref(IconRef::from_static(\"{long_key}\")).size(IconSize::{size:?})"),
                        _ => format!("<Icon icon-ref=\"{long_key}\" size=\"{}\" />", size.pixels()),
                    };
                    assert_eq!(lab.take_copy_text(), Some(expected));
                    assert!(lab.take_copy_text().is_none(), "the host clipboard request is consumed exactly once");
                }).unwrap();
            }
        }
    }
    #[test]
    fn function_gallery_filters_four_canonical_icons_and_copies_real_size_selections() {
        use cell_icons::builtin::editor as icons;
        let expected = [
            icons::FUNCTION,
            icons::FUNCTION_PURE,
            icons::FUNCTION_ASYNC,
            icons::INSTANCE_VARIABLE,
        ];
        let mut lab = lab();
        lab.search.set_text("not-a-function-icon");
        lab.category.set_value(Some("menu"));
        lab.filter_catalog();
        assert!(lab.visible.is_empty());
        let lab_id = lab.id();
        let button = lab.function_gallery.id();
        let viewport = Vec2::new(1200., 1000.);
        let mut scene = UiScene::new(lab);
        click_scene_button(&mut scene, viewport, lab_id, button);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert_eq!(lab.visible.len(), 4);
                let actual: BTreeSet<_> = lab
                    .visible
                    .iter()
                    .map(|index| lab.catalog[*index].descriptor.key.clone())
                    .collect();
                assert_eq!(actual, expected.iter().cloned().collect());
                assert_eq!(lab.size, IconSize::Lg);
                assert_eq!(lab.selected.as_ref(), Some(&icons::FUNCTION));
                assert_eq!(lab.category.value(), Some(""));
            })
            .unwrap();
        for (key, size) in expected.into_iter().zip(SIZES) {
            let select = scene
                .with_widget(lab_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<IconLab>()
                        .unwrap()
                        .catalog
                        .iter()
                        .find(|item| item.descriptor.key == key)
                        .unwrap()
                        .button
                        .id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, select);
            let resize = scene
                .with_widget(lab_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<IconLab>()
                        .unwrap()
                        .size_buttons
                        .iter()
                        .find(|(candidate, _)| *candidate == size)
                        .unwrap()
                        .1
                        .id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, resize);
            let copy = scene
                .with_widget(lab_id, |widget| {
                    let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                    assert_eq!(lab.visible.len(), 4);
                    assert_eq!(lab.size, size);
                    assert_eq!(lab.selected.as_ref(), Some(&key));
                    assert!(lab.labels[KEY].text().contains(key.as_str()));
                    lab.copy_buttons[2].id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, copy);
            scene
                .with_widget_mut(lab_id, |widget| {
                    let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                    assert_eq!(
                        lab.take_copy_text(),
                        Some(format!(
                            "<Icon icon-ref=\"{key}\" size=\"{}\" />",
                            size.pixels()
                        ))
                    );
                    assert!(lab.take_copy_text().is_none());
                })
                .unwrap();
        }
    }
}
