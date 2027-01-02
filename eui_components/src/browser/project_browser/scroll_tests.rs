use eui::WidgetSurface;
use super::*;
use crate::ProjectExplorerCapabilities;
use eui::{PointerState, UiInput, UiScene};
use std::sync::Arc;

fn browser(count: usize, mode: ProjectBrowserViewMode) -> ProjectBrowser {
    let item = |key: String, parent: Option<String>, kind| ProjectExplorerItem {
        label: format!("{key} asset label"),
        key,
        parent_key: parent,
        secondary: None,
        tooltip: None,
        kind,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            rename: true,
            duplicate: true,
            delete: true,
            ..Default::default()
        },
    };
    let mut items = vec![item(
        "root".into(),
        None,
        ProjectExplorerItemKind::ProjectRoot,
    )];
    items.extend((0..count).map(|index| {
        item(
            format!("asset-{index:04}"),
            Some("root".into()),
            ProjectExplorerItemKind::Image,
        )
    }));
    let mut browser = ProjectBrowser::new();
    browser
        .set_model(ProjectExplorerModel {
            generation: 1,
            state: ProjectExplorerState::Ready,
            title: "Scroll QA".into(),
            items,
            ..Default::default()
        })
        .unwrap();
    browser.set_source_tree_visible(false);
    browser.set_view_mode(mode);
    browser
}

#[test]
fn repeated_thumbnail_projection_is_layout_free_and_real_pixel_changes_are_paint_only() {
    let pixels: Arc<[u8]> = vec![231, 17, 19, 255].into();
    let mut browser = browser(300, ProjectBrowserViewMode::Tiles);
    browser.set_image_thumbnail("asset-0000", pixels.clone(), 1, 1);
    let id = browser.id();
    let mut scene = UiScene::new(browser);
    let size = Vec2::new(800., 400.);
    scene.update(size, UiInput::default());
    for _ in 0..4 {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let browser = widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap();
            browser.set_image_thumbnail("asset-0000", pixels.clone(), 1, 1);
            browser.retain_image_thumbnails(&["asset-0000".into(), "unloaded".into()]);
        });
        let frame = scene.update(size, UiInput::default());
        assert_eq!(
            frame.timings.layout_passes, 0,
            "same pixels/membership must not remeasure the directory"
        );
        assert!(frame.timings.base_mesh_reused);
    }
    let next: Arc<[u8]> = vec![13, 227, 23, 255].into();
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProjectBrowser>()
            .unwrap()
            .set_image_thumbnail("asset-0000", next.clone(), 1, 1);
    });
    let changed = scene.update(size, UiInput::default());
    assert_eq!(changed.timings.layout_passes, 0);
    assert!(!changed.timings.base_mesh_reused);
    assert!(changed.mesh.paint_images.iter().any(|image| matches!(image,
        cell_graphics::paint_image::PaintImage::Raster { pixels, .. } if Arc::ptr_eq(pixels, &next))));
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProjectBrowser>()
            .unwrap()
            .retain_image_thumbnails(&[]);
    });
    let removed = scene.update(size, UiInput::default());
    assert_eq!(removed.timings.layout_passes, 0);
    assert!(!removed.mesh.paint_images.iter().any(|image| matches!(image,
        cell_graphics::paint_image::PaintImage::Raster { pixels, .. } if Arc::ptr_eq(pixels, &next))));
}

#[test]
fn asset_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows() {
    for overlay in [false, true] {
        asset_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows_for_mode(overlay);
    }
}

fn asset_scrollbar_drag_does_not_arm_resource_drag_or_relayout_rows_for_mode(overlay: bool) {
    for mode in [ProjectBrowserViewMode::List, ProjectBrowserViewMode::Tiles] {
        let browser = browser(300, mode);
        let id = browser.id();
        let mut scene = UiScene::new(browser);
        let size = Vec2::new(600., 360.);
        scene.update(size, UiInput::default());
        // 初始主题装配会重建内部 ScrollView 样式，之后再配置本用例的轨道模式。
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let browser = widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap();
            browser.panes.asset_scroll_mut().style_mut().scrollbar.overlay = overlay;
        });
        scene.update(size, UiInput::default());
        let start = scene
            .with_widget(id, |widget| {
                let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                let viewport = browser.panes.asset_scroll().viewport_rect();
                let style = browser.panes.asset_scroll().style().scrollbar;
                assert_eq!(style.overlay, overlay);
                assert!(browser.panes.asset_scroll().vertical_scroll_range() > 0.);
                Vec2::new(
                    if overlay {
                        viewport.max.x - style.padding - style.thickness * 0.5
                    } else {
                        viewport.max.x + style.padding + style.thickness * 0.5
                    },
                    viewport.min.y
                        + if overlay { style.padding } else { 0. }
                        + style.min_thumb_size * 0.5,
                )
            })
            .unwrap();
        // 先 hover 显示轨道，再验证命中的是真实滚动条，而不是内容行。
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            scene
                .with_widget(id, |widget| {
                    let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                    browser.panes.asset_scroll().captures_pointer_before_children(start)
                })
                .unwrap(),
            "overlay={overlay}: 测试必须命中滚动条轨道"
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        let mut last = 0.;
        for delta in [24., 72., 120., 180.] {
            let frame = scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: start + Vec2::new(0., delta),
                        pressed: true,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(frame.timings.layout_passes, 0);
            let offset = scene
                .with_widget(id, |widget| {
                    let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                    assert!(
                        browser.drag_state.drag.candidate.is_none(),
                        "scrollbar capture must not start resource dragging"
                    );
                    assert!(browser.drag_payload().is_empty());
                    browser.panes.asset_scroll().scroll_offset().y
                })
                .unwrap();
            assert!(
                offset > last,
                "every scrollbar Move must advance the viewport"
            );
            last = offset;
        }
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start + Vec2::new(0., 180.),
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
    }
}

fn rendered_rasters(mesh: &cell_graphics::paint::UiMesh) -> Vec<Arc<[u8]>> {
    mesh.paint_images
        .iter()
        .filter_map(|image| match image {
            cell_graphics::paint_image::PaintImage::Raster { pixels, .. } => Some(pixels.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn asset_paint_only_prepares_intersecting_rows_after_resize_and_source_translation() {
    // Unique raster identities and very long offscreen labels make excess work observable:
    // clipping vertices later would still retain raster resources and populate the font cache.
    for mode in [ProjectBrowserViewMode::List, ProjectBrowserViewMode::Tiles] {
        for width in [160., 440.] {
            let browser = browser(40, mode);
            let mut view = ProjectAssetView::new(browser.style.style);
            view.set_mode(mode);
            let mut items = browser.asset_view().items.clone();
            for (index, item) in items.iter_mut().enumerate() {
                item.label = format!("Offscreen-{index}-{}", "long label ".repeat(60));
            }
            items[7].label = "Visible".into();
            view.set_items(items);
            view.layout(Vec2::new(37., 91.), Vec2::new(width, 6000.));
            let mut pixels = Vec::new();
            for index in 0..40 {
                let image: Arc<[u8]> = vec![index as u8, 43, 157, 255].into();
                view.set_thumbnail(
                    format!("asset-{index:04}"),
                    ProjectAssetThumbnail {
                        pixels: image.clone(),
                        width: 1,
                        height: 1,
                    },
                );
                pixels.push(image);
            }
            let target = view
                .items
                .iter()
                .position(|item| item.key == "asset-0007")
                .unwrap();
            let row = view.item_bounds(target).unwrap();
            let source_clip =
                Rect::from_min_max(row.min + Vec2::splat(1.), row.max - Vec2::splat(1.));
            let physical = Rect::from_min_max(
                Vec2::new(11., 17.),
                Vec2::new(11., 17.) + source_clip.size(),
            );
            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            renderer.render_translated_clipped(
                physical,
                physical.min - source_clip.min,
                |renderer| {
                    view.render(renderer);
                },
            );
            let mesh = renderer.into_mesh();
            let rasters = rendered_rasters(&mesh);
            assert_eq!(
                rasters.len(),
                1,
                "{mode:?} width {width}: offscreen images must not enter the mesh"
            );
            assert!(Arc::ptr_eq(&rasters[0], &pixels[7]));
            assert!(!mesh.glyphs.is_empty(), "the visible label still paints");
            assert!(
                font.text_layout_cache_stats().1 <= 3,
                "screen-clipped long labels must never be measured: {:?}",
                font.text_layout_cache_stats()
            );

            // A one-pixel intersection with the image edge is sufficient for painting;
            // the name and all other rows remain unmeasured.
            let slot = match mode {
                ProjectBrowserViewMode::List => {
                    Rect::from_min_max(row.min + Vec2::new(8., 8.), row.min + Vec2::new(24., 24.))
                }
                ProjectBrowserViewMode::Tiles => Rect::from_min_max(
                    row.min + Vec2::new(10., 10.),
                    Vec2::new(row.max.x - 10., row.max.y - 32.),
                ),
            };
            let edge = Rect::from_min_max(
                slot.min + Vec2::new(slot.width() * 0.5, 0.),
                slot.min + Vec2::new(slot.width() * 0.5 + 1., slot.height() * 0.5),
            );
            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            renderer.push_clip(edge);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            assert_eq!(
                rendered_rasters(&mesh).len(),
                1,
                "partially visible thumbnail must remain visible"
            );
            assert_eq!(
                font.text_layout_cache_stats().1,
                0,
                "label outside the clip must not be prepared"
            );

            let label = view.label_bounds(target).unwrap();
            let label_clip =
                Rect::from_min_max(label.min + Vec2::new(2., 2.), label.max - Vec2::new(2., 2.));
            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            renderer.push_clip(label_clip);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            assert!(
                rendered_rasters(&mesh).is_empty(),
                "name-only clip must not prepare thumbnail/checkerboard"
            );
            assert!(!mesh.glyphs.is_empty());
        }
    }
}

#[test]
fn icon_collection_excludes_offscreen_tiles_and_keeps_partial_edges() {
    for mode in [ProjectBrowserViewMode::List, ProjectBrowserViewMode::Tiles] {
        let browser = browser(40, mode);
        let mut view = ProjectAssetView::new(browser.style.style);
        view.set_mode(mode);
        let mut items = browser.asset_view().items.clone();
        // Different icon kinds prevent request deduplication from hiding overscan requests.
        for (index, item) in items.iter_mut().enumerate() {
            item.kind = match index % 3 {
                0 => ProjectExplorerItemKind::Folder,
                1 => ProjectExplorerItemKind::Audio,
                _ => ProjectExplorerItemKind::Animation,
            };
        }
        view.set_items(items);
        for width in [160., 440.] {
            view.layout(Vec2::new(37., 91.), Vec2::new(width, 6000.));
            let row = view.item_bounds(7).unwrap();
            let icon = view.icon_bounds(row);
            let edge = Rect::from_min_max(icon.min, icon.min + Vec2::new(1., 1.));
            let mut requests = IconRequestCollector::new(edge, 1.);
            view.collect_icon_requests(&mut requests);
            assert_eq!(requests.len(), 1, "partial icon edge is visible");
            let label = view.label_bounds(7).unwrap();
            let mut requests = IconRequestCollector::new(label, 1.);
            view.collect_icon_requests(&mut requests);
            assert!(
                requests.is_empty(),
                "label-only clips must request no icons"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fixed_viewport_paint_work_is_independent_of_directory_size() {
    let mut measurements = Vec::new();
    // Keep raster identities and the first 100 labels identical across directory sizes.
    let pixels: Vec<Arc<[u8]>> = (0..100)
        .map(|index| vec![index, 43, 157, 255].into())
        .collect();
    let viewport = Rect::from_min_max(Vec2::new(37., 91.), Vec2::new(877., 491.));
    for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
        let mut font = eui::FontAtlas::default();
        let browser = browser(100, mode);
        let template = browser.asset_view().items[0].clone();
        let mut expected_counts = None;
        for count in [100, 1_000, 10_000] {
            // Model construction, sorting, thumbnail installation, and layout are deliberately
            // outside the timer: this regression measures the actual bounded paint path.
            let mut view = ProjectAssetView::new(browser.style.style);
            view.set_mode(mode);
            view.set_items(
                (0..count)
                    .map(|index| {
                        let mut item = template.clone();
                        item.key = format!("asset-{index:04}");
                        item.label = format!("{} asset label", item.key);
                        item
                    })
                    .collect(),
            );
            for index in 0..count {
                view.set_thumbnail(
                    format!("asset-{index:04}"),
                    ProjectAssetThumbnail {
                        pixels: pixels[index % pixels.len()].clone(),
                        width: 1,
                        height: 1,
                    },
                );
            }
            let size = view.measure(LayoutConstraints::loose(Vec2::new(
                viewport.width(),
                f32::INFINITY,
            )));
            view.layout(viewport.min, size);
            let paint = |font: &mut eui::FontAtlas| {
                let mut renderer = Renderer::new(font, None);
                renderer.push_clip(viewport);
                view.render(&mut renderer);
                renderer.into_mesh()
            };
            // Exclude first-use glyph/font initialization and text cache population.
            for _ in 0..3 {
                std::hint::black_box(paint(&mut font));
            }
            let misses_before = font.text_layout_cache_stats().1;
            let mut elapsed_us = Vec::new();
            let mut counts = (0, 0, 0, 0);
            for _ in 0..16 {
                let started = std::time::Instant::now();
                let mesh = paint(&mut font);
                elapsed_us.push(started.elapsed().as_secs_f64() * 1_000_000.);
                counts = (
                    mesh.glyphs.len(),
                    rendered_rasters(&mesh).len(),
                    mesh.vertices.len(),
                    mesh.indices.len(),
                );
                assert!(counts.0 > 0 && counts.1 > 0, "both names and images paint");
                match expected_counts {
                    Some(expected) => assert_eq!(
                        counts, expected,
                        "{mode:?}: screen-external entries must not grow glyph/raster/geometry output"
                    ),
                    None => expected_counts = Some(counts),
                }
                std::hint::black_box(mesh);
            }
            assert_eq!(
                font.text_layout_cache_stats().1,
                misses_before,
                "warm paints must not discover extra screen-external labels"
            );
            elapsed_us.sort_by(f64::total_cmp);
            measurements.push(serde_json::json!({
                "mode": format!("{mode:?}"), "entries": count,
                "glyphs": counts.0, "rasters": counts.1,
                "vertices": counts.2, "indices": counts.3,
                "render_into_mesh_us": { "samples": elapsed_us.len(),
                    "p50": elapsed_us[elapsed_us.len()/2], "p95": elapsed_us[15],
                    "min": elapsed_us[0] },
            }));
        }
    }
    let report = serde_json::json!({
        "scope": "warm ProjectAssetView::render + Renderer::into_mesh; CPU only; debug test profile; excludes model/catalog setup, layout, first font initialization, Native/AX, and GPU upload",
        "viewport": { "width": viewport.width(), "height": viewport.height() },
        "measurements": measurements,
    });
    let json = serde_json::to_string_pretty(&report).unwrap();
    println!("project_browser_fixed_viewport_paint={json}");
    if let Some(path) = std::env::var_os("CELL_PROJECT_BROWSER_PAINT_PROBE_OUTPUT") {
        std::fs::write(path, json).expect("write optional paint probe evidence");
    }
}
