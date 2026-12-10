use super::*;

#[test]
fn selection_tools_preserve_other_slots_and_exclude_descendant_moves() {
    let (views, _, id) = canvas_fixture();
    let root = views.state.borrow().document.as_ref().unwrap().root;
    views.set_selections(Some(id), vec![id, root]);
    let s = views.state.borrow();
    assert!(
        selected_move_roots(&s).is_empty(),
        "root selection cannot move the viewport root"
    );
    drop(s);
    views.set_selection(Some(id));
    let mut s = views.state.borrow_mut();
    AuthorView::select(
        &mut s,
        Some(root),
        eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(s.selected_nodes.len(), 2);
    AuthorView::select(
        &mut s,
        Some(root),
        eui::UiModifiers {
            command: true,
            ..Default::default()
        },
    );
    assert_eq!(s.selected_nodes, vec![id]);
    let original = *s.document.as_ref().unwrap().layout(id).unwrap();
    let changed = edit_field(original, "宽度", "50%").unwrap();
    if let (
        StoredSlot::Anchor {
            item: a,
            x: ax,
            y: ay,
            ..
        },
        StoredSlot::Anchor {
            item: b,
            x: bx,
            y: by,
            ..
        },
    ) = (original, changed)
    {
        assert_eq!(a.height, b.height);
        assert_eq!(a.margin, b.margin);
        assert_eq!((ax, ay), (bx, by));
    } else {
        panic!();
    }
}
#[test]
fn presets_and_unit_conversion_require_current_geometry_and_keep_rect() {
    let (views, _, id) = canvas_fixture();
    views.set_selection(Some(id));
    let mut s = views.state.borrow_mut();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    let original = *s.document.as_ref().unwrap().layout(id).unwrap();
    for preset in [
        "左上",
        "上中",
        "右上",
        "左中",
        "居中",
        "右中",
        "左下",
        "下中",
        "右下",
        "横拉伸",
        "纵拉伸",
        "全拉伸",
    ] {
        assert!(
            lower_layout_tool(&s, "锚点预设", preset, Some(lease)).is_ok(),
            "{preset}"
        );
    }
    let percent = lower_layout_tool(&s, "宽度单位", "%", Some(lease)).unwrap()[0].1;
    assert!(
        matches!(percent, StoredSlot::Anchor { item: StoredItemLayout { width: StoredLength::Percent(v), .. }, .. } if (v - 0.125).abs() < 0.00001)
    );
    let auto = lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).unwrap()[0].1;
    assert!(matches!(
        auto,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Auto,
                ..
            },
            ..
        }
    ));
    assert!(lower_layout_tool(&s, "宽度单位", "%", None).is_err());
    cycle_viewport(&mut s);
    assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
    assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), original);
    s.read_only = true;
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_err());
}
#[test]
fn multi_selection_field_edit_preserves_distinct_values_and_group_move_offsets_parent_once() {
    use ui_editor::layout_document::UiLayoutNode;
    let (views, _, id) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let panel = UiLayoutNode::new("AnchorPanel");
    let parent = panel.id;
    doc.add_node(
        doc.root,
        1,
        panel,
        eui::AnchorSlot::default().into_stored(),
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    doc.reparent(
        id,
        parent,
        0,
        ui_editor::layout_document::ReparentLayout::Preserve,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selections(Some(id), vec![id, parent]);
    let s = views.state.borrow();
    let roots = selected_move_roots(&s);
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].0, parent);
    let fields = inspector_fields(&s);
    assert_eq!(
        fields.iter().find(|(key, _)| key == "宽度").unwrap().1,
        "多个值"
    );
    let document = s.document.as_ref().unwrap();
    let edits: Vec<_> = s
        .selected_nodes
        .iter()
        .map(|node| {
            (
                *node,
                edit_field(*document.layout(*node).unwrap(), "宽度", "240px").unwrap(),
            )
        })
        .collect();
    for (node, slot) in edits {
        let before = document.layout(node).unwrap().item().unwrap();
        let after = slot.item().unwrap();
        assert_eq!(after.width, StoredLength::Pixels(240.));
        assert_eq!(after.height, before.height);
        assert_eq!(after.margin, before.margin);
    }
}
#[test]
fn keep_rect_stretch_rejects_overflow_and_reset_remains_explicit() {
    let (views, _, id) = canvas_fixture();
    views.set_selection(Some(id));
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let mut slot = *doc.layout(id).unwrap();
    if let StoredSlot::Anchor { x, .. } = &mut slot {
        *x = StoredAnchorAxis::Point {
            at: 0.,
            offset: -20.,
        };
    }
    doc.set_layout(
        id,
        slot,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let mut s = views.state.borrow_mut();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_err());
    s.preset_keep_rect = false;
    assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_ok());
    s.canvas.viewport.x = 0.;
    let viewport = s.canvas.viewport;
    s.preview.as_mut().unwrap().arrange(viewport).unwrap();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(lower_layout_tool(&s, "宽度单位", "%", Some(lease)).is_err());
    assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), slot);
}
#[test]
fn overlay_and_linear_units_use_real_layout_and_grow_is_not_silently_cleared() {
    for tag in ["OverlayPanel", "HBox", "VBox"] {
        let (views, _, id) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&doc.root).unwrap().tag = tag.into();
        let item = StoredItemLayout {
            width: StoredLength::Pixels(100.),
            height: StoredLength::Pixels(40.),
            ..Default::default()
        };
        let slot = if tag == "OverlayPanel" {
            StoredSlot::Overlay {
                item,
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            }
        } else {
            StoredSlot::Linear {
                item,
                grow: 0.,
                cross_align: StoredAlign::Start,
            }
        };
        doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = slot;
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selection(Some(id));
        let s = views.state.borrow();
        assert!(s.error.is_none(), "{tag}: {:?}", s.error);
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        for key in ["宽度单位", "高度单位"] {
            let edits = lower_layout_tool(&s, key, "%", Some(lease))
                .unwrap_or_else(|error| panic!("{tag} {key}: {error}"));
            assert_eq!(edits.len(), 1);
        }
        assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
    }
    let (views, _, id) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    doc.nodes.get_mut(&doc.root).unwrap().tag = "HBox".into();
    doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = StoredSlot::Linear {
        item: StoredItemLayout {
            width: StoredLength::Auto,
            height: StoredLength::Pixels(40.),
            ..Default::default()
        },
        grow: 1.,
        cross_align: StoredAlign::Start,
    };
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selection(Some(id));
    let s = views.state.borrow();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(
        lower_layout_tool(&s, "宽度单位", "px", Some(lease))
            .unwrap_err()
            .contains("Grow")
    );
    assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_ok());
    assert!(matches!(
        s.document.as_ref().unwrap().layout(id).unwrap(),
        StoredSlot::Linear { grow: 1., .. }
    ));
}
#[test]
fn canvas_group_drag_submits_one_batch_and_keeps_document_immutable() {
    use ui_editor::layout_document::UiLayoutNode;
    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let node = UiLayoutNode::new("Button");
    let second = node.id;
    let second_slot = translated_slot(*doc.layout(first).unwrap(), Vec2::new(200., 0.));
    doc.add_node(
        doc.root,
        1,
        node,
        second_slot,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selections(Some(first), vec![first, second]);
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert!(views.drain_actions().is_empty());
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    let actions = views.drain_actions();
    let [
        UiAuthorAction::SetSlots {
            edits,
            revision: 8,
            generation: Some(_),
            ..
        },
    ] = actions.as_slice()
    else {
        panic!("{actions:?}");
    };
    assert_eq!(edits.len(), 2);
    let s = views.state.borrow();
    let doc = s.document.as_ref().unwrap();
    for (id, slot) in edits {
        assert_eq!(
            *slot,
            translated_slot(*doc.layout(*id).unwrap(), Vec2::new(25., 15.))
        );
    }
    assert_eq!(doc.layout(second), Some(&second_slot));
}
#[test]
fn dragging_selected_linear_descendant_moves_selected_ancestor_once() {
    use ui_editor::layout_document::{ReparentLayout, UiLayoutNode};
    let (views, mut scene, child) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let node = UiLayoutNode::new("VBox");
    let parent = node.id;
    let slot = StoredSlot::Anchor {
        item: StoredItemLayout {
            width: StoredLength::Pixels(300.),
            height: StoredLength::Pixels(200.),
            ..Default::default()
        },
        x: Default::default(),
        y: Default::default(),
        pivot: [0., 0.],
    };
    doc.add_node(
        doc.root,
        1,
        node,
        slot,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let child_slot = StoredSlot::Linear {
        item: StoredItemLayout {
            width: StoredLength::Pixels(100.),
            height: StoredLength::Pixels(40.),
            ..Default::default()
        },
        grow: 0.,
        cross_align: StoredAlign::Start,
    };
    doc.reparent(
        child,
        parent,
        0,
        ReparentLayout::Explicit(child_slot),
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selections(Some(child), vec![child, parent]);
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    assert_eq!(
        edits,
        &vec![(parent, translated_slot(slot, Vec2::new(25., 15.)))]
    );
    assert_eq!(
        views
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .layout(child),
        Some(&child_slot)
    );
}
#[test]
fn remaining_slot_fields_validate_and_preserve_independent_values() {
    let item = StoredItemLayout {
        margin: [1., 2., 3., 4.],
        ..Default::default()
    };
    let grid = StoredSlot::Grid {
        row: 2,
        column: 3,
        item,
        horizontal: StoredAlign::End,
        vertical: StoredAlign::Center,
    };
    assert!(matches!(
        edit_field(grid, "行", "5"),
        Some(StoredSlot::Grid {
            row: 5,
            column: 3,
            horizontal: StoredAlign::End,
            vertical: StoredAlign::Center,
            ..
        })
    ));
    assert!(edit_field(grid, "列", "65536").is_none());
    assert!(edit_field(grid, "行", "-1").is_none());
    assert!(edit_field(grid, "水平对齐", "Center").is_some());
    let wrap = StoredSlot::Wrap { item };
    assert_eq!(
        edit_field(wrap, "宽度", "35%")
            .unwrap()
            .item()
            .unwrap()
            .margin,
        item.margin
    );
    let dock = StoredSlot::Dock {
        region: StoredDockRegion::Left,
        size: StoredDockSize::Pixels(100.),
        min_size: 20.,
        max_size: Some(300.),
        resizable: true,
        item,
        horizontal: StoredAlign::End,
        vertical: StoredAlign::Center,
    };
    assert!(matches!(
        edit_field(dock, "区域尺寸", "0.5fr"),
        Some(StoredSlot::Dock {
            size: StoredDockSize::Fraction(0.5),
            min_size: 20.,
            max_size: Some(300.),
            resizable: true,
            ..
        })
    ));
    assert!(edit_field(dock, "区域尺寸", "NaNfr").is_none());
    assert!(edit_field(dock, "区域最大尺寸", "10").is_none());
    let center = edit_field(dock, "停靠区域", "Center").unwrap();
    assert!(matches!(
        center,
        StoredSlot::Dock {
            region: StoredDockRegion::Center,
            size: StoredDockSize::Pixels(0.),
            min_size: 0.,
            max_size: None,
            resizable: false,
            ..
        }
    ));
    assert_eq!(center.item(), Some(item));
    assert!(
        !slot_field_specs(center)
            .iter()
            .any(|field| field.label == "区域尺寸")
    );
    for region in ["Top", "Bottom", "Left", "Right"] {
        let edge = edit_field(center, "停靠区域", region).unwrap();
        assert!(matches!(
            edge,
            StoredSlot::Dock {
                size: StoredDockSize::Pixels(120.),
                min_size: 0.,
                max_size: None,
                resizable: false,
                horizontal: StoredAlign::End,
                vertical: StoredAlign::Center,
                ..
            }
        ));
        assert_eq!(edge.item(), Some(item));
    }
    assert!(matches!(
        edit_field(dock, "停靠区域", "Right"),
        Some(StoredSlot::Dock {
            size: StoredDockSize::Pixels(100.),
            min_size: 20.,
            max_size: Some(300.),
            resizable: true,
            ..
        })
    ));
}

fn remaining_grid_document() -> (LayoutDocument, Vec<UiNodeId>) {
    use ui_editor::layout_document::UiLayoutNode;
    let mut root = UiLayoutNode::new("UniformGridPanel");
    root.attributes.insert("cell-size".into(), "200 100".into());
    root.attributes.insert("columns".into(), "2".into());
    let mut doc = LayoutDocument::new("Grid fields", root);
    let mut ids = Vec::new();
    for column in 0..2 {
        let id = doc
            .add_node(
                doc.root,
                column as usize,
                UiLayoutNode::new("Button"),
                StoredSlot::Grid {
                    row: 0,
                    column,
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(80.),
                        height: StoredLength::Pixels(30.),
                        margin: [column as f32, 0., 0., 0.],
                        ..Default::default()
                    },
                    horizontal: if column == 0 {
                        StoredAlign::Start
                    } else {
                        StoredAlign::End
                    },
                    vertical: StoredAlign::Start,
                },
                &WidgetFactoryRegistry::new(),
                LayoutBudget::default(),
            )
            .unwrap();
        ids.push(id);
    }
    (doc, ids)
}

#[test]
fn grid_conversion_uses_cell_basis_and_rejects_auto_and_old_viewport() {
    let (doc, ids) = remaining_grid_document();
    let views = UiAuthorViews::new();
    views.set_document(Some(Arc::new(doc.clone())), 12);
    views.set_selection(Some(ids[0]));
    let mut canvas = views.canvas_widget();
    canvas.layout(Vec2::ZERO, Vec2::new(800., 600.));
    let lease = views.geometry_generation().unwrap();
    let edits = lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).unwrap();
    assert_eq!(edits[0].1.item().unwrap().width, StoredLength::Percent(0.4));
    // 首次 Fullscreen 宿主尺寸为 800×600，因此第一个固定预设的几何相同；
    // 下一个预设才会改变实际宿主尺寸。
    cycle_viewport(&mut views.state.borrow_mut());
    cycle_viewport(&mut views.state.borrow_mut());
    assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).is_err());
    let mut auto = doc;
    auto.nodes
        .get_mut(&auto.root)
        .unwrap()
        .attributes
        .remove("cell-size");
    views.set_document(Some(Arc::new(auto)), 13);
    let generation = views.geometry_generation();
    assert_eq!(
        lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", generation).unwrap()[0]
            .1
            .item()
            .unwrap()
            .width,
        StoredLength::Auto
    );
    assert_eq!(
        lower_layout_tool(&views.state.borrow(), "宽度单位", "px", generation).unwrap()[0]
            .1
            .item()
            .unwrap()
            .width,
        StoredLength::Pixels(80.)
    );
    assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "px", Some(lease)).is_err());
    assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", Some(lease)).is_err());
    assert!(
        lower_layout_tool(
            &views.state.borrow(),
            "宽度单位",
            "%",
            views.geometry_generation()
        )
        .is_err()
    );
}

#[test]
fn grid_canvas_requires_cell_coordinates_for_moves_but_supports_resize() {
    let (doc, ids) = remaining_grid_document();
    let views = UiAuthorViews::new();
    views.set_document(Some(Arc::new(doc)), 12);
    // 将测试控件置于可见客户区内，避开标尺覆盖区域。
    views.state.borrow_mut().canvas.pan = Vec2::new(24., 24.);
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    let size = Vec2::new(600., 400.);
    scene.update(size, eui::UiInput::default());
    let (bounds, origin) = {
        let state = views.state.borrow();
        (
            state.preview.as_ref().unwrap().geometry().unwrap().nodes[&ids[0]].actual_bounds,
            state.canvas.pan,
        )
    };
    assert_eq!(bounds.size(), Vec2::new(80., 30.));
    let interior = origin + bounds.min + Vec2::new(20., 10.);
    scene.update(size, pointer(interior, true, false));
    assert_eq!(views.state.borrow().selected, Some(ids[0]));
    views.drain_actions();
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_none()
    );
    scene.update(size, pointer(interior + Vec2::new(20., 10.), false, true));
    assert!(views.drain_actions().is_empty());
    let handle = origin + bounds.max - Vec2::new(1., 1.);
    scene.update(size, pointer(handle, true, false));
    assert_eq!(views.state.borrow().selected, Some(ids[0]));
    views.drain_actions();
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_some_and(|drag| drag.resize)
    );
    scene.update(size, pointer(handle + Vec2::new(10., 10.), false, false));
    scene.update(size, pointer(handle + Vec2::new(10., 10.), false, true));
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetSlot { node, slot: StoredSlot::Grid { row: 0, column: 0, item: StoredItemLayout { width: StoredLength::Pixels(90.), height: StoredLength::Pixels(40.), .. }, .. }, .. }] if *node == ids[0])
    );
}
#[test]
fn dock_center_to_edge_default_remains_visible_in_real_preview() {
    use ui_editor::layout_document::UiLayoutNode;
    let registry = WidgetFactoryRegistry::new();
    for region in ["Top", "Bottom", "Left", "Right"] {
        let mut doc = LayoutDocument::new("Dock region edit", UiLayoutNode::new("DockPanel"));
        let slot = edit_field(
            StoredSlot::dock(StoredDockRegion::Center),
            "停靠区域",
            region,
        )
        .unwrap();
        let id = doc
            .add_node(
                doc.root,
                0,
                UiLayoutNode::new("Button"),
                slot,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let mut preview =
            LayoutPreview::build(&doc, 1, &registry, LayoutBudget::default()).unwrap();
        preview.arrange(Vec2::new(600., 400.)).unwrap();
        let geometry = &preview.geometry().unwrap().nodes[&id];
        assert!(geometry.visible);
        assert!(
            geometry.actual_bounds.width() > 0. && geometry.actual_bounds.height() > 0.,
            "{region}: {:?}",
            geometry.actual_bounds
        );
    }
}
#[test]
fn author_surface_is_orthogonal_and_cancels_only_canvas_draft() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(55., 44.), false, false));
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    let root = views.state.borrow().document.as_ref().unwrap().root;
    views
        .state
        .borrow_mut()
        .actions
        .push(UiAuthorAction::Save { root, revision: 7 });
    assert!(views.set_surface(UiAuthorSurface::Logic));
    views.cancel_canvas_drafts(&mut scene);
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    assert_eq!(views.mode(), UiAuthorMode::Design);
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Save { revision: 7, .. }]
    ));
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    assert!(views.drain_actions().is_empty());
    assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
    assert!(palette_command(&views.state.borrow(), 0).is_none());
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    assert_eq!(views.surface(), UiAuthorSurface::Logic);
    assert!(views.set_surface(UiAuthorSurface::Layout));
    assert_eq!(views.mode(), UiAuthorMode::Preview);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn behavior_entries_use_domain_widget_capabilities() {
    use ui_editor::layout_document::UiLayoutNode;
    for (tag, expected) in [
        ("Button", vec!["ui.activate"]),
        ("TextInput", vec!["ui.value_changed", "ui.submitted"]),
        ("Label", vec![]),
    ] {
        let root = UiLayoutNode::new(tag);
        let id = root.id;
        let document = LayoutDocument::new("capabilities", root);
        let events = behavior_events(&document, Some(id));
        assert_eq!(
            events
                .iter()
                .map(|event| event.host_event.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let owner_events = behavior_events(&document, None);
        assert_eq!(
            owner_events
                .iter()
                .map(|event| event.host_event.as_str())
                .collect::<Vec<_>>(),
            vec!["ui.mount", "ui.unmount"]
        );
    }
}
#[test]
fn logic_surface_rejects_preview_input_and_automation_without_runtime_mutation() {
    use crate::author_preview::automation::PreviewAutomationTarget;
    let (views, mut scene, node) = text_preview_fixture();
    let observation = views.observe_preview_automation().unwrap();
    let inner = observation
        .nodes
        .iter()
        .find(|item| item.source == node)
        .unwrap();
    let target = PreviewAutomationTarget {
        generation: observation.generation,
        source: node,
        target: inner.target,
    };
    views.set_surface(UiAuthorSurface::Logic);
    assert!(
        views
            .perform_preview_automation(
                &target,
                eui::SemanticsAction::SetValue("wrong".into()),
                true
            )
            .is_err()
    );
    scene.update_with_event(
        Vec2::new(600., 400.),
        Default::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "wrong".into(),
        }),
    );
    assert_eq!(preview_text(&views, node), "original");
    assert!(views.clipboard_context().is_none());
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.mode(), UiAuthorMode::Preview);
}

