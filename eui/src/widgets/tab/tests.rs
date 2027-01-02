//! TabView 单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{BoundedSemanticsWidget, WidgetSurface};
    use crate::widgets::Label;

    use super::*;

    #[test]
    fn capped_title_preserves_scene_identity_icon_and_close_target() {
        let title = "世界场景包含很多中文字符和一段很长的场景名称.scene";
        let mut tabs = TabView::with_style(TabStyle {
            tab_max_width: Some(180.0),
            ..TabStyle::default()
        });
        let mut page = TabPage::new(title, Label::new("scene"))
            .with_key("scene-identity")
            .with_icon(IconRef::from_static("test/scene"));
        page.set_closable(true);
        let id = tabs.push_page(page);
        tabs.layout(Vec2::ZERO, Vec2::new(600.0, 300.0));
        let layout = &tabs.layouts[0];
        assert_eq!(layout.bounds.width(), 180.0);
        assert!(layout.display_title.ends_with('…'));
        assert!(
            estimate_text_size(&layout.display_title, tabs.style.font_size).x
                <= layout.text_clip.width()
        );
        assert_eq!(tabs.pages()[0].title(), title);
        assert_eq!(
            tabs.semantics_children()[0].semantics.label.as_deref(),
            Some(title)
        );
        assert_eq!(tabs.active_key(), Some("scene-identity"));
        assert!(layout.icon_rect.is_some());
        let close = layout.close_rect.unwrap();
        assert_eq!(
            tabs.close_button_at((close.min + close.max) * 0.5),
            Some(id)
        );
        assert!(layout.text_clip.max.x <= close.min.x);
    }

    #[test]
    fn title_width_limit_preserves_short_names_and_default_widths() {
        assert_eq!(ellipsize_tab_title("Main.scene", 14.0, 180.0), "Main.scene");
        assert_eq!(ellipsize_tab_title("中文", 14.0, 0.0), "");
        let mut tabs = TabView::new();
        let title = "A very long document name that exceeds the optional maximum width";
        tabs.push_page(TabPage::new(title, Label::new("content")));
        tabs.layout(Vec2::ZERO, Vec2::new(1000.0, 300.0));
        assert!(tabs.layouts[0].bounds.width() > 180.0);
        assert_eq!(tabs.layouts[0].display_title, title);
        tabs.style_mut().tab_max_width = Some(180.0);
        tabs.layout(Vec2::ZERO, Vec2::new(1000.0, 300.0));
        assert_eq!(tabs.layouts[0].bounds.width(), 180.0);
        assert!(tabs.layouts[0].display_title.ends_with('…'));
    }

    #[test]
    fn theme_switch_updates_tab_container_with_its_icon_header() {
        let mut tabs = TabView::new();
        tabs.push_page(
            TabPage::new("Document", Label::new("draft"))
                .with_icon(IconRef::from_static("test/document")),
        );
        let page_id = tabs.pages()[0].id();
        let theme = Theme::light();
        tabs.apply_theme(&theme);
        assert_eq!(
            tabs.style().container.background,
            Some(theme.palette.surface)
        );
        assert_eq!(
            tabs.style().container.border_color,
            Some(theme.palette.border)
        );
        assert_eq!(tabs.pages()[0].id(), page_id);
        assert_eq!(tabs.pages()[0].icon().unwrap().as_str(), "test/document");
    }

    #[test]
    fn page_icon_survives_detachment_with_content_and_flags() {
        let icon = IconRef::from_static("test/document");
        let content = Label::new("unsaved content");
        let content_id = content.id();
        let mut page = TabPage::new("Document", content)
            .with_key("document")
            .with_icon(icon.clone());
        page.set_closable(true);
        page.set_preview(true);
        let (key, title, detached_icon, closable, pinned, preview, content) =
            page.into_parts_with_icon();
        assert_eq!(key.as_deref(), Some("document"));
        assert_eq!(title, "Document");
        assert_eq!(detached_icon, Some(icon));
        assert!(closable && preview && !pinned);
        assert_eq!(content.id(), content_id);
    }

    #[test]
    fn tab_icon_has_its_own_slot_before_the_label_and_close_button() {
        let mut page = TabPage::new("Document", Label::new("content"))
            .with_icon(IconRef::from_static("test/document"));
        page.set_closable(true);
        let mut tabs = TabView::new();
        tabs.push_page(page);
        tabs.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        let layout = &tabs.layouts[0];
        let icon = layout.icon_rect.unwrap();
        assert_eq!(icon.size(), Vec2::splat(TAB_ICON_SIZE));
        assert!(layout.text_clip.min.x >= icon.max.x + TAB_ICON_GAP);
        assert!(layout.text_clip.max.x <= layout.close_rect.unwrap().min.x);
        let mut requests = IconRequestCollector::new(tabs.bounds(), 2.0);
        tabs.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        tabs.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        assert!(tabs.layouts.is_empty());
        let mut requests = IconRequestCollector::new(tabs.bounds(), 2.0);
        tabs.collect_icon_requests(&mut requests);
        assert!(requests.is_empty());
    }

    #[test]
    fn icon_collection_uses_the_scrolled_tab_bar_viewport() {
        let mut tabs = TabView::new();
        for index in 0..6 {
            let page = TabPage::new(format!("Document {index}"), Label::new("content"))
                .with_icon(IconRef::parse(format!("test/document-{index}")).unwrap());
            let id = tabs.push_page(page);
            if index == 5 {
                tabs.set_active(id);
            }
        }
        tabs.layout(Vec2::ZERO, Vec2::new(180.0, 160.0));
        let mut requests = IconRequestCollector::new(tabs.bounds(), 1.0);
        tabs.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        assert!(tabs.layouts[0].icon_rect.unwrap().max.x < tabs.tab_bar_bounds.min.x);
    }

    #[test]
    fn hidden_tab_bar_gives_the_active_page_the_full_content_area() {
        let mut tabs = TabView::new();
        let first = TabPage::new("Explorer", Label::new("files")).with_key("explorer");
        let second = TabPage::new("Search", Label::new("results")).with_key("search");
        tabs.push_page(first);
        tabs.push_page(second);
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        assert!(tabs.set_active_key("search"));
        tabs.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));

        assert_eq!(tabs.active_key(), Some("search"));
        assert_eq!(tabs.tab_bar_bounds().height(), 0.0);
        assert_eq!(tabs.content_bounds().min, Vec2::new(24.0, 24.0));
    }

    #[test]
    fn narrow_tab_bar_clips_single_line_titles_and_skips_zero_width_tabs() {
        let style = TabStyle {
            outer_padding: Vec2::ZERO,
            content_padding: Vec2::ZERO,
            tab_padding: Vec2::new(8.0, 4.0),
            tab_min_width: 0.0,
            tab_bar_height: 32.0,
            ..Default::default()
        };
        let mut tabs = TabView::with_style(style);
        tabs.push_with_widget("PROBLEMS", crate::Label::new(""));
        tabs.push_with_widget("OUTPUT", crate::Label::new(""));
        tabs.push_with_widget("TERMINAL", crate::Label::new(""));
        tabs.set_active(tabs.pages()[2].id());
        tabs.layout(Vec2::ZERO, Vec2::new(92.0, 120.0));

        assert!(tabs.layouts.iter().all(|layout| {
            layout.bounds.width() > 0.0 && layout.text_clip.height() == layout.bounds.height()
        }));
        assert_eq!(tabs.layouts.len(), tabs.pages.len());
        let active = tabs.active.unwrap();
        assert!(tabs.layouts[active].bounds.max.x <= tabs.tab_bar_bounds.max.x + f32::EPSILON);
    }

    #[test]
    fn selection_action_uses_the_application_key() {
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::new("Explorer", Label::new("files")).with_key("explorer"));
        tabs.push_page(TabPage::new("Search", Label::new("results")).with_key("search"));
        tabs.layout(Vec2::ZERO, Vec2::new(320.0, 240.0));
        let second = tabs.layouts[1].bounds;
        tabs.update_interaction(EventState {
            pointer: Some(crate::PointerState {
                position: (second.min + second.max) * 0.5,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let update = tabs.apply_event_state_impl(
            EventState {
                pointer: Some(crate::PointerState {
                    position: (second.min + second.max) * 0.5,
                    pressed: false,
                    released: true,
                }),
                ..EventState::default()
            },
            0.0,
            MotionTheme::default(),
        );

        assert!(matches!(
            update.actions[0].value,
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(ref key)),
                ..
            } if key == "search"
        ));
    }

    #[test]
    fn take_and_insert_page_preserve_identity_key_and_content() {
        let mut first = TabView::new();
        let page = TabPage::new("Explorer", Label::new("files")).with_key("explorer");
        let id = first.push_page(page);
        let mut page = first.take_page(id).unwrap();
        page.set_title("Moved Explorer");

        let mut second = TabView::new();
        let inserted = second.insert_page(0, page);

        assert_eq!(inserted, id);
        assert!(first.is_empty());
        assert_eq!(second.len(), 1);
        assert_eq!(second.active_key(), Some("explorer"));
        assert_eq!(second.pages()[0].title(), "Moved Explorer");
    }

    #[test]
    fn managed_tab_view_follows_runtime_theme() {
        let mut tabs = TabView::new();
        tabs.apply_theme(&Theme::light());
        assert_eq!(tabs.style().bar_background, Theme::light().palette.surface);
        assert_eq!(tabs.style().active_text_color, Theme::light().palette.text);
    }

    #[test]
    fn tab_color_style_change_repaints_without_reflowing_content() {
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::new("First", Label::new("first content")));
        tabs.push_page(TabPage::new("Second", Label::new("second content")));
        let id = tabs.id();
        let mut scene = crate::UiScene::new(tabs);
        let size = Vec2::new(320., 240.);
        scene.update(size, Default::default());
        let before = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .unwrap()
                    .content_bounds()
            })
            .unwrap();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let tabs = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
            let mut style = tabs.style().clone();
            style.bar_background = math::Color32::from_rgb(33, 45, 57);
            tabs.set_style(style);
        });
        let changed = scene.update(size, Default::default());
        eprintln!(
            "EUI_AUDIT tab_color_layout_passes={}",
            changed.timings.layout_passes
        );
        assert_eq!(changed.timings.layout_passes, 0);
        assert!(changed.mesh_changed);
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<TabView>()
                .unwrap()
                .content_bounds()),
            Some(before)
        );
        assert!(!scene.update(size, Default::default()).mesh_changed);
    }

    #[test]
    fn transient_tab_feedback_is_paint_but_selection_relayouts_and_retires_old_page() {
        let mut tabs = TabView::new();
        let first = Label::new("first");
        let first_id = first.id();
        let second = Label::new("second");
        let second_id = second.id();
        tabs.push_page(TabPage::new("First", first));
        let next_tab = tabs.push_page(TabPage::new("Second", second));
        let id = tabs.id();
        let mut scene = crate::UiScene::new(tabs);
        let size = Vec2::new(320., 240.);
        scene.update(size, Default::default());
        let positions = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .unwrap()
                    .layouts
                    .iter()
                    .map(|layout| (layout.bounds.min + layout.bounds.max) * 0.5)
                    .collect::<Vec<_>>()
            })
            .unwrap();
        for (position, pressed, released) in [
            (positions[0], false, false),
            (positions[0], true, false),
            (positions[0], false, true),
            (positions[1], true, false),
        ] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TabView>()
                    .unwrap()
                    .update_interaction(EventState {
                        pointer: Some(crate::PointerState {
                            position,
                            pressed,
                            released,
                        }),
                        ..Default::default()
                    });
            });
            assert_eq!(
                scene.with_widget(id, Widget::invalidation),
                Some(crate::WidgetInvalidation::Paint)
            );
            assert_eq!(
                scene.update(size, Default::default()).timings.layout_passes,
                0
            );
        }
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let tabs = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
            assert_eq!(
                tabs.update_interaction(EventState {
                    pointer: Some(crate::PointerState {
                        position: positions[1],
                        pressed: false,
                        released: true
                    }),
                    ..Default::default()
                }),
                TabEvent::Selected(next_tab)
            );
        });
        assert_eq!(
            scene.with_widget(id, Widget::invalidation),
            Some(crate::WidgetInvalidation::Layout)
        );
        assert_eq!(
            scene.update(size, Default::default()).timings.layout_passes,
            1
        );
        let visible = scene
            .with_widget(id, |widget| {
                let mut ids = Vec::new();
                widget.visit_children(&mut |child| ids.push(child.id()));
                ids
            })
            .unwrap();
        assert!(!visible.contains(&first_id));
        assert!(visible.contains(&second_id));
        assert!(
            scene.with_widget(first_id, |_| ()).is_some(),
            "inactive page retains its original identity"
        );
    }

    #[test]
    fn close_button_hover_uses_dedicated_highlight_background() {
        let mut tabs = TabView::new();
        let mut page = TabPage::new("Closable", Label::new("content"));
        page.set_closable(true);
        tabs.push_page(page);
        tabs.layout(Vec2::ZERO, Vec2::new(240.0, 160.0));
        let close = tabs.layouts[0].close_rect.unwrap();

        tabs.update_interaction(EventState {
            pointer: Some(crate::PointerState {
                position: (close.min + close.max) * 0.5,
                pressed: false,
                released: false,
            }),
            ..EventState::default()
        });

        assert_eq!(tabs.hovered_close, Some(0));
        assert_ne!(
            tabs.style().close_hover_background,
            tabs.style().bar_background
        );
    }

    #[test]
    fn tab_hover_animates_via_interaction_motion_and_sleeps() {
        let mut tabs = TabView::new();
        let mut p1 = TabPage::new("One", Label::new("1"));
        p1.set_closable(true);
        let p2 = TabPage::new("Two", Label::new("2"));
        tabs.push_page(p1);
        tabs.push_page(p2);
        tabs.layout(Vec2::ZERO, Vec2::new(320.0, 160.0));

        let second_center = (tabs.layouts[1].bounds.min + tabs.layouts[1].bounds.max) * 0.5;
        tabs.apply_event_state_impl(
            EventState {
                pointer: Some(crate::widgets::PointerState {
                    position: second_center,
                    pressed: false,
                    released: false,
                }),
                ..EventState::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(tabs.hovered_tab, Some(1));
        assert!(tabs.widget_policy().needs_frame);
        assert!(tabs.advance_motion(0.05, MotionTheme::default()));
        assert!(tabs.hover_motion.hover() > 0.0 && tabs.hover_motion.hover() < 1.0);

        tabs.advance_motion(0.2, MotionTheme::default());
        assert_eq!(tabs.hover_motion.hover(), 1.0);
        assert!(!tabs.widget_policy().needs_frame);

        // 离开后平滑淡出并休眠
        tabs.apply_event_state_impl(EventState::default(), 0.0, MotionTheme::default());
        assert!(tabs.widget_policy().needs_frame);
        tabs.advance_motion(0.3, MotionTheme::default());
        assert_eq!(tabs.hover_motion.hover(), 0.0);
        assert!(!tabs.widget_policy().needs_frame);

        // Reduced 预设立即瞬切且不常驻重绘
        tabs.apply_event_state_impl(
            EventState {
                pointer: Some(crate::widgets::PointerState {
                    position: second_center,
                    pressed: false,
                    released: false,
                }),
                ..EventState::default()
            },
            0.0,
            MotionTheme::reduced(),
        );
        assert_eq!(tabs.hover_motion.hover(), 1.0);
        assert!(!tabs.widget_policy().needs_frame);
    }

    #[test]
    fn connected_folder_tabs_render_chrome_and_concave_fillets_via_sdf_surfaces() {
        let mut style = TabStyle::default();
        style.appearance = TabBarAppearance::ConnectedFolder;
        style.outer_padding = Vec2::ZERO;
        style.content_padding = Vec2::ZERO;
        style.container.background = None;
        style.container.border_color = None;
        style.active_fillet_radius = 6.0;
        style.active_border_color = Color32::from_rgb(0x45, 0x4c, 0x58);
        style.tab_corner_radii = CornerRadii::new(8.0, 8.0, 0.0, 0.0);

        let mut tabs = TabView::with_style(style);
        let first = tabs.push_page(TabPage::new("One", Label::new("")));
        let middle = tabs.push_page(TabPage::new("Two", Label::new("")));
        tabs.push_page(TabPage::new("Three", Label::new("")));
        tabs.set_active(middle);
        tabs.layout(Vec2::ZERO, Vec2::new(420.0, 180.0));

        let mut atlas = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        tabs.render(&mut renderer);
        let mesh = renderer.into_mesh();

        // Tab bar bg + active body fill + active body stroke + left/right concave fillet masks.
        assert!(
            mesh.surfaces.len() >= 5,
            "expected >=5 SDF surfaces for ConnectedFolder middle tab, got {}",
            mesh.surfaces.len()
        );
        let outer_masks: Vec<_> = mesh
            .surfaces
            .iter()
            .filter(|entry| entry.instance.is_outer_corner_mask())
            .collect();
        assert_eq!(
            outer_masks.len(),
            2,
            "middle active tab should emit left and right concave fillet outer-corner masks"
        );
        assert!(
            outer_masks.iter().all(|entry| entry.clip_rect.is_some()),
            "concave fillet masks must carry tight clip rects"
        );
        // Only the split 1px baseline rects (left + right of active tab) should live in CPU
        // vertices — zero CPU tessellated rounded corners, concave fillet polygon fans, or
        // curved contour polylines, and no baseline quad spanning underneath the active tab.
        assert!(
            mesh.vertices.len() <= 8,
            "expected minimal CPU vertices (split baseline only), got {}",
            mesh.vertices.len()
        );
        let active_bounds = tabs.layouts[1].bounds;
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.pos.x <= active_bounds.min.x || v.pos.x >= active_bounds.max.x),
            "baseline vertices must not span underneath the active tab"
        );

        // Flush-left first tab skips the left concave fillet and emits only the right ear.
        tabs.set_active(first);
        tabs.layout(Vec2::ZERO, Vec2::new(420.0, 180.0));
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        tabs.render(&mut renderer);
        let mesh_first = renderer.into_mesh();
        let first_bounds = tabs.layouts[0].bounds;
        assert!(
            mesh_first
                .vertices
                .iter()
                .all(|v| v.pos.x >= first_bounds.max.x),
            "flush-left active tab must have no baseline vertices underneath it"
        );
        let first_masks = mesh_first
            .surfaces
            .iter()
            .filter(|entry| entry.instance.is_outer_corner_mask())
            .count();
        assert_eq!(
            first_masks, 1,
            "flush-left active tab should emit only the right concave fillet mask"
        );
    }

    #[test]
    fn classic_tabs_render_tab_backgrounds_via_sdf_surfaces() {
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::new("Alpha", Label::new("")));
        tabs.push_page(TabPage::new("Beta", Label::new("")));
        tabs.layout(Vec2::ZERO, Vec2::new(320.0, 160.0));

        let mut atlas = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        tabs.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert!(
            mesh.surfaces.len() >= 2,
            "expected >=2 SDF surfaces for Classic tab backgrounds, got {}",
            mesh.surfaces.len()
        );
    }
}
