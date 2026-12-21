//! 编辑器层级树控件的选区、滚动布局、右键菜单、重命名与拖拽回归测试。

use super::*;
use cell_id::IdGeneratorExt;
fn context() -> HierarchyContext {
    HierarchyContext {
        subdocument: None,
        project: cell_id::SystemIdGenerator.generate(),
        asset: cell_id::SystemIdGenerator.generate(),
        project_revision: ProjectRevision::new(1),
        document_revision: 1,
    }
}
fn roots() -> Vec<TreeNode> {
    let mut a = TreeNode::new("A").with_key("a");
    a.children.push(TreeNode::new("Child").with_key("child"));
    vec![
        a,
        TreeNode::new("B").with_key("b"),
        TreeNode::new("C").with_key("c"),
    ]
}
#[test]
fn borrowed_icon_comparison_matches_legacy_debug_equality() {
    use std::sync::Arc;

    const SVG: &str = r#"<svg viewBox="0 0 8 8"><path d="M0 0L8 8"/></svg>"#;
    const OTHER_SVG: &str = r#"<svg viewBox="0 0 8 8"><path d="M0 8L8 0"/></svg>"#;
    let first = TreeNodeIcon::Svg(Arc::new(SVG.parse().unwrap()));
    let equal = TreeNodeIcon::Svg(Arc::new(SVG.parse().unwrap()));
    let TreeNodeIcon::Svg(first_svg) = &first else {
        unreachable!()
    };
    let TreeNodeIcon::Svg(equal_svg) = &equal else {
        unreachable!()
    };
    assert!(!Arc::ptr_eq(first_svg, equal_svg));
    assert_eq!(format!("{first:?}"), format!("{equal:?}"));

    let mut icons = vec![
        None,
        Some(TreeNodeIcon::reference(eui::IconRef::from_static(
            "cell/widgets/label",
        ))),
        Some(TreeNodeIcon::reference(
            eui::IconRef::parse("cell/widgets/label").unwrap(),
        )),
        Some(TreeNodeIcon::reference(eui::IconRef::from_static(
            "cell/widgets/button",
        ))),
        Some(first.clone()),
        Some(equal.clone()),
        Some(TreeNodeIcon::Svg(Arc::new(OTHER_SVG.parse().unwrap()))),
        Some(TreeNodeIcon::SvgStroke {
            icon: Arc::clone(equal_svg),
            width: 1.0,
        }),
    ];
    for glyph in [
        "", "A", "中文", "🙂", "\n", "\\n", "\t\0", "\"\\", "é", "e\u{301}",
    ] {
        icons.push(Some(TreeNodeIcon::glyph(glyph)));
    }
    // 直接构造公开变体；svg_stroke() 会限制宽度，
    // 从而掩盖既有 NaN 和有符号零的比较用例。
    for width in [
        1.0,
        2.0,
        f32::NAN,
        f32::from_bits(0x7fc0_0001),
        0.0,
        -0.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        icons.push(Some(TreeNodeIcon::SvgStroke {
            icon: Arc::clone(first_svg),
            width,
        }));
    }
    for a in &icons {
        for b in &icons {
            assert_eq!(
                same_icon(a, b),
                format!("{a:?}") == format!("{b:?}"),
                "legacy comparison differs for {a:?} and {b:?}"
            );
        }
    }
}
#[test]
fn blueprint_hierarchy_scroll_viewport_stays_in_slot_and_keeps_all_rows() {
    let views = HierarchyViews::new();
    let mut widget = Hierarchy::new(HierarchyKind::Blueprint, views.shared.clone());
    let context = context();
    let nodes: Vec<_> = (0..200)
        .map(|index| TreeNode::new("Print String").with_key(format!("node-{index}")))
        .collect();
    widget.sync(Some(context), &nodes, None, false, Default::default());
    let mut scene = eui::UiScene::new(widget);
    let widget = scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<Hierarchy>()
        .unwrap();

    // 这些分组内容槽有意小于首选高度；
    // 调整尺寸时不能让视口随行数继续增长。
    for slot in [
        Rect::from_min_max(Vec2::new(32., 96.), Vec2::new(272., 416.)),
        Rect::from_min_max(Vec2::new(32., 128.), Vec2::new(272., 272.)),
    ] {
        widget.scroll.set_scroll_offset(Vec2::ZERO);
        widget.arrange_in_slot(slot);
        let viewport = widget.scroll.viewport_rect();
        assert_eq!(widget.bounds(), slot);
        assert_eq!(widget.scroll.bounds(), slot);
        assert!(viewport.width() > 0. && viewport.height() > 0.);
        assert!(contains(slot, viewport.min) && contains(slot, viewport.max));
        assert!(same_roots(widget.tree().roots(), &nodes));
        assert_eq!(widget.tree().roots().len(), 200);
        let content_bounds = widget.tree().bounds();
        assert!(content_bounds.height() > viewport.height());
        let last = widget.tree().row_bounds_for_key("node-199").unwrap();
        assert!(last.max.y > viewport.max.y);

        widget
            .scroll
            .set_scroll_offset(Vec2::new(0., content_bounds.height()));
        let offset = widget.scroll.scroll_offset();
        assert!(offset.y > 0.);
        assert_eq!(widget.scroll.viewport_rect(), viewport);
        assert_eq!(widget.tree().bounds(), content_bounds);
        assert!(last.min.y - offset.y >= viewport.min.y);
        assert!(last.max.y - offset.y <= viewport.max.y);
        assert_eq!(widget.context, Some(context));
        assert!(views.take_actions().is_empty());
    }
}
#[test]
fn ui_hierarchy_row_insets_stay_equal_when_the_scrollbar_appears() {
    let views = HierarchyViews::new();
    let mut widget = Hierarchy::new(HierarchyKind::Ui, views.shared.clone());
    let nodes: Vec<_> = (0..8)
        .map(|index| TreeNode::new("Button").with_key(format!("node-{index}")))
        .collect();
    widget.sync(
        Some(context()),
        &nodes,
        Some("node-0"),
        false,
        Default::default(),
    );

    let mut scene = eui::UiScene::new(widget);
    for (height, overflows) in [(320., false), (120., true)] {
        let size = Vec2::new(240., height);
        scene.update(size, Default::default());
        let widget = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert_eq!(widget.tree().primary_key(), Some("node-0"));
        let row = widget.tree().row_bounds_for_key("node-0").unwrap();
        let scrollbar = &widget.scroll.style().scrollbar;
        let viewport = widget.scroll.viewport_rect();
        assert_eq!(row.min.x - widget.bounds().min.x, 12.);
        assert_eq!(widget.bounds().max.x - row.max.x, 12.);
        assert!(row.max.x < viewport.max.x - scrollbar.padding - scrollbar.thickness);
        assert_eq!(
            widget.tree().bounds().height() > viewport.height(),
            overflows
        );
    }

    let widget = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let viewport = widget.scroll.viewport_rect();
    let scrollbar = &widget.scroll.style().scrollbar;
    let thumb = Vec2::new(
        viewport.max.x - scrollbar.padding - scrollbar.thickness * 0.5,
        viewport.min.y + scrollbar.padding + 12.,
    );
    let end = thumb + Vec2::new(0., 60.);
    for (position, pressed, down, up) in [
        (thumb, false, false, false),
        (thumb, true, true, false),
        (end, true, false, false),
        (end, false, false, true),
    ] {
        scene.update(
            Vec2::new(240., 120.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed,
                    released: up,
                }),
                pointer_pressed: down,
                ..Default::default()
            },
        );
    }
    let widget = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert!(widget.scroll.scroll_offset().y > 0.);
    assert_eq!(widget.tree().primary_key(), Some("node-0"));
}
fn fixture(kind: HierarchyKind) -> (HierarchyViews, eui::UiScene, HierarchyContext) {
    let views = HierarchyViews::new();
    let mut widget = Hierarchy::new(kind, views.shared.clone());
    let context = context();
    widget.sync(Some(context), &roots(), None, true, Default::default());
    let mut scene = eui::UiScene::new(widget);
    scene.update(Vec2::new(240., 280.), Default::default());
    (views, scene, context)
}
#[test]
fn all_editor_hierarchies_keep_full_width_hits_and_aligned_label_slots() {
    for kind in [
        HierarchyKind::Ui,
        HierarchyKind::Scene,
        HierarchyKind::Blueprint,
    ] {
        let (views, mut scene, _) = fixture(kind);
        let tree = scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree();
        let style = tree.style();
        assert!(style.compact_indicators);
        assert_eq!(
            (
                style.font_size,
                style.indent,
                style.icon_size,
                style.icon_gap
            ),
            (13., 8., 16., 4.)
        );
        let parent = tree.row_bounds_for_key("a").unwrap();
        let child = tree.row_bounds_for_key("child").unwrap();
        assert_eq!(parent.height(), 22.);
        assert_eq!(child.min, Vec2::new(parent.min.x, parent.max.y));
        assert_eq!(child.max.x, parent.max.x);
        let parent_label = tree.label_bounds_for_key("a").unwrap();
        let child_label = tree.label_bounds_for_key("child").unwrap();
        assert_eq!(parent_label.min.x - parent.min.x, 20.);
        assert_eq!(child_label.min.x - parent_label.min.x, 8.);
        assert_eq!(
            tree.key_at(Vec2::new(child.max.x - 1., child.max.y - 1.)),
            Some("child")
        );

        let arrow = Vec2::new(parent.min.x + 8., parent.min.y + parent.height() * 0.5);
        pointer(&views, &mut scene, arrow, true, false);
        pointer(&views, &mut scene, arrow, false, true);
        let tree = scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree();
        assert!(tree.row_bounds_for_key("child").is_none());
    }
}

#[test]
fn selected_new_ui_child_reveals_its_path_after_insertion() {
    let (views, mut scene, context) = fixture(HierarchyKind::Ui);
    let tree = views.tree_id(HierarchyKind::Ui).unwrap();
    scene.with_widget_mut_preserving_structure(tree, |widget| {
        let tree = widget.as_any_mut().downcast_mut::<TreeView>().unwrap();
        tree.set_node_expanded(tree.roots()[0].id, false);
    });
    let mut updated = roots();
    updated[0].children[0].add_child(TreeNode::new("Button").with_key("new"));
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: updated,
            writable: true,
            paste_targets: Default::default(),
        },
        Some("new"),
    );
    scene.update(Vec2::new(240., 280.), Default::default());
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert_eq!(view.tree().primary_key(), Some("new"));
    assert!(view.tree().row_bounds_for_key("new").is_some());
}
fn point(scene: &eui::UiScene, key: &str, fraction: f32) -> Vec2 {
    let w = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let r = w.tree().row_bounds_for_key(key).unwrap();
    Vec2::new(r.min.x + 80., r.min.y + r.height() * fraction) - w.scroll.scroll_offset()
}
fn pointer(
    views: &HierarchyViews,
    scene: &mut eui::UiScene,
    position: Vec2,
    down: bool,
    up: bool,
) {
    let frame = scene.update(
        Vec2::new(240., 280.),
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: !up,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        },
    );
    for action in frame.actions {
        views.handle_action(&action, scene);
    }
}
fn click_with_modifiers(
    views: &HierarchyViews,
    scene: &mut eui::UiScene,
    position: Vec2,
    modifiers: input::UiModifiers,
) {
    for released in [false, true] {
        let frame = scene.update(
            Vec2::new(240., 280.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: !released,
                    released,
                }),
                pointer_pressed: !released,
                modifiers,
                ..Default::default()
            },
        );
        for action in frame.actions {
            views.handle_action(&action, scene);
        }
    }
}

fn open_menu(views: &HierarchyViews, scene: &mut eui::UiScene, key: &str) {
    let position = point(scene, key, 0.5);
    let frame = scene.update(
        Vec2::new(240., 280.),
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: true,
                ..Default::default()
            }),
            secondary_pointer_pressed: true,
            ..Default::default()
        },
    );
    for action in frame.actions {
        views.handle_action(&action, scene);
    }
}

fn menu_action(scene: &eui::UiScene, command: HierarchyCommand) -> UiAction {
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let (id, _) = view
        .context_menu_items
        .iter()
        .find(|(_, candidate)| **candidate == command)
        .unwrap();
    UiAction::new(view.context_menu.id(), UiActionKind::Activated).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(eui::UiSelectionKey::StableId(*id)),
        },
    )
}

#[test]
fn unchanged_or_stale_duplicate_affordances_do_not_dirty_the_scene() {
    let (views, mut scene, context) = fixture(HierarchyKind::Scene);
    let size = Vec2::new(240., 280.);
    for _ in 0..8 {
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(context),
            BTreeMap::new(),
        );
        let frame = scene.update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
    }
    let reasons = BTreeMap::from([("a".into(), "has a binding".into())]);
    views.set_duplicate_disabled_reasons(
        &mut scene,
        HierarchyKind::Scene,
        Some(context),
        reasons.clone(),
    );
    scene.update(size, Default::default());
    for _ in 0..8 {
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(context),
            reasons.clone(),
        );
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(HierarchyContext {
                document_revision: context.document_revision + 1,
                ..context
            }),
            BTreeMap::new(),
        );
        let frame = scene.update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
    }
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .duplicate_disabled_reasons,
        reasons
    );
}

#[test]
fn changed_duplicate_affordances_refresh_the_open_menu_and_clear_back_to_enabled() {
    let (views, mut scene, context) = fixture(HierarchyKind::Scene);
    open_menu(&views, &mut scene, "a");
    let duplicate = |scene: &eui::UiScene| {
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let item = view
            .context_menu
            .items()
            .iter()
            .find(|item| item.label.starts_with("生成副本"))
            .unwrap();
        (item.enabled, item.label.clone())
    };
    assert_eq!(duplicate(&scene), (true, "生成副本".into()));
    views.set_duplicate_disabled_reasons(
        &mut scene,
        HierarchyKind::Scene,
        Some(context),
        BTreeMap::from([("a".into(), "子树含场景逻辑绑定目标".into())]),
    );
    let (enabled, label) = duplicate(&scene);
    assert!(!enabled);
    assert!(label.contains("场景逻辑绑定目标"));
    views.set_duplicate_disabled_reasons(
        &mut scene,
        HierarchyKind::Scene,
        Some(context),
        BTreeMap::new(),
    );
    assert_eq!(duplicate(&scene), (true, "生成副本".into()));
}

#[test]
fn copy_and_duplicate_reasons_refresh_independently_for_the_open_selection() {
    use HierarchyCommand::{Copy, Cut, Delete, Duplicate, Paste, Rename};
    let kind = HierarchyKind::Blueprint;
    let (views, mut scene, context) = fixture(kind);
    let keys = ["b".into(), "c".into()];
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind,
            context: Some(context),
            roots: roots(),
            writable: true,
            paste_targets: ["c".into()].into_iter().collect(),
        },
        None,
    );
    views.set_selection(&mut scene, kind, &keys, Some("b"));
    open_menu(&views, &mut scene, "c");
    views.take_actions();
    let item = |scene: &eui::UiScene, command| {
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(view.context_menu.is_visible());
        let item = view
            .context_menu
            .items()
            .iter()
            .find(|item| view.context_menu_items[&item.id] == command)
            .unwrap();
        (item.enabled, item.label.clone())
    };
    let before = menu_action(&scene, Copy);
    views.set_copy_disabled_reasons(
        &mut scene,
        kind,
        Some(context),
        BTreeMap::from([("b".into(), "不可复制".into())]),
    );
    assert_eq!(item(&scene, Cut), (false, "剪切（不可复制）".into()));
    assert_eq!(item(&scene, Copy), (false, "复制（不可复制）".into()));
    assert_eq!(item(&scene, Duplicate), (true, "生成副本".into()));
    views.set_duplicate_disabled_reasons(
        &mut scene,
        kind,
        Some(context),
        BTreeMap::from([("c".into(), "不可生成副本".into())]),
    );
    assert_eq!(
        item(&scene, Duplicate),
        (false, "生成副本（不可生成副本）".into())
    );
    for command in [Delete, Paste, Rename] {
        assert!(item(&scene, command).0);
    }
    views.handle_action(&before, &scene);
    for command in [Cut, Copy, Duplicate] {
        views.handle_action(&menu_action(&scene, command), &scene);
    }
    assert!(views.take_actions().is_empty());
    for (duplicate, reason) in [(true, "不可生成副本"), (false, "不可复制")] {
        assert_eq!(
            views
                .fragment_disabled_reason(&scene, kind, context, &keys, duplicate)
                .as_deref(),
            Some(reason)
        );
    }
    views.set_copy_disabled_reasons(&mut scene, kind, Some(context), BTreeMap::new());
    assert_eq!(item(&scene, Cut), (true, "剪切".into()));
    assert_eq!(item(&scene, Copy), (true, "复制".into()));
    assert!(!item(&scene, Duplicate).0);
}

#[test]
fn copy_reasons_ignore_stale_context_and_are_retired_on_revision_change() {
    let kind = HierarchyKind::Blueprint;
    let (views, mut scene, context) = fixture(kind);
    let next = HierarchyContext {
        document_revision: context.document_revision + 1,
        ..context
    };
    let keys = ["c".into(), "b".into()];
    let reasons = BTreeMap::from([("b".into(), "B".into()), ("c".into(), "C".into())]);
    views.set_copy_disabled_reasons(&mut scene, kind, Some(context), reasons.clone());
    let size = Vec2::new(240., 280.);
    scene.update(size, Default::default());
    views.set_copy_disabled_reasons(&mut scene, kind, Some(context), reasons);
    views.set_copy_disabled_reasons(&mut scene, kind, Some(next), BTreeMap::new());
    let reason = |scene: &eui::UiScene, kind, context| {
        views.fragment_disabled_reason(scene, kind, context, &keys, false)
    };
    assert_eq!(reason(&scene, kind, context).as_deref(), Some("C"));
    assert_eq!(reason(&scene, kind, next), None);
    assert_eq!(reason(&scene, HierarchyKind::Scene, context), None);
    let frame = scene.update(size, Default::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind,
            context: Some(next),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        Some("b"),
    );
    assert_eq!(reason(&scene, kind, next), None);
    assert_eq!(reason(&scene, kind, context), None);
}

#[test]
fn scene_duplicate_menu_displays_binding_reason_and_retires_old_document_affordance() {
    let (views, mut scene, context) = fixture(HierarchyKind::Scene);
    views.set_duplicate_disabled_reasons(
        &mut scene,
        HierarchyKind::Scene,
        Some(context),
        BTreeMap::from([("a".into(), "子树含场景逻辑绑定目标".into())]),
    );
    open_menu(&views, &mut scene, "a");
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let duplicate = view
        .context_menu
        .items()
        .iter()
        .find(|item| item.label.starts_with("生成副本"))
        .unwrap();
    assert!(!duplicate.enabled);
    assert!(duplicate.label.contains("场景逻辑绑定目标"));
    views.set_duplicate_disabled_reasons(
        &mut scene,
        HierarchyKind::Scene,
        Some(HierarchyContext {
            document_revision: 99,
            ..context
        }),
        BTreeMap::new(),
    );
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert!(
        !view.duplicate_disabled_reasons.is_empty(),
        "stale source cannot clear current reasons"
    );
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Scene,
            context: Some(HierarchyContext {
                document_revision: 2,
                ..context
            }),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        Some("a"),
    );
    open_menu(&views, &mut scene, "a");
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let duplicate = view
        .context_menu
        .items()
        .iter()
        .find(|item| item.label.starts_with("生成副本"))
        .unwrap();
    assert!(duplicate.enabled);
    assert_eq!(duplicate.label, "生成副本");
}

#[test]
fn scene_hierarchy_submenu_routes_create_to_captured_parent() {
    let (views, mut scene, context) = fixture(HierarchyKind::Scene);
    open_menu(&views, &mut scene, "a");
    let action = menu_action(
        &scene,
        HierarchyCommand::CreateSceneObject(SceneCreateKind::Spot),
    );
    assert!(views.handle_action(&action, &scene));
    assert!(views.take_actions().iter().any(|action| matches!(
        action,
        HierarchyAction::ContextCommand {
            context: captured,
            key,
            command: HierarchyCommand::CreateSceneObject(SceneCreateKind::Spot),
            ..
        } if *captured == context && key == "a"
    )));
}
#[test]
fn scene_hierarchy_blank_context_creates_at_root_without_a_stale_parent() {
    let (views, mut scene, context) = fixture(HierarchyKind::Scene);
    let frame = scene.update(
        Vec2::new(240., 280.),
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(80., 260.),
                pressed: true,
                ..Default::default()
            }),
            secondary_pointer_pressed: true,
            ..Default::default()
        },
    );
    for action in frame.actions {
        views.handle_action(&action, &scene);
    }
    let action = menu_action(
        &scene,
        HierarchyCommand::CreateSceneObject(SceneCreateKind::Camera),
    );
    assert!(views.handle_action(&action, &scene));
    assert!(views.take_actions().iter().any(|action| matches!(
        action,
        HierarchyAction::ContextCommand {
            context: captured,
            key,
            keys,
            command: HierarchyCommand::CreateSceneObject(SceneCreateKind::Camera),
            ..
        } if *captured == context && key.is_empty() && keys.is_empty()
    )));
}

#[test]
fn modifiers_select_full_set_and_blank_click_clears_the_author_tree() {
    for kind in [
        HierarchyKind::Scene,
        HierarchyKind::Ui,
        HierarchyKind::Blueprint,
    ] {
        let (views, mut scene, context) = fixture(kind);
        let b = point(&scene, "b", 0.5);
        click_with_modifiers(&views, &mut scene, b, Default::default());
        let child = point(&scene, "child", 0.5);
        click_with_modifiers(
            &views,
            &mut scene,
            child,
            input::UiModifiers {
                command: true,
                ..Default::default()
            },
        );
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::SelectMany { keys, primary: Some(primary), context: captured, .. }
                if keys == &["child", "b"] && primary == "child" && *captured == context
        )));
        let c = point(&scene, "c", 0.5);
        click_with_modifiers(
            &views,
            &mut scene,
            c,
            input::UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::SelectMany { keys, primary: Some(primary), .. }
                if keys == &["child", "b", "c"] && primary == "c"
        )));
        click_with_modifiers(
            &views,
            &mut scene,
            Vec2::new(120., 240.),
            Default::default(),
        );
        assert_eq!(views.focused_kind(scene.focused_widget()), Some(kind));
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::SelectMany { keys, primary: None, .. } if keys.is_empty()
        )));
    }
}

#[test]
fn multi_selection_sync_preserves_expansion_and_does_not_add_layout_work() {
    let (views, mut scene, context) = fixture(HierarchyKind::Ui);
    let keys = vec!["child".into(), "b".into()];
    views.sync_selection(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        &keys,
        Some("b"),
    );
    let tree_id = views.tree_id(HierarchyKind::Ui).unwrap();
    scene.with_widget_mut_preserving_structure(tree_id, |widget| {
        let tree = widget.as_any_mut().downcast_mut::<TreeView>().unwrap();
        let a = node_by_key(tree.roots(), "a").unwrap().id;
        tree.set_node_expanded(a, false);
    });
    scene.update(Vec2::new(240., 280.), Default::default());
    views.sync_selection(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        &keys,
        Some("b"),
    );
    let frame = scene.update(Vec2::new(240., 280.), Default::default());
    assert_eq!(frame.timings.layout_passes, 0);
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert_eq!(view.tree().selected_keys(), keys);
    assert_eq!(view.tree().primary_key(), Some("b"));
    assert!(!view.tree().roots()[0].expanded);
    assert!(views.take_actions().is_empty());
}

#[test]
fn icon_sync_keeps_ids_selection_and_collapsed_state() {
    for kind in [
        HierarchyKind::Scene,
        HierarchyKind::Ui,
        HierarchyKind::Blueprint,
    ] {
        let (views, mut scene, context) = fixture(kind);
        let selected = vec!["child".into(), "b".into()];
        let project = |icon| {
            let mut projected = roots();
            projected[0].icon = Some(icon);
            projected
        };
        let sync = |scene: &mut eui::UiScene, projected| {
            views.sync_selection(
                scene,
                HierarchyFrame {
                    kind,
                    context: Some(context),
                    roots: projected,
                    writable: true,
                    paste_targets: Default::default(),
                },
                &selected,
                Some("b"),
            );
        };
        sync(
            &mut scene,
            project(TreeNodeIcon::reference(eui::IconRef::from_static(
                "cell/widgets/label",
            ))),
        );
        let tree_id = views.tree_id(kind).unwrap();
        scene.with_widget_mut_preserving_structure(tree_id, |widget| {
            let tree = widget.as_any_mut().downcast_mut::<TreeView>().unwrap();
            let a = node_by_key(tree.roots(), "a").unwrap().id;
            tree.set_node_expanded(a, false);
        });
        scene.update(Vec2::new(240., 280.), Default::default());
        let ids = |scene: &eui::UiScene| {
            let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            ["a", "child", "b", "c"]
                .map(|key| node_by_key(view.tree().roots(), key).unwrap().id)
        };
        let original_ids = ids(&scene);
        for (icon, changed) in [
            (
                TreeNodeIcon::reference(eui::IconRef::parse("cell/widgets/label").unwrap()),
                false,
            ),
            (
                TreeNodeIcon::reference(eui::IconRef::from_static("cell/widgets/button")),
                true,
            ),
            (TreeNodeIcon::glyph("◆"), true),
        ] {
            let projected = project(icon);
            sync(&mut scene, projected.clone());
            let frame = scene.update(Vec2::new(240., 280.), Default::default());
            if !changed {
                assert_eq!(frame.timings.layout_passes, 0);
            }
            let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            assert_eq!(view.tree().id(), tree_id);
            assert_eq!(ids(&scene), original_ids);
            assert_eq!(view.tree().selected_keys(), selected);
            assert_eq!(view.tree().primary_key(), Some("b"));
            assert!(!view.tree().roots()[0].expanded);
            assert_eq!(
                format!("{:?}", view.tree().roots()[0].icon),
                format!("{:?}", projected[0].icon)
            );
            assert!(views.take_actions().is_empty());
            sync(&mut scene, projected);
            let stable = scene.update(Vec2::new(240., 280.), Default::default());
            assert_eq!(stable.timings.layout_passes, 0);
            assert_eq!(ids(&scene), original_ids);
            assert!(views.take_actions().is_empty());
        }
    }
}

#[test]
fn context_menu_captures_full_selected_group_and_revision() {
    let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
    views.set_selection(
        &mut scene,
        HierarchyKind::Blueprint,
        &["b".into(), "c".into()],
        Some("b"),
    );
    open_menu(&views, &mut scene, "c");
    let action = menu_action(&scene, HierarchyCommand::Duplicate);
    let tree_id = views.tree_id(HierarchyKind::Blueprint).unwrap();
    scene.with_widget_mut_preserving_structure(tree_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<TreeView>()
            .unwrap()
            .set_selected_keys(&["a".into()], Some("a"));
    });
    views.handle_action(&action, &scene);
    assert!(views.take_actions().iter().any(|action| matches!(
        action,
        HierarchyAction::ContextCommand { context: captured, key, keys, command: HierarchyCommand::Duplicate, .. }
            if *captured == context && key == "c" && keys == &["b", "c"]
    )));
    let mut next = context;
    next.document_revision += 1;
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Blueprint,
            context: Some(next),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        Some("a"),
    );
    views.handle_action(&action, &scene);
    assert!(views.take_actions().is_empty());
}

#[test]
fn readonly_menu_keeps_copy_and_rejects_modifying_actions_for_every_domain() {
    for kind in [
        HierarchyKind::Scene,
        HierarchyKind::Ui,
        HierarchyKind::Blueprint,
    ] {
        let (views, mut scene, context) = fixture(kind);
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind,
                context: Some(context),
                roots: roots(),
                writable: false,
                paste_targets: ["b".into()].into_iter().collect(),
            },
            Some("b"),
        );
        open_menu(&views, &mut scene, "b");
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(
            view.context_menu
                .items()
                .iter()
                .any(|item| item.label == "粘贴")
        );
        assert_eq!(
            view.context_menu
                .items()
                .iter()
                .filter(|item| item.enabled)
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["复制"]
        );
        views.take_actions();
        for command in [
            HierarchyCommand::Cut,
            HierarchyCommand::Paste,
            HierarchyCommand::Duplicate,
            HierarchyCommand::Delete,
            HierarchyCommand::Rename,
        ] {
            views.handle_action(&menu_action(&scene, command), &scene);
        }
        assert!(views.take_actions().is_empty());
        views.handle_action(&menu_action(&scene, HierarchyCommand::Copy), &scene);
        assert!(matches!(
            views.take_actions().as_slice(),
            [HierarchyAction::ContextCommand {
                command: HierarchyCommand::Copy,
                ..
            }]
        ));
    }
}

#[test]
fn rename_input_is_not_an_author_hierarchy_shortcut_target() {
    let (views, mut scene, context) = fixture(HierarchyKind::Scene);
    scene.request_focus(views.tree_id(HierarchyKind::Scene).unwrap());
    scene.update(Vec2::new(240., 280.), Default::default());
    assert_eq!(
        views.focused_kind(scene.focused_widget()),
        Some(HierarchyKind::Scene)
    );
    assert!(views.begin_rename(&mut scene, HierarchyKind::Scene, context, "b"));
    scene.update(Vec2::new(240., 280.), Default::default());
    assert_eq!(views.focused_kind(scene.focused_widget()), None);
}
#[test]
fn rendered_hierarchies_do_not_relayout_on_unrelated_pointer_motion() {
    fn assert_clean(widget: &dyn Widget) {
        assert_eq!(
            widget.invalidation(),
            eui::WidgetInvalidation::Clean,
            "{} retained invalidation after rendering",
            widget.type_name()
        );
        widget.visit_children(&mut assert_clean);
    }
    for kind in [
        HierarchyKind::Scene,
        HierarchyKind::Ui,
        HierarchyKind::Blueprint,
    ] {
        let (_, mut scene, _) = fixture(kind);
        assert_clean(scene.root());
        for step in 0..12 {
            let frame = scene.update(
                Vec2::new(240., 280.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: Vec2::new(260. + step as f32, 300.),
                        pressed: false,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(
                frame.timings.layout_passes, 0,
                "{kind:?} must not relayout while another canvas moves"
            );
            assert_clean(scene.root());
        }
    }
}

#[test]
fn secondary_click_opens_context_menu_and_routes_command_to_target_key() {
    let (views, mut scene, _context) = fixture(HierarchyKind::Ui);
    open_menu(&views, &mut scene, "b");
    let menu_position = {
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let index = view
            .context_menu
            .items()
            .iter()
            .position(|item| view.context_menu_items[&item.id] == HierarchyCommand::Delete)
            .unwrap();
        view.context_menu.item_bounds(index).unwrap().min + Vec2::new(12., 12.)
    };
    pointer(&views, &mut scene, menu_position, true, false);
    pointer(&views, &mut scene, menu_position, false, true);
    assert!(views.take_actions().iter().any(|action| matches!(
        action,
        HierarchyAction::ContextCommand {
            key,
            command: HierarchyCommand::Delete,
            ..
        } if key == "b"
    )));
}

#[test]
fn context_menu_shows_paste_only_for_eligible_ui_target() {
    let (views, mut scene, context) = fixture(HierarchyKind::Ui);
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: roots(),
            writable: true,
            paste_targets: ["b".to_owned()].into_iter().collect(),
        },
        None,
    );
    let open = |scene: &mut eui::UiScene, key: &str| {
        let position = point(scene, key, 0.5);
        scene.update(
            Vec2::new(240., 280.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: true,
                    ..Default::default()
                }),
                secondary_pointer_pressed: true,
                ..Default::default()
            },
        );
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .context_menu
            .items()
            .iter()
            .map(|item| item.label.clone())
            .collect::<Vec<_>>()
    };
    assert!(open(&mut scene, "b").contains(&"粘贴".into()));
    assert!(!open(&mut scene, "a").contains(&"粘贴".into()));
}

#[test]
fn rename_uses_current_label_and_submits_the_edited_value() {
    let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
    assert!(views.begin_rename(&mut scene, HierarchyKind::Blueprint, context, "b"));
    scene.update(Vec2::new(240., 280.), Default::default());
    let input = scene
        .root()
        .as_any()
        .downcast_ref::<Hierarchy>()
        .unwrap()
        .rename_input
        .id();
    assert_eq!(scene.focused_widget(), Some(input));
    let action = UiAction::new(input, UiActionKind::Submitted)
        .with_value(UiActionValue::Text("Renamed".into()));
    assert!(views.handle_action(&action, &scene));
    assert!(views.take_actions().iter().any(|action| matches!(
        action,
        HierarchyAction::Rename { key, name, .. } if key == "b" && name == "Renamed"
    )));
}

#[test]
fn compact_ui_rename_uses_the_scrolled_name_slot_and_accepts_real_input() {
    let views = HierarchyViews::new();
    let context = context();
    let mut hierarchy = Hierarchy::new(HierarchyKind::Ui, views.shared.clone());
    let mut root = TreeNode::new("Panel").with_key("root");
    for index in 0..20 {
        root.add_child(
            TreeNode::new("Button")
                .with_key(format!("child-{index}"))
                .with_secondary("Button"),
        );
    }
    hierarchy.sync(
        Some(context),
        &[root],
        Some("child-3"),
        true,
        Default::default(),
    );
    let mut scene = eui::UiScene::new(hierarchy);
    let size = Vec2::new(240., 280.);
    scene.update(size, Default::default());
    scene.with_widget_mut_preserving_structure(scene.root().id(), |widget| {
        let hierarchy = widget.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
        hierarchy.scroll.set_scroll_offset(Vec2::new(0., 22.));
    });
    assert!(views.begin_rename(&mut scene, HierarchyKind::Ui, context, "child-3"));
    scene.update(size, Default::default());
    let hierarchy = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let label = hierarchy.tree().label_bounds_for_key("child-3").unwrap();
    assert_eq!(
        hierarchy.rename_input.bounds(),
        Rect::from_min_max(
            label.min - Vec2::new(0., 22.),
            label.max - Vec2::new(0., 22.)
        )
    );
    assert_eq!(hierarchy.rename_input.bounds().height(), 20.);
    assert_eq!(hierarchy.rename_input.style().font_size, 13.);

    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(210., 140.),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0., 22.),
            ..Default::default()
        },
    );
    let hierarchy = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    let offset = hierarchy.scroll.scroll_offset();
    assert_eq!(offset.y, 44.);
    let bounds = hierarchy.rename_input.bounds();
    assert_eq!(
        bounds,
        Rect::from_min_max(label.min - offset, label.max - offset)
    );
    assert_eq!(scene.focused_widget(), Some(hierarchy.rename_input.id()));
    let idle = scene.update(size, Default::default());
    assert_eq!(idle.timings.layout_passes, 0);
    let start = bounds.min + Vec2::new(4., 10.);
    let end = start + Vec2::new(30., 0.);
    pointer(&views, &mut scene, start, true, false);
    pointer(&views, &mut scene, end, false, false);
    pointer(&views, &mut scene, end, false, true);
    assert!(views.take_actions().is_empty());

    for edit in [
        eui::TextEditState {
            select_all: true,
            ..Default::default()
        },
        eui::TextEditState {
            insert: Some("Renamed".into()),
            ..Default::default()
        },
        eui::TextEditState {
            submit: true,
            ..Default::default()
        },
    ] {
        let frame = scene.update(
            size,
            eui::UiInput {
                text_edit: Some(edit),
                ..Default::default()
            },
        );
        for action in frame.actions {
            views.handle_action(&action, &scene);
        }
    }
    assert!(
        matches!(views.take_actions().as_slice(), [HierarchyAction::Rename { key, name, .. }]
        if key == "child-3" && name == "Renamed")
    );
    let hierarchy = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert_eq!(
        node_by_key(hierarchy.tree().roots(), "child-3")
            .unwrap()
            .label,
        "Button"
    );
}

#[test]
fn real_tree_selection_and_expansion_survive_same_snapshot_sync() {
    let (views, mut scene, context) = fixture(HierarchyKind::Ui);
    let tree_id = scene
        .root()
        .as_any()
        .downcast_ref::<Hierarchy>()
        .unwrap()
        .tree()
        .id();
    let p = point(&scene, "b", 0.5);
    pointer(&views, &mut scene, p, true, false);
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        None,
    );
    pointer(&views, &mut scene, p, false, true);
    assert!(
        views
            .take_actions()
            .iter()
            .any(|a| matches!(a,HierarchyAction::SelectMany{primary:Some(key),..}if key=="b"))
    );
    let root = scene.root().id();
    scene.with_widget_mut_preserving_structure(root, |w| {
        let w = w.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
        let a = node_by_key(w.tree().roots(), "a").unwrap().id;
        w.tree_mut().set_node_expanded(a, false);
    });
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: roots(),
            writable: true,
            paste_targets: Default::default(),
        },
        Some("b"),
    );
    let w = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert_eq!(w.tree().id(), tree_id);
    assert!(!node_by_key(w.tree().roots(), "a").unwrap().expanded);
    assert_eq!(w.tree().state().selected_key.as_deref(), Some("b"));
}
#[test]
fn only_an_active_hierarchy_drag_releases_capture_after_relayout() {
    let (views, mut scene, _) = fixture(HierarchyKind::Scene);
    let start = point(&scene, "b", 0.5);
    let target = point(&scene, "a", 0.5);
    let id = scene.root().id();
    let resize = |scene: &mut eui::UiScene| {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
            let mut bounds = view.bounds;
            bounds.max.x -= 1.;
            view.arrange_in_slot(bounds);
        });
    };
    let pending = |scene: &eui::UiScene| {
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .release_pending
    };
    resize(&mut scene);
    assert!(!pending(&scene));
    pointer(&views, &mut scene, start, true, false);
    resize(&mut scene);
    // Before passing the threshold, TreeView still owns the press.
    assert!(!pending(&scene));
    pointer(&views, &mut scene, start, false, true);
    pointer(&views, &mut scene, start, true, false);
    pointer(&views, &mut scene, target, false, false);
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .drag
            .as_ref()
            .is_some_and(|drag| drag.active)
    );
    resize(&mut scene);
    assert!(pending(&scene));
    scene.with_widget_mut_preserving_structure(id, |widget| {
        let view = widget.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
        let tree = view.tree().id();
        let path = [id, tree];
        let event = UiEvent {
            target: tree,
            kind: eui::UiEventKind::Pointer(eui::PointerEvent {
                kind: eui::PointerEventKind::Enter,
                button: eui::PointerButton::Primary,
                position: target,
                pressed: true,
                modifiers: Default::default(),
            }),
        };
        let mut ctx = EventContext::new(UiEventPhase::Capture, tree, id, &path);
        view.handle_event(&mut ctx, &event);
        assert!(!ctx.is_propagation_stopped());
    });
    assert!(pending(&scene));
    pointer(&views, &mut scene, target, false, true);
    assert!(!pending(&scene));
    assert!(
        views
            .take_actions()
            .iter()
            .all(|action| !matches!(action, HierarchyAction::TreeDrop { .. }))
    );
}

#[test]
fn tree_drag_emits_exact_placement_with_frozen_context() {
    for kind in [HierarchyKind::Scene, HierarchyKind::Ui] {
        for (fraction, expected) in [
            (0.1, HierarchyPlacement::Before),
            (0.5, HierarchyPlacement::Inside),
            (0.9, HierarchyPlacement::After),
        ] {
            let (views, mut scene, context) = fixture(kind);
            let start = point(&scene, "b", 0.5);
            let target = point(&scene, "a", fraction);
            pointer(&views, &mut scene, start, true, false);
            pointer(&views, &mut scene, target, false, false);
            assert!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<Hierarchy>()
                    .unwrap()
                    .target
                    .is_some()
            );
            pointer(&views, &mut scene, target, false, true);
            assert!(views.take_actions().iter().any(|a|matches!(a,HierarchyAction::TreeDrop{source,target,placement,context:c,..}if source=="b"&&target=="a"&&*placement==expected&&*c==context)));
        }
    }
}
#[test]
fn blueprint_drag_locates_existing_key_without_reparenting() {
    let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
    let start = point(&scene, "b", 0.5);
    let target = Vec2::new(500., 100.);
    pointer(&views, &mut scene, start, true, false);
    pointer(&views, &mut scene, target, false, false);
    pointer(&views, &mut scene, target, false, true);
    let actions = views.take_actions();
    assert!(actions.iter().any(|a|matches!(a,HierarchyAction::LocateCanvas{context:c,key,point}if *c==context&&key=="b"&&*point==target)));
    assert!(
        !actions
            .iter()
            .any(|a| matches!(a, HierarchyAction::TreeDrop { .. }))
    );
    assert!(same_roots(
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree()
            .roots(),
        &roots()
    ));
}
#[test]
fn context_switch_and_readonly_cancel_tree_mutation_drag() {
    let (views, mut scene, mut context) = fixture(HierarchyKind::Ui);
    let start = point(&scene, "b", 0.5);
    let target = point(&scene, "a", 0.5);
    pointer(&views, &mut scene, start, true, false);
    pointer(&views, &mut scene, target, false, false);
    views.take_actions();
    context.document_revision += 1;
    views.sync(
        &mut scene,
        HierarchyFrame {
            kind: HierarchyKind::Ui,
            context: Some(context),
            roots: roots(),
            writable: false,
            paste_targets: Default::default(),
        },
        Some("b"),
    );
    pointer(&views, &mut scene, target, false, true);
    assert!(views.take_actions().iter().all(|a| !matches!(
        a,
        HierarchyAction::TreeDrop { .. } | HierarchyAction::LocateCanvas { .. }
    )));
    pointer(&views, &mut scene, start, true, false);
    pointer(&views, &mut scene, target, false, false);
    pointer(&views, &mut scene, target, false, true);
    assert!(
        views
            .take_actions()
            .iter()
            .all(|a| !matches!(a, HierarchyAction::TreeDrop { .. }))
    );
}
#[test]
fn descendant_cannot_be_drop_target_for_its_ancestor() {
    let (_views, scene, _) = fixture(HierarchyKind::Scene);
    let p = point(&scene, "child", 0.5);
    let w = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert!(w.target_at(p, "a").is_none());
}
fn ui_reference_offer(
    views: &HierarchyViews,
    scene: &mut eui::UiScene,
    source: HierarchyContext,
) -> HierarchyReferenceTarget {
    let target = HierarchyReferenceTarget {
        context: source,
        widget: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::new(300., 20.), Vec2::new(700., 260.)),
        origin: Vec2::new(320., 32.),
        scale: 0.5,
        lease: 77,
    };
    views.set_control_reference_target(
        scene,
        Some(source),
        Some(target),
        BTreeMap::from([("b".into(), (true, true))]),
    );
    target
}
#[test]
fn ui_control_reference_drag_freezes_source_and_canvas_destination_without_tree_mutation() {
    let (views, mut scene, source) = fixture(HierarchyKind::Ui);
    let target = ui_reference_offer(&views, &mut scene, source);
    let start = point(&scene, "b", 0.5);
    let destination = Vec2::new(410., 90.);
    pointer(&views, &mut scene, start, true, false);
    pointer(&views, &mut scene, destination, false, false);
    pointer(&views, &mut scene, destination, false, true);
    let actions = views.take_actions();
    assert!(actions.iter().any(|action| matches!(action,
        HierarchyAction::UiControlReference { context, key, target: frozen, point: Some(point), operation: UiControlReferenceOperation::Reference }
            if *context == source && key == "b" && *frozen == target && *point == destination)));
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, HierarchyAction::TreeDrop { .. }))
    );
}
#[test]
fn ui_control_reference_menu_has_keyboard_equivalent_and_retires_target_changes() {
    for operation in [
        UiControlReferenceOperation::Reference,
        UiControlReferenceOperation::GetValue,
        UiControlReferenceOperation::GetText,
    ] {
        let (views, mut scene, source) = fixture(HierarchyKind::Ui);
        let target = ui_reference_offer(&views, &mut scene, source);
        let position = point(&scene, "b", 0.5);
        let frame = scene.update(
            Vec2::new(240., 280.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: true,
                    ..Default::default()
                }),
                secondary_pointer_pressed: true,
                ..Default::default()
            },
        );
        for action in frame.actions {
            views.handle_action(&action, &scene);
        }
        let (menu, item) = {
            let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            (
                view.context_menu.id(),
                *view
                    .control_menu_items
                    .iter()
                    .find(|(_, candidate)| **candidate == operation)
                    .unwrap()
                    .0,
            )
        };
        let action = UiAction::new(menu, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::StableId(item)),
            },
        );
        assert!(views.handle_action(&action, &scene));
        assert!(views.take_actions().iter().any(|action| matches!(action, HierarchyAction::UiControlReference { context, key, target: frozen, point: None, operation: actual } if *context == source && key == "b" && *frozen == target && *actual == operation)));
        let mut next = target;
        next.lease += 1;
        views.set_control_reference_target(
            &mut scene,
            Some(source),
            Some(next),
            BTreeMap::from([("b".into(), (true, true))]),
        );
        views.handle_action(&action, &scene);
        assert!(
            !views
                .take_actions()
                .iter()
                .any(|action| matches!(action, HierarchyAction::UiControlReference { .. }))
        );
    }
}

#[test]
fn ui_hierarchy_search_filters_by_name_and_tag_preserving_ancestors_and_restoring_expansion() {
    let views = HierarchyViews::new();
    let context = context();
    let mut root = TreeNode::new("RootPanel")
        .with_key("root")
        .with_secondary("AnchorPanel");
    let mut header = TreeNode::new("HeaderBar")
        .with_key("header")
        .with_secondary("HBox");
    header.add_child(
        TreeNode::new("SubmitBtn")
            .with_key("submit")
            .with_secondary("Button"),
    );
    let mut footer = TreeNode::new("FooterBar")
        .with_key("footer")
        .with_secondary("HBox");
    footer.add_child(
        TreeNode::new("StatusText")
            .with_key("status")
            .with_secondary("Label"),
    );
    root.add_child(header);
    root.add_child(footer);

    let mut widget = Hierarchy::new(HierarchyKind::Ui, views.shared.clone());
    widget.sync(Some(context), &[root], None, true, Default::default());
    let mut scene = eui::UiScene::new(widget);
    let size = Vec2::new(240., 320.);
    scene.update(size, Default::default());

    // 先折叠 header，验证搜索命中时自动展开祖先，清空后恢复原折叠状态
    let tree_id = views.tree_id(HierarchyKind::Ui).unwrap();
    scene.with_widget_mut_preserving_structure(tree_id, |w| {
        let tree = w.as_any_mut().downcast_mut::<TreeView>().unwrap();
        let header_id = node_by_key(tree.roots(), "header").unwrap().id;
        tree.set_node_expanded(header_id, false);
    });
    scene.update(size, Default::default());
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree()
            .row_bounds_for_key("submit")
            .is_none()
    );

    let search_id = scene
        .root()
        .as_any()
        .downcast_ref::<Hierarchy>()
        .unwrap()
        .search_input
        .id();
    scene.request_focus(search_id);
    scene.update(size, Default::default());

    // 1. 按名称关键字过滤（大小写不敏感）
    let frame = scene.update(
        size,
        eui::UiInput {
            text_edit: Some(eui::TextEditState {
                insert: Some("submit".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        views.handle_action(action, &scene);
    }
    scene.update(size, Default::default());
    {
        let h = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(h.tree().row_bounds_for_key("root").is_some());
        assert!(h.tree().row_bounds_for_key("header").is_some());
        assert!(h.tree().row_bounds_for_key("submit").is_some());
        assert!(h.tree().row_bounds_for_key("footer").is_none());
        assert!(h.tree().row_bounds_for_key("status").is_none());
    }

    // 2. 按 secondary tag（Label）过滤
    for edit in [
        eui::TextEditState {
            select_all: true,
            ..Default::default()
        },
        eui::TextEditState {
            insert: Some("label".into()),
            ..Default::default()
        },
    ] {
        let frame = scene.update(
            size,
            eui::UiInput {
                text_edit: Some(edit),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            views.handle_action(action, &scene);
        }
    }
    scene.update(size, Default::default());
    {
        let h = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(h.tree().row_bounds_for_key("footer").is_some());
        assert!(h.tree().row_bounds_for_key("status").is_some());
        assert!(h.tree().row_bounds_for_key("header").is_none());
    }

    // 3. 清空搜索词后恢复原折叠状态（header 仍为折叠）
    for edit in [
        eui::TextEditState {
            select_all: true,
            ..Default::default()
        },
        eui::TextEditState {
            backspace: 1,
            ..Default::default()
        },
    ] {
        let frame = scene.update(
            size,
            eui::UiInput {
                text_edit: Some(edit),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            views.handle_action(action, &scene);
        }
    }
    scene.update(size, Default::default());
    {
        let h = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(h.tree().row_bounds_for_key("header").is_some());
        assert!(h.tree().row_bounds_for_key("footer").is_some());
        assert!(
            h.tree().row_bounds_for_key("submit").is_none(),
            "清空搜索词后应恢复搜索前折叠状态"
        );
    }
    assert!(views.take_actions().is_empty());
}

#[test]
fn ui_hierarchy_row_action_emits_toggle_visibility_without_changing_selection() {
    let views = HierarchyViews::new();
    let context = context();
    let mut root = TreeNode::new("RootPanel").with_key("root");
    root.add_child(
        TreeNode::new("ButtonA")
            .with_key("btn-a")
            .with_row_action(
                eui::IconRef::from_static("cell/actions/visibility"),
                "隐藏 ButtonA".into(),
                true,
            ),
    );
    root.add_child(
        TreeNode::new("ButtonB")
            .with_key("btn-b")
            .with_row_action(
                eui::IconRef::from_static("cell/actions/visibility"),
                "隐藏 ButtonB".into(),
                true,
            ),
    );
    let mut widget = Hierarchy::new(HierarchyKind::Ui, views.shared.clone());
    widget.sync(Some(context), &[root], Some("btn-a"), true, Default::default());
    let mut scene = eui::UiScene::new(widget);
    let size = Vec2::new(240., 280.);
    scene.update(size, Default::default());

    let row_b = scene
        .root()
        .as_any()
        .downcast_ref::<Hierarchy>()
        .unwrap()
        .tree()
        .row_bounds_for_key("btn-b")
        .unwrap();
    let eye_pos = Vec2::new(row_b.max.x - 10., (row_b.min.y + row_b.max.y) * 0.5);
    pointer(&views, &mut scene, eye_pos, true, false);
    pointer(&views, &mut scene, eye_pos, false, true);

    let actions = views.take_actions();
    assert!(
        actions.iter().any(|action| matches!(
            action,
            HierarchyAction::ToggleVisibility {
                kind: HierarchyKind::Ui,
                context: c,
                key,
            } if *c == context && key == "btn-b"
        )),
        "点击行尾眼睛图标应发出 ToggleVisibility 动作，实际: {actions:?}"
    );
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, HierarchyAction::SelectMany { .. })),
        "点击行尾眼睛图标不应改变当前选中节点"
    );
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree()
            .primary_key(),
        Some("btn-a")
    );
}

#[test]
fn scene_hierarchy_double_click_emits_activate_and_ignores_accessory_double_clicks() {
    let views = HierarchyViews::new();
    let context = context();
    let mut a = TreeNode::new("GroupA")
        .with_key("a")
        .with_row_action(
            eui::IconRef::from_static("cell/actions/visibility"),
            "隐藏 GroupA".into(),
            true,
        );
    a.children.push(TreeNode::new("Child").with_key("child"));
    let b = TreeNode::new("CubeB").with_key("b").with_row_action(
        eui::IconRef::from_static("cell/actions/visibility"),
        "隐藏 CubeB".into(),
        true,
    );
    let mut widget = Hierarchy::new(HierarchyKind::Scene, views.shared.clone());
    // 只读态也应支持双击聚焦视口。
    widget.sync(Some(context), &[a, b], None, false, Default::default());
    let mut scene = eui::UiScene::new(widget);
    let size = Vec2::new(240., 280.);
    scene.update(size, Default::default());

    // 1. 双击行主体发出 Activate。
    let body_b = point(&scene, "b", 0.5);
    pointer(&views, &mut scene, body_b, true, false);
    pointer(&views, &mut scene, body_b, false, true);
    views.take_actions();
    pointer(&views, &mut scene, body_b, true, false);
    pointer(&views, &mut scene, body_b, false, true);
    let actions = views.take_actions();
    assert!(
        actions.iter().any(|action| matches!(
            action,
            HierarchyAction::Activate {
                kind: HierarchyKind::Scene,
                context: c,
                key,
            } if *c == context && key == "b"
        )),
        "双击行主体应发出 Activate 动作，实际: {actions:?}"
    );

    // 2. 快速连点行尾眼睛按钮两次不应触发 Activate。
    let row_b = scene
        .root()
        .as_any()
        .downcast_ref::<Hierarchy>()
        .unwrap()
        .tree()
        .row_bounds_for_key("b")
        .unwrap();
    let eye_b = Vec2::new(row_b.max.x - 10., (row_b.min.y + row_b.max.y) * 0.5);
    for _ in 0..2 {
        pointer(&views, &mut scene, eye_b, true, false);
        pointer(&views, &mut scene, eye_b, false, true);
    }
    assert!(
        !views
            .take_actions()
            .iter()
            .any(|action| matches!(action, HierarchyAction::Activate { .. })),
        "连点行尾眼睛按钮不应触发 Activate"
    );

    // 3. 快速连点展开箭头两次不应触发 Activate。
    let row_a = scene
        .root()
        .as_any()
        .downcast_ref::<Hierarchy>()
        .unwrap()
        .tree()
        .row_bounds_for_key("a")
        .unwrap();
    let chevron_a = Vec2::new(row_a.min.x + 8., (row_a.min.y + row_a.max.y) * 0.5);
    for _ in 0..2 {
        pointer(&views, &mut scene, chevron_a, true, false);
        pointer(&views, &mut scene, chevron_a, false, true);
    }
    assert!(
        !views
            .take_actions()
            .iter()
            .any(|action| matches!(action, HierarchyAction::Activate { .. })),
        "连点展开箭头不应触发 Activate"
    );
}

#[test]
fn sync_context_and_selection_advances_revision_in_place_without_repaint_when_idle() {
    let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
    let size = Vec2::new(240., 280.);
    let selected = vec!["b".into()];
    views.set_selection(&mut scene, HierarchyKind::Blueprint, &selected, Some("b"));
    scene.update(size, Default::default());

    let next = HierarchyContext {
        project_revision: ProjectRevision::new(context.project_revision.value() + 1),
        document_revision: context.document_revision + 1,
        ..context
    };
    views.sync_context_and_selection(
        &mut scene,
        HierarchyKind::Blueprint,
        Some(next),
        true,
        &selected,
        Some("b"),
    );
    let frame = scene.update(size, Default::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert_eq!(view.context, Some(next));
    assert!(!view.dirty);
    assert_eq!(view.tree().primary_key(), Some("b"));

    // 当右键菜单处于打开态时，上下文推进仍应主动取消旧菜单。
    open_menu(&views, &mut scene, "b");
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .context_menu
            .is_visible()
    );
    let next2 = HierarchyContext {
        project_revision: ProjectRevision::new(next.project_revision.value() + 1),
        document_revision: next.document_revision + 1,
        ..next
    };
    views.sync_context_and_selection(
        &mut scene,
        HierarchyKind::Blueprint,
        Some(next2),
        true,
        &selected,
        Some("b"),
    );
    let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
    assert_eq!(view.context, Some(next2));
    assert!(!view.context_menu.is_visible());
}
