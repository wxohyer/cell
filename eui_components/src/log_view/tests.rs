use eui::widgets::widget::PointerEventKind;
use eui::{
    FontAtlas, PointerEvent, TextEditState, Theme, UiInput, UiScene, Widget, WidgetExt,
    WidgetInvalidation,
};
use math::{Color32, Vec2};

use super::store::TextPosition;
use super::*;

fn row(sequence: u64) -> LogEntry {
    LogEntry::new(sequence, LogKind::Info, format!("row {sequence}"))
}

#[test]
fn audit_regression_keyboard_scroll_only_paints_and_does_not_leave_a_pending_tail_jump() {
    let mut view = LogView::new();
    view.set_rows((0..100).map(row));
    view.select_all();
    let selection = view.selected_text();
    let row_height = view.style().row_height;
    let id = view.id();
    let mut scene = UiScene::new(view);
    let size = Vec2::new(480., 160.);
    scene.update(size, UiInput::default());
    scene.request_focus(id);
    scene.update(size, UiInput::default());
    let range = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .vertical_scroll_range()
        })
        .unwrap();
    let page = size.y - row_height;
    for (key, expected) in [
        (eui::UiKey::Home, 0.),
        (eui::UiKey::ArrowUp, 0.),
        (eui::UiKey::ArrowDown, row_height),
        (eui::UiKey::PageDown, row_height + page),
        (eui::UiKey::End, range),
        (eui::UiKey::PageUp, range - page),
        (eui::UiKey::ArrowUp, range - page - row_height),
    ] {
        let frame = scene.update_with_event(
            size,
            UiInput::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        assert_eq!(frame.timings.layout_passes, 0, "{key:?}");
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                assert!((view.scroll_offset().y - expected).abs() < 0.01, "{key:?}");
                assert_eq!(view.selected_text(), selection);
            })
            .unwrap();
    }
    scene
        .with_widget(id, |widget| {
            let view = widget.as_any().downcast_ref::<LogView>().unwrap();
            assert!(!view.is_at_tail());
            assert!(!view.pending_follow_tail);
        })
        .unwrap();
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
            view.append(row(100));
        })
        .unwrap();
    scene.update(size, UiInput::default());
    scene
        .with_widget(id, |widget| {
            let view = widget.as_any().downcast_ref::<LogView>().unwrap();
            assert!((view.scroll_offset().y - (range - page - row_height)).abs() < 0.01);
        })
        .unwrap();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::End,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<LogView>()
                .unwrap()
                .append(row(101));
        })
        .unwrap();
    scene.update(size, UiInput::default());
    scene
        .with_widget(id, |widget| {
            assert!(
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .is_at_tail()
            )
        })
        .unwrap();
}

#[test]
fn audit_regression_style_patch_same_value_is_clean_colors_only_paint_and_geometry_relayouts() {
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_rows((0..100).map(row));
    view.layout(Vec2::ZERO, Vec2::new(480., 160.));
    view.mark_clean();
    view.apply_style_patch(LogViewStylePatch {
        message_text: Some(view.style().message_text),
        ..Default::default()
    });
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
    view.apply_style_patch(LogViewStylePatch {
        message_text: Some(Color32::from_rgb(255, 255, 255)),
        ..Default::default()
    });
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Paint);
    view.mark_clean();
    view.apply_style_patch(LogViewStylePatch {
        row_height: Some(view.style().row_height + 4.),
        ..Default::default()
    });
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
    let id = view.id();
    let mut scene = UiScene::new(view);
    let size = Vec2::new(480., 160.);
    scene.update(size, UiInput::default());
    let range = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .vertical_scroll_range()
        })
        .unwrap();
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
            view.apply_style_patch(LogViewStylePatch {
                message_text: Some(Color32::from_rgb(3, 5, 7)),
                ..Default::default()
            });
        })
        .unwrap();
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.timings.base_mesh_reused);
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
            view.apply_style_patch(LogViewStylePatch {
                row_height: Some(view.style().row_height + 4.),
                ..Default::default()
            });
        })
        .unwrap();
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 1);
    scene
        .with_widget(id, |widget| {
            assert!(
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .vertical_scroll_range()
                    > range
            )
        })
        .unwrap();
}

#[test]
fn audit_regression_offscreen_log_rows_do_not_enter_font_layout_and_partial_edges_still_paint()
{
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_rows([
        LogEntry::new(0, LogKind::Error, "above exclusive long label"),
        LogEntry::new(1, LogKind::Info, "visible unique label"),
        LogEntry::new(2, LogKind::Success, "below exclusive long label"),
    ]);
    view.layout(Vec2::new(31., 55.), Vec2::new(480., 160.));
    let row_top =
        view.body().bounds.min.y + view.style().content_padding + view.style().row_height;
    let clip = Rect::from_min_max(
        Vec2::new(31., row_top),
        Vec2::new(511., row_top + view.style().row_height),
    );
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let destination =
        Rect::from_min_max(Vec2::new(11., 17.), Vec2::new(11., 17.) + clip.size());
    renderer.render_translated_clipped(destination, destination.min - clip.min, |renderer| {
        renderer.render_widget(view.body());
    });
    let mesh = renderer.into_mesh();
    assert!(!mesh.glyphs.is_empty());
    assert_eq!(view.last_rendered_row_range(), 1..2);
    assert_eq!(
        font.text_layout_cache_stats().1,
        3,
        "only sequence, kind and message for one row"
    );
    let mut renderer = Renderer::new(&mut font, None);
    renderer.push_clip(Rect::from_min_max(
        Vec2::new(0., row_top - 2.),
        Vec2::new(480., row_top + 2.),
    ));
    renderer.render_widget(view.body());
    renderer.into_mesh();
    assert_eq!(view.last_rendered_row_range(), 0..2);
    for clip in [
        Rect::from_min_max(Vec2::new(512., row_top), Vec2::new(600., row_top + 10.)),
        Rect::from_min_max(Vec2::new(32., row_top), Vec2::new(32., row_top + 10.)),
    ] {
        let mut renderer = Renderer::new(&mut font, None);
        renderer.push_clip(clip);
        renderer.render_widget(view.body());
        assert!(renderer.into_mesh().glyphs.is_empty());
        assert_eq!(view.last_rendered_row_count(), 0);
    }
}

#[test]
fn audit_regression_progress_upsert_only_paints_without_rebuilding_filter_or_changing_selection()
 {
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_rows((0..1000).map(|sequence| {
        LogEntry::new(sequence, LogKind::Pending, format!("task {sequence}"))
            .with_progress(Some(0.1))
    }));
    view.set_filter("task", vec![LogKind::Pending]);
    view.select_all();
    let id = view.id();
    let mut scene = UiScene::new(view);
    let size = Vec2::new(480., 160.);
    let before_mesh = scene.update(size, UiInput::default()).mesh;
    let before = scene
        .with_widget(id, |widget| {
            let view = widget.as_any().downcast_ref::<LogView>().unwrap();
            (
                view.body().store.visible_rebuilds,
                view.vertical_scroll_range(),
                view.selected_text(),
                view.body().store.display_text[2].as_ptr() as usize,
                view.body().store.search_text[2].as_ptr() as usize,
                view.body().store.sequence_text[2].as_ptr() as usize,
            )
        })
        .unwrap();
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
            assert!(
                view.upsert(
                    LogEntry::new(2, LogKind::Pending, "task 2").with_progress(Some(0.8))
                )
            );
            assert_eq!(view.body().store.visible_rebuilds, before.0);
            assert_eq!(
                view.body().store.display_text[2].as_ptr() as usize,
                before.3
            );
            assert_eq!(view.body().store.search_text[2].as_ptr() as usize, before.4);
            assert_eq!(
                view.body().store.sequence_text[2].as_ptr() as usize,
                before.5
            );
        })
        .unwrap();
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.timings.base_mesh_reused);
    assert_ne!(
        frame.mesh.vertices, before_mesh.vertices,
        "progress fill geometry changes"
    );
    scene
        .with_widget(id, |widget| {
            let view = widget.as_any().downcast_ref::<LogView>().unwrap();
            assert_eq!(view.vertical_scroll_range(), before.1);
            assert_eq!(view.selected_text(), before.2);
            assert_eq!(view.filtered_count(), 1000);
        })
        .unwrap();
}

#[test]
fn audit_regression_upsert_text_kind_filter_membership_and_hidden_rows_remain_consistent() {
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_filter("task", vec![LogKind::Pending]);
    view.set_rows(
        (0..5).map(|sequence| {
            LogEntry::new(sequence, LogKind::Pending, format!("task {sequence}"))
        }),
    );
    view.layout(Vec2::ZERO, Vec2::new(480., 80.));
    view.mark_clean();
    let rebuilds = view.body().store.visible_rebuilds;
    assert!(view.upsert(LogEntry::new(2, LogKind::Pending, "task renamed")));
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Paint);
    assert_eq!(view.body().store.visible_rebuilds, rebuilds);
    assert_eq!(view.body().store.display(2), Some("task renamed"));
    view.mark_clean();
    assert!(view.upsert(LogEntry::new(2, LogKind::Success, "task renamed")));
    assert_eq!(view.filtered_count(), 4);
    assert_eq!(view.body().store.visible_position(3), Some(2));
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
    view.layout(Vec2::ZERO, Vec2::new(480., 80.));
    view.mark_clean();
    let rebuilds = view.body().store.visible_rebuilds;
    assert!(
        view.upsert(
            LogEntry::new(2, LogKind::Success, "task renamed").with_progress(Some(0.9))
        )
    );
    assert_eq!(view.body().store.visible_rebuilds, rebuilds);
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
    assert!(view.upsert(LogEntry::new(2, LogKind::Pending, "does not match")));
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
    assert_eq!(view.filtered_count(), 4);
    assert!(view.upsert(LogEntry::new(2, LogKind::Pending, "task returns")));
    assert_eq!(view.filtered_count(), 5);
    assert_eq!(view.body().store.visible_position(2), Some(2));
    assert_eq!(view.body().store.visible_position(3), Some(3));
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
    view.select_all();
    assert!(view.selected_text().unwrap().contains("task returns"));
    view.upsert(LogEntry::new(
        0,
        LogKind::Info,
        "task selected endpoint removed",
    ));
    assert!(view.selected_text().is_none());
    view.layout(Vec2::ZERO, Vec2::new(480., 80.));
    view.mark_clean();
    let count = view.filtered_count();
    assert!(!view.upsert(LogEntry::new(20, LogKind::Info, "task hidden append")));
    assert_eq!(view.filtered_count(), count);
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
    assert!(!view.upsert(LogEntry::new(21, LogKind::Pending, "task visible append")));
    assert_eq!(view.filtered_count(), count + 1);
    assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
}

#[test]
fn large_output_only_selects_viewport_rows_for_rendering() {
    let mut view = LogView::new();
    view.set_rows((0..2_048).map(row));
    view.layout(Vec2::ZERO, Vec2::new(900.0, 64_000.0));
    let viewport = Rect::from_min_max(Vec2::new(0.0, 620.0), Vec2::new(900.0, 1_220.0));

    assert_eq!(view.filtered_count(), 2_048);
    let viewport_rows = (600.0 / view.style().row_height).ceil() as usize + 4;
    assert!(view.body().visible_rows_in(viewport).count() <= viewport_rows);
}

#[test]
fn ten_thousand_rows_paint_only_first_middle_and_tail_viewports() {
    fn widgets(widget: &dyn Widget) -> usize {
        let mut count = 1;
        widget.visit_all_children(&mut |child| count += widgets(child));
        count
    }
    let mut view = LogView::new();
    let initial_widgets = widgets(&view);
    view.set_follow_tail(false);
    view.extend((0..10_000).map(row));
    let size = Vec2::new(900., 240.);
    view.layout(Vec2::ZERO, size);
    let range = view.vertical_scroll_range();
    assert!(range > 200_000.);
    let mut font = FontAtlas::default();
    let max_rows = (size.y / view.style().row_height).ceil() as usize + 4;
    for offset in [0., range * 0.5, range] {
        view.set_scroll_offset(Vec2::new(0., offset));
        view.layout(Vec2::ZERO, size);
        let mut renderer = Renderer::new(&mut font, None);
        renderer.render_widget(&view);
        let mesh = renderer.into_mesh();
        assert!(!mesh.vertices.is_empty());
        let visible = view.last_rendered_row_range();
        assert!(view.last_rendered_row_count() > 0);
        assert!(view.last_rendered_row_count() <= max_rows);
        assert_eq!(visible.len(), view.last_rendered_row_count());
        if offset == 0. {
            assert_eq!(visible.start, 0);
        } else if offset == range {
            assert_eq!(visible.end, 10_000);
        } else {
            assert!(visible.start > 4_000 && visible.end < 6_000);
        }
        println!(
            "LogView 10000: offset={offset}, rendered={visible:?}, row_widgets={}, fixed_widgets={}, cache_utf8_bytes={}",
            view.retained_row_widget_count(),
            widgets(&view),
            view.cached_text_bytes()
        );
    }
    assert_eq!(widgets(&view), initial_widgets);
    assert_eq!(view.retained_row_widget_count(), 0);
    let cache = view.cached_text_bytes();
    view.extend((10_000..11_000).map(row));
    view.truncate(10_000);
    assert_eq!(view.rows().len(), 10_000);
    assert!(view.cached_text_bytes() < cache * 2);
    println!(
        "LogView steady retention: cached_utf8_before={cache}, after={}",
        view.cached_text_bytes()
    );
}

#[test]
fn truncation_and_filter_preserve_the_retained_sequence_scroll_anchor() {
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_rows((0..10_000).map(row));
    let size = Vec2::new(800., 240.);
    view.layout(Vec2::ZERO, size);
    let offset = view.style().content_padding + 5_000. * view.style().row_height + 7.;
    view.set_scroll_offset(Vec2::new(0., offset));
    let anchor = view.scroll_anchor().unwrap();
    assert_eq!(anchor.0, 5_000);
    view.extend((10_000..11_000).map(row));
    view.truncate(10_000);
    view.layout(Vec2::ZERO, size);
    assert_eq!(view.scroll_anchor().unwrap(), anchor);
    view.set_filter("row", Vec::new());
    view.layout(Vec2::ZERO, size);
    assert_eq!(view.scroll_anchor().unwrap(), anchor);
    view.layout(Vec2::ZERO, Vec2::new(420., 180.));
    assert_eq!(view.scroll_anchor().unwrap(), anchor);
}

#[test]
fn normalized_keyboard_reaches_home_middle_tail_without_losing_selection() {
    let mut view = LogView::new();
    view.set_rows((0..10_000).map(row));
    view.select_all();
    let id = view.id();
    let mut scene = UiScene::new(view);
    let size = Vec2::new(800., 240.);
    scene.update(size, UiInput::default());
    scene.request_focus(id);
    scene.update(size, UiInput::default());
    let key = |scene: &mut UiScene, key| {
        scene.update_with_event(
            size,
            UiInput::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
    };
    key(&mut scene, eui::UiKey::Home);
    scene.with_widget(id, |widget| {
        assert_eq!(
            widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .scroll_offset()
                .y,
            0.
        )
    });
    key(&mut scene, eui::UiKey::ArrowDown);
    key(&mut scene, eui::UiKey::PageDown);
    let first = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .scroll_offset()
                .y
        })
        .unwrap();
    assert!(first > 100.);
    for _ in 0..500 {
        key(&mut scene, eui::UiKey::PageDown);
    }
    let middle = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .scroll_offset()
                .y
        })
        .unwrap();
    assert!(middle > 90_000. && middle < 130_000.);
    key(&mut scene, eui::UiKey::End);
    scene.with_widget(id, |widget| {
        let log = widget.as_any().downcast_ref::<LogView>().unwrap();
        assert!(log.is_at_tail());
        assert!(log.selected_text().unwrap().contains("row 9999"));
    });
    key(&mut scene, eui::UiKey::PageUp);
    key(&mut scene, eui::UiKey::ArrowUp);
    scene.with_widget(id, |widget| {
        assert!(
            !widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .is_at_tail()
        )
    });
}

#[test]
fn original_copy_preserves_newlines_and_has_an_explicit_utf8_budget() {
    let mut view = LogView::new();
    view.set_rows([LogEntry::new(1, LogKind::Info, "  first\n second🙂  ")]);
    view.select_all();
    assert_eq!(view.selected_text().as_deref(), Some("first  ·  second🙂"));
    assert_eq!(
        view.selected_original_text(1024).as_deref(),
        Some("  first\n second🙂  ")
    );
    view.append(LogEntry::new(2, LogKind::Error, "很长🙂".repeat(100)));
    view.select_all();
    let copied = view.selected_original_text(128).unwrap();
    assert!(copied.len() <= 128);
    assert!(copied.ends_with("[复制内容过长，已截断]"));
}

#[test]
fn selection_copies_unicode_text_across_filtered_rows() {
    let mut view = LogView::new();
    view.set_rows([row(1), LogEntry::new(2, LogKind::Info, "渲染 完成")]);
    {
        let body = view.body_mut_preserving_layout();
        body.selection_anchor = Some(TextPosition {
            sequence: 1,
            byte: 4,
        });
        body.selection_head = Some(TextPosition {
            sequence: 2,
            byte: "渲染".len(),
        });
    }

    assert_eq!(view.selected_text().as_deref(), Some("1\n渲染"));
}

#[test]
fn select_all_uses_the_compact_single_line_representation() {
    let mut view = LogView::new();
    view.set_rows([LogEntry::new(1, LogKind::Info, "first\nsecond")]);

    view.select_all();

    assert_eq!(view.selected_text().as_deref(), Some("first  ·  second"));
}

#[test]
fn pointer_cancel_ends_selection_drag_without_clearing_selection() {
    let mut view = LogView::new();
    view.set_rows([row(1)]);
    let body = view.body_mut_preserving_layout();
    body.pointer_selecting = true;
    body.selection_anchor = Some(TextPosition {
        sequence: 1,
        byte: 0,
    });
    body.selection_head = Some(TextPosition {
        sequence: 1,
        byte: 2,
    });
    let body_id = body.id();
    let path = [body_id];
    let cancel = UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind: PointerEventKind::Cancel,
            button: Default::default(),
            position: Vec2::ZERO,
            pressed: false,
            modifiers: Default::default(),
        }),
        target: body_id,
    };

    let mut ctx = EventContext::new(UiEventPhase::Target, body_id, body_id, &path);
    body.handle_event(&mut ctx, &cancel);

    assert!(!body.pointer_selecting);
    assert!(body.selection_anchor.is_some());
    assert!(body.selection_head.is_some());
}

#[test]
fn incremental_rows_update_cached_filter_without_replacing_the_store() {
    let mut view = LogView::new();
    view.set_filter("build", vec![LogKind::Success]);

    assert!(view.append(LogEntry::new(1, LogKind::Success, "Build completed")));
    assert!(view.append(LogEntry::new(2, LogKind::Info, "build skipped")));
    assert!(!view.append(LogEntry::new(1, LogKind::Success, "duplicate")));
    assert_eq!(view.filtered_count(), 1);

    assert!(view.upsert(LogEntry::new(1, LogKind::Error, "build failed")));
    assert_eq!(view.filtered_count(), 0);
}

#[test]
fn append_and_filter_preserve_selection_by_sequence() {
    let mut view = LogView::new();
    view.set_rows([row(10), row(20)]);
    {
        let body = view.body_mut_preserving_layout();
        body.selection_anchor = Some(TextPosition {
            sequence: 10,
            byte: 0,
        });
        body.selection_head = Some(TextPosition {
            sequence: 20,
            byte: 3,
        });
    }

    assert!(view.append(row(30)));
    assert_eq!(view.selected_text().as_deref(), Some("row 10\nrow"));

    view.set_filter("row", Vec::new());
    assert_eq!(view.selected_text().as_deref(), Some("row 10\nrow"));
    assert!(view.truncate(2));
    assert!(view.selected_text().is_none());
}

#[test]
fn internal_scroll_follows_tail_until_the_user_scrolls_away() {
    let mut view = LogView::new();
    view.set_rows((0..100).map(row));
    view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
    assert!(view.vertical_scroll_range() > 0.0);
    assert!(view.is_at_tail());

    view.set_scroll_offset(Vec2::ZERO);
    assert!(!view.is_at_tail());
    assert!(view.append(row(100)));
    view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
    assert_eq!(view.scroll_offset().y, 0.0);

    view.scroll_to_end();
    view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
    assert!(view.is_at_tail());
}

#[test]
fn disabling_follow_tail_cancels_the_initial_pending_jump() {
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_rows((0..100).map(row));
    view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));

    assert_eq!(view.scroll_offset().y, 0.0);
    assert!(!view.is_at_tail());
}

#[test]
fn identical_data_and_filter_sync_remain_clean() {
    let rows = (0..128).map(row).collect::<Vec<_>>();
    let mut view = LogView::new();
    view.set_rows(rows.clone());
    view.set_filter("row", Vec::new());
    view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
    view.mark_clean();

    view.set_rows(rows);
    view.set_filter("row", Vec::new());

    assert!(!view.is_dirty());
    assert_eq!(view.invalidation(), WidgetInvalidation::Clean);
}

#[test]
fn scene_routes_select_all_and_copy_to_the_focused_log_view() {
    let mut view = LogView::new();
    view.set_rows([
        LogEntry::new(1, LogKind::Info, "第一行"),
        LogEntry::new(2, LogKind::Success, "second"),
    ]);
    let view_id = view.id();
    let mut scene = UiScene::new(view);
    let size = Vec2::new(480.0, 160.0);
    scene.update(size, UiInput::default());
    scene.request_focus(view_id);
    scene.update(size, UiInput::default());

    let frame = scene.update(
        size,
        UiInput {
            text_edit: Some(TextEditState {
                select_all: true,
                copy: true,
                ..TextEditState::default()
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(frame.clipboard_text.as_deref(), Some("第一行\nsecond"));
}

#[test]
fn managed_log_style_tracks_theme_but_explicit_style_does_not() {
    let managed = LogView::new();
    let managed_id = managed.id();
    let mut managed_scene = UiScene::new(managed);
    managed_scene.set_theme(Theme::light()).unwrap();
    let managed_colors = managed_scene
        .with_widget(managed_id, |widget| {
            let view = widget.as_any().downcast_ref::<LogView>().unwrap();
            (view.style().message_text, view.style().error_color)
        })
        .unwrap();
    assert_eq!(managed_colors.0, Theme::light().palette.text);
    assert_eq!(managed_colors.1, Theme::light().palette.danger);

    let custom_color = Color32::from_rgb(1, 2, 3);
    let custom = LogView::with_style(LogViewStyle {
        message_text: custom_color,
        ..LogViewStyle::default()
    });
    let custom_id = custom.id();
    let mut custom_scene = UiScene::new(custom);
    custom_scene.set_theme(Theme::light()).unwrap();
    let custom_message = custom_scene
        .with_widget(custom_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<LogView>()
                .unwrap()
                .style()
                .message_text
        })
        .unwrap();
    assert_eq!(custom_message, custom_color);
}

#[test]
fn fifty_thousand_rows_emit_only_viewport_geometry() {
    let mut view = LogView::new();
    view.set_follow_tail(false);
    view.set_rows((0..50_000).map(row));
    view.layout(Vec2::ZERO, Vec2::new(900.0, 320.0));
    view.set_scroll_offset(Vec2::new(0.0, 400_000.0));

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.push_clip(view.bounds());
    view.render(&mut renderer);
    renderer.pop_clip();
    let mesh = renderer.into_mesh();

    assert!(mesh.glyphs.len() < 1_000, "glyphs={}", mesh.glyphs.len());
    assert!(
        mesh.vertices.len() < 2_000,
        "vertices={}",
        mesh.vertices.len()
    );
}
