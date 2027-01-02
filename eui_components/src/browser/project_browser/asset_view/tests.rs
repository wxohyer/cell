use eui::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
use super::*;
use crate::ProjectExplorerCapabilities;
use cell_graphics::paint_image::{PaintImage, RASTER_IMAGE_MODE};
use eui::FontAtlas;

fn image_item(key: &str) -> ProjectExplorerItem {
    ProjectExplorerItem {
        key: key.into(),
        parent_key: None,
        label: format!("{key}.png"),
        secondary: None,
        tooltip: None,
        kind: ProjectExplorerItemKind::Image,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities::default(),
    }
}

fn thumbnail() -> ProjectAssetThumbnail {
    ProjectAssetThumbnail {
        pixels: vec![255, 0, 0, 255, 0, 255, 0, 0].into(),
        width: 2,
        height: 1,
    }
}

#[test]
fn asset_virtual_items_keep_geometry_and_identity_across_mode_and_sort_and_match_keyboard() {
    let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
    view.set_semantics_context("project:a:revision:1".into());
    view.set_items(vec![image_item("b"), image_item("a")]);
    view.layout(Vec2::new(10., 20.), Vec2::new(400., 250.));
    let nodes = view.semantics_children();
    assert_eq!(nodes[0].bounds, view.item_bounds(0).unwrap());
    assert_eq!(nodes[0].owner, view.id());
    let target = nodes[0].id;
    view.set_mode(ProjectBrowserViewMode::List);
    view.set_items(vec![image_item("a"), image_item("b")]);
    assert_eq!(view.semantics_children()[0].id, target);
    let semantic = view
        .perform_semantics_action(target, &eui::SemanticsAction::Activate)
        .unwrap();
    let keyboard = view.apply_event_state(EventState {
        focus: true,
        text_edit: Some(eui::TextEditState {
            submit: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(semantic.actions, keyboard.actions);
    let context = view
        .perform_semantics_action(target, &eui::SemanticsAction::ShowContextMenu)
        .unwrap();
    assert_eq!(
        context
            .actions
            .iter()
            .map(|action| action.kind)
            .collect::<Vec<_>>(),
        vec![
            UiActionKind::SelectionChanged,
            UiActionKind::ContextRequested
        ]
    );
    view.set_items(vec![image_item("b")]);
    assert!(
        view.perform_semantics_action(target, &eui::SemanticsAction::Activate)
            .is_none()
    );
}

#[test]
fn actual_scroll_scene_reveals_virtual_asset_and_preserves_source_owner() {
    let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
    view.set_mode(ProjectBrowserViewMode::List);
    view.set_items(
        (0..8)
            .map(|index| image_item(&format!("a{index}")))
            .collect(),
    );
    let owner = view.id();
    let scroll = ScrollView::with_content(Box::new(view));
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(scroll));
    let size = Vec2::new(280., 120.);
    runtime.update(size);
    let tree = runtime.scene().semantics_tree().unwrap();
    let node = tree.find(owner).unwrap().children[7].clone();
    assert!(node.bounds.min.y >= 120.);
    assert_eq!(node.owner, owner);
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: node.id,
        action: eui::SemanticsAction::Focus,
    });
    let frame = runtime.update(size);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    let tree = runtime.scene().semantics_tree().unwrap();
    let visible = tree.find(node.id).unwrap();
    assert!(visible.bounds.min.y >= 0.);
    assert!(visible.bounds.max.y <= 120.);
    assert_eq!(visible.owner, owner);
    assert_eq!(runtime.scene().focused_widget(), Some(owner));
}

#[test]
fn browser_project_switch_with_identical_asset_keys_expires_virtual_targets() {
    fn model(root: &str) -> ProjectExplorerModel {
        let mut project = image_item(root);
        project.label = "Same project label".into();
        project.kind = ProjectExplorerItemKind::ProjectRoot;
        let mut folder = image_item("folder:UI");
        folder.kind = ProjectExplorerItemKind::Folder;
        folder.parent_key = Some(root.into());
        let mut asset = image_item("same-asset-id");
        asset.parent_key = Some("folder:UI".into());
        ProjectExplorerModel {
            generation: 1,
            state: ProjectExplorerState::Ready,
            items: vec![project, folder, asset],
            ..Default::default()
        }
    }
    let mut browser = ProjectBrowser::new();
    browser.set_model(model("project:A")).unwrap();
    assert!(browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "folder:UI".into()
    }));
    browser.layout(Vec2::ZERO, Vec2::new(800., 300.));
    let target = browser.asset_view().semantics_children()[0].id;
    browser.set_model(model("project:B")).unwrap();
    browser.layout(Vec2::ZERO, Vec2::new(800., 300.));
    assert_ne!(browser.asset_view().semantics_children()[0].id, target);
    assert!(
        browser
            .asset_view_mut()
            .perform_semantics_action(target, &eui::SemanticsAction::Activate)
            .is_none()
    );
    let target = browser.asset_view().semantics_children()[0].id;
    let mut next = model("project:B");
    next.generation = 2;
    browser.set_model(next).unwrap();
    assert!(
        browser
            .asset_view_mut()
            .perform_semantics_action(target, &eui::SemanticsAction::Activate)
            .is_none()
    );
}

#[test]
fn image_tiles_paint_the_supplied_raster_thumbnail() {
    let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
    view.set_items(vec![ProjectExplorerItem {
        key: "image".into(),
        parent_key: None,
        label: "checker.png".into(),
        secondary: None,
        tooltip: None,
        kind: ProjectExplorerItemKind::Image,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities::default(),
    }]);
    view.set_thumbnail(
        "image",
        ProjectAssetThumbnail {
            pixels: vec![255, 0, 0, 255, 0, 255, 0, 255].into(),
            width: 2,
            height: 1,
        },
    );
    view.layout(Vec2::ZERO, Vec2::new(180.0, 150.0));
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    view.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(mesh.paint_images.iter().any(|image| {
        matches!(
            image,
            PaintImage::Raster {
                width: 2,
                height: 1,
                ..
            }
        )
    }));
}

#[test]
fn list_images_and_textures_paint_shared_rgba_in_place_of_type_icons() {
    for kind in [
        ProjectExplorerItemKind::Image,
        ProjectExplorerItemKind::Texture,
        ProjectExplorerItemKind::Material,
        ProjectExplorerItemKind::Model,
    ] {
        let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
        let mut item = image_item("image");
        item.kind = kind;
        view.set_items(vec![item]);
        view.set_mode(ProjectBrowserViewMode::List);
        let thumbnail = thumbnail();
        view.set_thumbnail("image", thumbnail.clone());
        view.layout(Vec2::new(10.0, 20.0), Vec2::new(400.0, 100.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        view.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(matches!(
            mesh.paint_images.as_slice(),
            [PaintImage::Raster { pixels, width: 2, height: 1 }]
                if Arc::ptr_eq(pixels, &thumbnail.pixels)
        ));
        let mut icons = IconRequestCollector::new(view.bounds, 1.0);
        view.collect_icon_requests(&mut icons);
        assert!(icons.is_empty());
        let image_bounds = view.thumbnail_bounds(view.item_bounds(0).unwrap(), &thumbnail);
        assert!(image_bounds.max.x < view.label_bounds(0).unwrap().min.x);
    }
}

#[test]
fn thumbnail_checkerboard_preserves_alpha_aspect_and_ancestor_clipping() {
    for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
        for (width, height) in [(4, 1), (1, 4)] {
            let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
            view.set_items(vec![image_item("image")]);
            view.set_mode(mode);
            view.layout(Vec2::new(10.0, 20.0), Vec2::new(400.0, 160.0));
            let thumbnail = ProjectAssetThumbnail {
                pixels: vec![0; width as usize * height as usize * 4].into(),
                width,
                height,
            };
            let item = view.item_bounds(0).unwrap();
            let slot = view.thumbnail_slot(item);
            let image = view.thumbnail_bounds(item, &thumbnail);
            assert!(
                (image.width() / image.height() - width as f32 / height as f32).abs() < 0.0001
            );
            assert!(image.min.x >= slot.min.x && image.max.x <= slot.max.x);
            assert!(image.min.y >= slot.min.y && image.max.y <= slot.max.y);
            let clip = Rect::from_min_max(slot.min + Vec2::splat(1.0), slot.max);
            let mut font = FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            renderer.push_clip(clip);
            view.render_thumbnail(&mut renderer, item, &thumbnail);
            assert_eq!(
                renderer.clip_rect(),
                Some(clip),
                "thumbnail must restore its parent's clip"
            );
            let mesh = renderer.into_mesh();
            let raster_start = mesh
                .vertices
                .iter()
                .position(|vertex| vertex.mode == RASTER_IMAGE_MODE)
                .unwrap();
            let background = &mesh.vertices[..raster_start];
            assert!(
                background
                    .iter()
                    .any(|vertex| vertex.color == view.style.header_background)
            );
            assert!(
                background
                    .iter()
                    .any(|vertex| vertex.color == view.style.border)
            );
            assert!(
                mesh.vertices
                    .iter()
                    .all(|vertex| vertex.clip_min == clip.min && vertex.clip_max == clip.max)
            );
            let raster = &mesh.vertices[raster_start..];
            assert_eq!(raster.len(), 4);
            assert_eq!(raster[0].pos, image.min);
            assert_eq!(raster[2].pos, image.max);
            assert!(
                matches!(mesh.paint_images.as_slice(), [PaintImage::Raster { pixels, .. }] if pixels.iter().all(|channel| *channel == 0))
            );
        }
    }
}

#[test]
fn thumbnail_cache_snapshot_releases_stale_arcs_and_restores_fallback_icons() {
    let mut browser = ProjectBrowser::new();
    browser
        .asset_view_mut()
        .set_items(vec![image_item("image")]);
    browser
        .asset_view_mut()
        .layout(Vec2::ZERO, Vec2::new(160.0, 140.0));
    let thumbnail = thumbnail();
    browser.set_image_thumbnail("image", thumbnail.pixels.clone(), 2, 1);
    browser.set_image_thumbnail("stale", thumbnail.pixels.clone(), 2, 1);
    assert_eq!(Arc::strong_count(&thumbnail.pixels), 3);
    browser.retain_image_thumbnails(&["image".into()]);
    assert_eq!(Arc::strong_count(&thumbnail.pixels), 2);
    browser.asset_view_mut().mark_clean();
    browser.retain_image_thumbnails(&[]);
    assert_eq!(Arc::strong_count(&thumbnail.pixels), 1);
    let view = browser.asset_view();
    assert!(view.is_dirty());
    let mut icons = IconRequestCollector::new(view.bounds, 1.0);
    view.collect_icon_requests(&mut icons);
    assert_eq!(icons.len(), 1);
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    view.render(&mut renderer);
    assert!(renderer.into_mesh().paint_images.is_empty());
}

#[test]
fn malformed_replacement_clears_previous_thumbnail_instead_of_painting_stale_pixels() {
    for (width, height, pixels) in [
        (0, 1, vec![]),
        (2, 1, vec![0; 7]),
        (u32::MAX, u32::MAX, vec![]),
    ] {
        let mut view = ProjectAssetView::new(ProjectBrowserStyle::default());
        view.set_thumbnail("image", thumbnail());
        view.mark_clean();
        view.set_thumbnail(
            "image",
            ProjectAssetThumbnail {
                pixels: pixels.into(),
                width,
                height,
            },
        );
        assert!(view.thumbnails.is_empty());
        assert!(view.is_dirty());
    }
}

#[test]
fn visible_asset_entries_follow_scroll_and_hide_without_scanning_the_directory() {
    let mut items = vec![ProjectExplorerItem {
        kind: ProjectExplorerItemKind::ProjectRoot,
        ..image_item("root")
    }];
    items.extend((0..10_000).map(|index| ProjectExplorerItem {
        parent_key: Some("root".into()),
        ..image_item(&format!("image-{index:05}"))
    }));
    let mut browser = ProjectBrowser::new();
    browser
        .set_model(ProjectExplorerModel {
            can_undo: false,
            can_redo: false,
            generation: 1,
            state: ProjectExplorerState::Ready,
            title: "Images".into(),
            message: String::new(),
            items,
        })
        .unwrap();
    assert!(
        browser.visible_asset_entries().is_empty(),
        "unlaid-out views have no visible entries"
    );
    for mode in [ProjectBrowserViewMode::Tiles, ProjectBrowserViewMode::List] {
        browser.set_view_mode(mode);
        browser.layout(Vec2::new(40.0, 60.0), Vec2::new(800.0, 320.0));
        browser.panes.asset_scroll_mut().set_scroll_offset(Vec2::ZERO);
        let first = browser.visible_asset_entries();
        assert!(!first.is_empty() && first.len() < 30);
        assert_eq!(first[0].entry_key, "image-00000");
        assert!(
            first
                .iter()
                .all(|entry| entry.source_id == DEFAULT_SOURCE_ID)
        );
        browser
            .panes.asset_scroll_mut().set_scroll_offset(Vec2::new(0.0, 5_000.0));
        let scrolled = browser.visible_asset_entries();
        assert!(!scrolled.is_empty() && scrolled.len() < 30);
        assert!(!scrolled.iter().any(|entry| first.contains(entry)));
        let clip = browser.panes.asset_scroll().viewport_rect();
        let offset = browser.panes.asset_scroll().scroll_offset();
        let range = browser
            .asset_view()
            .visible_range(Rect::from_min_max(clip.min + offset, clip.max + offset), 1);
        assert_eq!(scrolled.len(), range.len());
        assert_eq!(
            scrolled[0].entry_key,
            browser.asset_view().items[range.start].key
        );
    }
    browser.set_asset_view_visible(false);
    assert!(browser.visible_asset_entries().is_empty());
    browser.set_asset_view_visible(true);
    browser.layout(Vec2::ZERO, Vec2::new(800.0, browser.style.style.header_height));
    assert!(browser.visible_asset_entries().is_empty());
}
