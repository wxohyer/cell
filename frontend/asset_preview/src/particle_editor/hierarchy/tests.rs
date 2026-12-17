use super::*;
use eui::UiInput;

#[test]
fn changing_only_force_type_refreshes_the_visible_icon() {
    use super::super::force_kind::force_preset;
    use cell_3d::effects::{EffectForce, FireForce, FireObject};
    let mut asset = super::super::tests::sample_particle_asset();
    let mut object = FireObject::new(
        cell_3d::effects::ops::new_local_id("force"),
        "自定义",
        FireObjectKind::Force(FireForce {
            field: force_preset(0).unwrap(),
            targets: None,
        }),
    );
    object.enabled = false;
    asset.force_fields.push(EffectForce {
        object,
        emitters: vec![],
    });
    let (root, mut panel) = ParticleHierarchyPanel::new();
    let mut scene = UiScene::from_boxed(root);
    scene.update(Vec2::new(270., 800.), UiInput::default());
    for i in [0, 1, 2, 3, 0] {
        let FireObjectKind::Force(force) = &mut asset.force_fields[0].object.kind else {
            unreachable!()
        };
        force.field = force_preset(i).unwrap();
        panel.sync(
            &mut scene,
            Some(&asset),
            &ParticleSelection::Force(0),
            &Default::default(),
            true,
        );
        scene.with_widget(panel.tree,|w|{
            let tree=w.as_any().downcast_ref::<TreeView>().unwrap();
            let folder=tree.roots().iter().find(|r|r.key=="field:wind").unwrap();
            assert!(matches!(&folder.icon,Some(TreeNodeIcon::Ref(icon)) if icon==&IconRef::from_static(FORCE_FOLDER)));
            let expected=["cell/resources/force-wind","cell/resources/force-turbulence","cell/resources/force-vortex","cell/resources/force-radial"][i];
            assert!(matches!(&folder.children[0].icon,Some(TreeNodeIcon::Ref(icon)) if icon==&IconRef::from_static(expected)));
        }).unwrap();
    }
}

#[test]
fn resource_and_force_menus_resolve_commands_without_mutating_on_open() {
    let asset = super::super::tests::sample_particle_asset();
    for selection in [
        ParticleSelection::ForceField,
        ParticleSelection::CurveFolder,
        ParticleSelection::ColliderFolder,
    ] {
        assert_eq!(selection.clamp(&asset), selection);
    }
    let (root, mut panel) = ParticleHierarchyPanel::new();
    let mut scene = UiScene::from_boxed(root);
    let size = Vec2::new(270., 800.);
    scene.update(size, UiInput::default());
    panel.sync(
        &mut scene,
        Some(&asset),
        &ParticleSelection::Global,
        &Default::default(),
        true,
    );
    scene.update(size, UiInput::default());
    for key in [
        "group:resources",
        "group:models",
        "group:paths",
        "group:textures",
        "group:audio",
        "group:colliders",
        "field:wind",
    ] {
        assert!(panel.resource_row_bounds(&scene, key).is_some(), "{key}");
    }
    let roots = build_tree_nodes(
        panel.tree,
        &asset,
        &ParticleSelection::Global,
        &Default::default(),
        "",
        &[],
    );
    let fields = roots.iter().find(|node| node.key == "field:wind").unwrap();
    assert!(
        matches!(&fields.icon, Some(TreeNodeIcon::Ref(icon)) if icon == &IconRef::from_static("cell/resources/force-field"))
    );
    for (key, count) in [
        ("group:paths", 2),
        ("group:colliders", 3),
        ("field:wind", 4),
    ] {
        let action = UiAction::new(panel.tree, UiActionKind::ContextRequested).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(key.into())),
            },
        );
        assert_eq!(
            panel.context_action(&mut scene, &asset, &action),
            Some(ParticleHierarchyAction::Handled)
        );
        let ids = scene
            .with_widget(panel.menu, |w| {
                let menu = w.as_any().downcast_ref::<eui::ContextMenu>().unwrap();
                assert!(menu.is_visible());
                if key == "field:wind" {
                    for (index, item) in menu
                        .items()
                        .iter()
                        .filter(|item| item.is_actionable())
                        .enumerate()
                    {
                        assert_eq!(
                            item.icon.as_ref(),
                            Some(&IconRef::from_static(FORCE_ICONS[index]))
                        );
                    }
                }
                menu.items()
                    .iter()
                    .filter(|i| i.is_actionable())
                    .map(|i| i.id)
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(ids.len(), count);
        for (index, id) in ids.into_iter().enumerate() {
            let action = UiAction::new(panel.menu, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index,
                    key: Some(UiSelectionKey::StableId(id)),
                },
            );
            let expected = match (key, index) {
                ("group:paths", 0) => ParticleHierarchyAction::AddPath,
                ("group:paths", 1) => ParticleHierarchyAction::AddNurbs,
                ("group:colliders", i) => {
                    ParticleHierarchyAction::CreateCollider(ColliderPrimitive::ALL[i])
                }
                _ => ParticleHierarchyAction::CreateForce(index),
            };
            assert_eq!(
                panel.context_action(&mut scene, &asset, &action),
                Some(expected)
            );
        }
        scene.update(size, UiInput::default());
        let row = scene
            .with_widget(panel.menu, |w| {
                let menu = w.as_any().downcast_ref::<eui::ContextMenu>().unwrap();
                menu.item_bounds(if count == 2 { 1 } else { 2 }).unwrap()
            })
            .unwrap();
        let mut commands = Vec::new();
        for released in [false, true] {
            let output = scene.update(
                size,
                UiInput {
                    pointer: Some(eui::PointerState {
                        position: (row.min + row.max) * 0.5,
                        pressed: !released,
                        released,
                    }),
                    pointer_pressed: !released,
                    ..Default::default()
                },
            );
            for action in output.actions {
                if action.source == panel.menu && action.kind == UiActionKind::SelectionChanged {
                    commands.push(panel.context_action(&mut scene, &asset, &action).unwrap());
                }
            }
        }
        assert_eq!(
            commands,
            [match key {
                "group:paths" => ParticleHierarchyAction::AddNurbs,
                "group:colliders" =>
                    ParticleHierarchyAction::CreateCollider(ColliderPrimitive::Ellipsoid),
                _ => ParticleHierarchyAction::CreateForce(2),
            }]
        );
    }
}

#[test]
fn resource_eyes_and_solo_preserve_local_visibility_by_identity() {
    use cell_3d::effects::{EffectResource, EffectResourceSource, ops};
    let mut asset = ops::ParticlePreset::Fountain.build("eyes");
    let model = ParticleSelection::Resource(asset.resources.len());
    asset.resources.push(EffectResource {
        display_name: None,
        id: LocalId::new("preview").unwrap(),
        kind: ResourceKind::Model,
        source: EffectResourceSource::Alias {
            alias: "preview".into(),
        },
        preview_transform: None,
        preview_animation: None,
    });
    let curve = ParticleSelection::Path(ops::add_scene_path(&mut asset, false).unwrap());
    let collider =
        ParticleSelection::Collider(ops::add_collider(&mut asset, ColliderPrimitive::Box).unwrap());
    let items = [model, curve, collider];
    let original = asset.clone();
    let mut filter = ParticleVisibilityFilter::default();
    let owner = WidgetId::new_v4();
    for item in &items {
        let key = item.key(&asset);
        let row = |filter: &ParticleVisibilityFilter| {
            build_tree_nodes(owner, &asset, item, filter, "", &[])
                .into_iter()
                .find(|r| r.key == "group:resources")
                .unwrap()
                .children
                .into_iter()
                .flat_map(|folder| folder.children)
                .find(|r| r.key == key)
                .unwrap()
        };
        let visible = row(&filter);
        let overlay = ParticleVisibilityFilter {
            hide_curves: true,
            hide_colliders: true,
            ..filter.clone()
        };
        assert!(row(&overlay).same_row_action(&visible));
        assert!(filter.toggle_key(&key));
        assert!(!row(&filter).same_row_action(&visible));
        assert!(!filter.is_visible(item, item, &asset));
    }
    let previous = filter.clone();
    filter.toggle_solo();
    for selected in &items {
        for item in &items {
            assert_eq!(filter.is_visible(item, selected, &asset), item == selected);
        }
        assert!(!filter.is_visible(&ParticleSelection::Emitter(0), selected, &asset));
        assert!(!filter.is_visible(&ParticleSelection::Anchor(0), selected, &asset));
    }
    filter.toggle_solo();
    assert_eq!(filter, previous);
    assert_eq!(asset, original);
    let last = asset.resources.len() - 1;
    asset.resources.swap(0, last);
    assert!(!filter.is_visible(
        &ParticleSelection::Resource(0),
        &ParticleSelection::Global,
        &asset
    ));
}

#[test]
fn guide_categories_hide_shapes_and_handles_without_filtering_the_effect() {
    use super::super::{force_kind::force_preset, guides::build_particle_guides_with_palette};
    use cell_3d::{
        effects::{EffectForce, FireForce, FireObject, ops},
        runtime::TimeSample,
    };
    let mut asset = ops::ParticlePreset::Fountain.build("guides");
    let fire = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
    asset.force_fields.push(EffectForce {
        object: FireObject::new(
            ops::new_local_id("force"),
            "涡旋",
            FireObjectKind::Force(FireForce {
                field: force_preset(2).unwrap(),
                targets: None,
            }),
        ),
        emitters: vec![],
    });
    let selected = ParticleSelection::Global;
    let guides = |filter: &ParticleVisibilityFilter| {
        build_particle_guides_with_palette(
            &asset,
            None,
            &selected,
            render::three_d::ViewportPalette::dark(),
            filter,
        )
        .0
        .particles
        .len()
    };
    let mut filter = ParticleVisibilityFilter::default();
    let all = guides(&filter);
    filter.hide_emitters = true;
    let fields = guides(&filter);
    assert!(fields < all && fields > asset.anchors.len());
    for item in [
        ParticleSelection::Emitter(0),
        ParticleSelection::FireObject(fire, 0),
    ] {
        assert!(!filter.is_visible(&item, &item, &asset));
    }
    filter.hide_forces = true;
    assert_eq!(guides(&filter), asset.anchors.len());
    assert!(!filter.is_visible(&ParticleSelection::Force(0), &selected, &asset));
    filter.hide_anchors = true;
    assert_eq!(guides(&filter), 0);
    assert!(!filter.is_visible(&ParticleSelection::Anchor(0), &selected, &asset));

    let mut frame = asset
        .compile()
        .unwrap()
        .evaluate(TimeSample::from_ticks(60., 0).unwrap(), &Default::default())
        .unwrap();
    assert!(!frame.particles.is_empty() && !frame.fire.is_empty());
    let original = frame.clone();
    filter.filter_frame(&mut frame, &selected, &asset);
    assert_eq!(frame, original);
}

#[test]
fn curve_eye_hides_stroke_and_guides_without_disabling_motion() {
    use super::super::guides::build_particle_guides_with_palette;
    use cell_3d::{
        effects::{PATH_RENDER_KIND, ops},
        runtime::TimeSample,
    };
    let mut asset = ops::ParticlePreset::Fountain.build("path");
    let index = ops::add_scene_path(&mut asset, false).unwrap();
    let path = asset.paths[index].id.clone();
    asset.emitter_mut(0).unwrap().motion = Motion::Path { path, radius: 0. };
    ops::toggle_path_render(&mut asset, index).unwrap();
    let selected = ParticleSelection::Path(index);
    let program = asset.compile().unwrap();
    let frame = |filter: &ParticleVisibilityFilter| {
        let mut frame = program
            .evaluate(TimeSample::from_ticks(60., 0).unwrap(), &Default::default())
            .unwrap();
        filter.filter_frame(&mut frame, &selected, &asset);
        frame.particles
    };
    let guides = |filter: &ParticleVisibilityFilter| {
        build_particle_guides_with_palette(
            &asset,
            None,
            &selected,
            render::three_d::ViewportPalette::dark(),
            filter,
        )
        .0
        .particles
    };
    let mut filter = ParticleVisibilityFilter::default();
    let rendered = frame(&filter);
    let strokes = guides(&filter);
    filter.hide_emitters = true;
    assert_eq!(guides(&filter), strokes);
    filter.hide_curves = true;
    assert!(!filter.is_visible(&selected, &selected, &asset));
    assert_eq!(guides(&filter).len(), asset.anchors.len());
    assert_eq!(frame(&filter), rendered);
    filter.hide_curves = false;
    filter.hide_emitters = false;
    assert!(filter.toggle_key(&selected.key(&asset)));
    let particles = frame(&filter);
    assert!(!particles.is_empty());
    assert!(particles.iter().all(|p| p.id.kind != PATH_RENDER_KIND));
    assert_eq!(guides(&filter).len(), asset.anchors.len());
    filter.toggle_solo();
    let stroke = frame(&filter);
    assert!(!stroke.is_empty());
    assert!(stroke.iter().all(|p| p.id.kind == PATH_RENDER_KIND));
    assert!(guides(&filter).len() > asset.anchors.len());
    filter.toggle_solo();
    assert_eq!(particles, frame(&filter));
}

#[test]
fn collider_folder_filters_shapes_and_resolves_identity_after_removal() {
    use cell_3d::effects::ops;
    let mut asset = super::super::tests::sample_particle_asset();
    ops::add_collider(&mut asset, ColliderPrimitive::Box).unwrap();
    ops::add_collider(&mut asset, ColliderPrimitive::Sphere).unwrap();
    let owner = WidgetId::new_v4();
    let sphere = ParticleSelection::Collider(1).key(&asset);
    let removed = ParticleSelection::Collider(0).key(&asset);
    for (index, query, expected) in [(0, "盒体", COLLIDER_BOX), (1, "球体", COLLIDER_SPHERE)] {
        let selected = ParticleSelection::Collider(index);
        let roots = build_tree_nodes(owner, &asset, &selected, &Default::default(), query, &[]);
        let resources = roots
            .iter()
            .find(|row| row.key == "group:resources")
            .unwrap();
        let folder = resources
            .children
            .iter()
            .find(|row| row.key == "group:colliders")
            .unwrap();
        let [row] = folder.children.as_slice() else {
            panic!()
        };
        assert_eq!(row.key, selected.key(&asset));
        assert!(
            matches!(&row.icon,Some(TreeNodeIcon::Ref(icon)) if icon==&IconRef::from_static(expected))
        );
    }
    ops::delete_collider(&mut asset, 0).unwrap();
    assert_eq!(ParticleSelection::from_key(&removed, &asset), None);
    assert_eq!(
        ParticleSelection::from_key(&sphere, &asset),
        Some(ParticleSelection::Collider(0))
    );
}

#[test]
fn scene_path_templates_show_native_points_and_distinct_icons() {
    use cell_3d::effects::ops;
    let mut asset = super::super::tests::sample_particle_asset();
    for (nurbs, segments) in [(false, 1), (true, 4)] {
        let index = ops::add_scene_path(&mut asset, nurbs).unwrap();
        assert_eq!(asset.paths[index].segments.len(), segments);
    }
    let roots = build_tree_nodes(
        WidgetId::new_v4(),
        &asset,
        &ParticleSelection::Global,
        &Default::default(),
        "",
        &[],
    );
    let resources = roots.iter().find(|n| n.key == "group:resources").unwrap();
    let paths = resources
        .children
        .iter()
        .find(|n| n.key == "group:paths")
        .unwrap();
    assert_eq!(paths.children.len(), 2);
    for (row, (icon, subtitle)) in paths.children.iter().zip([
        ("cell/resources/curve-bezier", "Bézier · 2 点"),
        ("cell/resources/curve-nurbs", "NURBS · 5 点"),
    ]) {
        assert!(
            matches!(&row.icon, Some(TreeNodeIcon::Ref(key)) if key==&IconRef::from_static(icon))
        );
        assert_eq!(row.secondary.as_deref(), Some(subtitle));
    }
}

#[test]
fn hierarchy_drag_releases_on_captured_host_once_and_cancels_outside() {
    let mut tree = TreeView::new();
    let tree_id = tree.id();
    let keys = [
        "emitter:emitter_1",
        "resource:soft_particle",
        "audio:audio",
        "audio:chime",
    ];
    tree.set_roots(keys.map(|key| TreeNode::new(key).with_key(key)).into());
    let pending = Default::default();
    let mut host = EffectHierarchyDragHost::new(ScrollView::with_content(Box::new(tree)), pending);
    let drops = host.pending_drops.clone();
    let host_id = host.id();
    let bounds = math::Rect::from_min_max(Vec2::new(320., 0.), Vec2::new(680., 300.));
    let canvas = WidgetId::new_v4();
    let mut lease = 1;
    host.set_drop_geometry(Some((bounds, canvas, lease)));
    let size = Vec2::new(260., 200.);
    let mut scene = UiScene::new(host);
    scene.update(size, UiInput::default());
    for key in keys {
        let label = scene
            .with_widget(tree_id, |w| {
                w.as_any()
                    .downcast_ref::<TreeView>()
                    .unwrap()
                    .label_bounds_for_key(key)
                    .unwrap()
            })
            .unwrap();
        let start = (label.min + label.max) * 0.5;
        let pointer = |scene: &mut UiScene, position, down, released: bool| {
            scene
                .update(
                    size,
                    UiInput {
                        pointer: Some(eui::PointerState {
                            position,
                            pressed: !released,
                            released,
                        }),
                        pointer_pressed: down,
                        ..Default::default()
                    },
                )
                .actions
                .into_iter()
                .filter(|a| a.source == host_id && a.kind == UiActionKind::Custom)
                .count()
        };
        for (x, change_lease) in [(280., false), (480., true), (480., false)] {
            let end = Vec2::new(x, 100.);
            assert_eq!(pointer(&mut scene, start, true, false), 0);
            assert_eq!(
                pointer(&mut scene, start + Vec2::new(8., 0.), false, false),
                0
            );
            assert_eq!(pointer(&mut scene, end, false, false), 0);
            assert!(drops.borrow().is_empty());
            if change_lease {
                lease += 1;
                scene.with_widget_mut_preserving_structure(host_id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<EffectHierarchyDragHost>()
                        .unwrap()
                        .set_drop_geometry(Some((bounds, canvas, lease)));
                });
            }
            let expected = x > 320. && !change_lease;
            assert_eq!(pointer(&mut scene, end, false, true), usize::from(expected));
            assert_eq!(
                drops.borrow_mut().pop_front(),
                expected.then(|| (key.to_owned(), end))
            );
        }
    }
}

#[test]
fn system_rows_use_type_icons_after_filtering() {
    use cell_3d::effects::ops;
    let mut asset = ops::ParticlePreset::Fountain.build("mixed");
    let fire = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
    let fluid = ops::add_system(&mut asset, SystemTemplate::FluidSystem).unwrap();
    asset.systems[fluid].name = "浅池".into();
    asset.systems[fire].name = "营火".into();
    asset.systems[0].name = "上升火星".into();
    let owner = TreeView::new().id();
    for (index, icon) in [
        (fluid, "cell/resources/particle-fluid"),
        (fire, "cell/resources/particle-fire"),
        (0, "cell/resources/particle-classic"),
    ] {
        let name = &asset.systems[index].name;
        let rows = build_tree_nodes(
            owner,
            &asset,
            &ParticleSelection::Global,
            &ParticleVisibilityFilter::default(),
            name,
            &[],
        );
        let [row] = rows.as_slice() else {
            panic!("expected one matching system");
        };
        assert_eq!(&row.label, name);
        assert_eq!(row.key, ParticleSelection::System(index).key(&asset));
        assert!(row.expanded && !row.children.is_empty());
        assert!(matches!(&row.icon, Some(TreeNodeIcon::Ref(r)) if r.as_str() == icon));
    }
}

#[test]
fn fire_collider_shape_icons_keep_the_object_key_when_filtered() {
    use cell_3d::effects::{FireCollider, FireObject, ops};
    let mut asset = ops::ParticlePreset::Fountain.build("mixed");
    let index = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
    let id = asset.systems[index].id.clone();
    let cases = [
        (
            "sphere",
            FireColliderShape::Sphere { radius: 0.5 },
            "cell/resources/mesh-uv-sphere",
        ),
        (
            "box",
            FireColliderShape::Box { size: [1.; 3] },
            "cell/resources/mesh-box",
        ),
    ];
    for (name, shape, _) in cases {
        asset.systems[index]
            .fire_mut()
            .unwrap()
            .objects
            .push(FireObject::new(
                LocalId::new(name).unwrap(),
                name,
                FireObjectKind::Collider(FireCollider {
                    shape,
                    ..Default::default()
                }),
            ));
    }
    let owner = TreeView::new().id();
    let rows = build_tree_nodes(
        owner,
        &asset,
        &ParticleSelection::Global,
        &ParticleVisibilityFilter::default(),
        "碰撞体",
        &[],
    );
    // Searching for 碰撞体 also matches the independent resources folder.
    let resources = rows
        .iter()
        .find(|row| row.key == "group:resources")
        .unwrap();
    assert!(
        resources
            .children
            .iter()
            .any(|row| row.key == "group:colliders")
    );
    let key = ParticleSelection::System(index).key(&asset);
    let fire = rows.iter().find(|row| row.key == key).unwrap();
    assert_eq!(fire.children.len(), 2);
    for (row, (name, _, icon)) in fire.children.iter().zip(cases) {
        assert_eq!(row.key, object_key(&id, &LocalId::new(name).unwrap()));
        assert_eq!(row.secondary.as_deref(), Some("碰撞体"));
        assert!(matches!(&row.icon, Some(TreeNodeIcon::Ref(r)) if r.as_str() == icon));
    }
}

#[test]
fn generated_emitter_names_keep_the_original_binding_and_search_key() {
    use cell_3d::effects::ops;
    let mut asset = ops::ParticlePreset::Fountain.build("mixed");
    let index = ops::add_default_emitter(&mut asset).unwrap();
    let id = &asset.emitter(index).unwrap().id;
    let selection = ParticleSelection::Emitter(index);
    assert_eq!(emitter_name(&asset, id), "粒子发射器 2");
    assert_eq!(selection.key(&asset), format!("emitter:{}", id.as_str()));
    assert_eq!(
        emitter_name(&asset, &asset.emitter(0).unwrap().id),
        "water_jet"
    );
}

#[test]
fn fluid_visibility_and_baffle_selection_follow_the_system_after_reordering() {
    use cell_3d::{effects::ops, runtime::TimeSample};
    let mut asset = ops::ParticlePreset::Fountain.build("mixed");
    let i = ops::add_system(&mut asset, SystemTemplate::FluidSystem).unwrap();
    ops::duplicate_system(&mut asset, i).unwrap();
    let key = ParticleSelection::FluidBaffle(i).key(&asset);
    ops::move_system(&mut asset, i, 0).unwrap();
    let selected = ParticleSelection::from_key(&key, &asset).unwrap();
    assert_eq!(selected, ParticleSelection::FluidBaffle(0));
    let program = asset.compile().unwrap();
    let sample = || {
        program
            .evaluate(TimeSample::from_ticks(30., 0).unwrap(), &Default::default())
            .unwrap()
    };
    let mut filter = ParticleVisibilityFilter::default();
    assert!(filter.toggle_key(&ParticleSelection::System(0).key(&asset)));
    let mut frame = sample();
    assert_eq!(frame.fluid.len(), 2);
    filter.filter_frame(&mut frame, &selected, &asset);
    assert_eq!(frame.fluid.len(), 1);
    assert_ne!(frame.fluid[0].system, asset.systems[0].id);
    filter.solo = true;
    let mut frame = sample();
    filter.filter_frame(&mut frame, &selected, &asset);
    assert_eq!(frame.fluid.len(), 1);
    assert_eq!(frame.fluid[0].system, asset.systems[0].id);
    assert!(frame.particles.is_empty());
}

#[test]
fn copied_fire_objects_resolve_only_with_their_parent_identity() {
    use cell_3d::effects::ops;
    let mut asset = ops::ParticlePreset::Fountain.build("mixed");
    let first = ops::add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
    let copy = ops::duplicate_system(&mut asset, first).unwrap();
    let selection = ParticleSelection::FireObject(copy, 0);
    let key = selection.key(&asset);
    assert_ne!(ParticleSelection::FireObject(first, 0).key(&asset), key);
    let solo = ParticleVisibilityFilter {
        solo: true,
        ..Default::default()
    };
    assert!(solo.is_system_visible(copy, &selection, &asset));
    assert!(!solo.is_system_visible(first, &selection, &asset));
    assert!(!solo.is_emitter_visible(&asset.emitter(0).unwrap().id, &selection, &asset));
    asset.systems.swap(first, copy);
    assert_eq!(
        ParticleSelection::from_key(&key, &asset),
        Some(ParticleSelection::FireObject(first, 0))
    );
    ops::delete_system(&mut asset, first).unwrap();
    assert_eq!(ParticleSelection::from_key(&key, &asset), None);
}

#[test]
fn fire_diagnostics_are_selectable_in_the_narrow_hierarchy() {
    let (root, mut panel) = ParticleHierarchyPanel::new();
    let mut scene = UiScene::from_boxed(root);
    let size = Vec2::new(220., 500.);
    scene.update(size, UiInput::default());
    panel.sync_fire_controls(&mut scene, Some((1, true, true, "阴影", "预热 0.5s")));
    scene.update(size, UiInput::default());
    let mut edge = 0.;
    for id in [
        panel.fire_buttons[0],
        panel.fire_buttons[1],
        panel.fire_debug,
        panel.fire_warmup,
    ] {
        let rect = scene.with_widget(id, Widget::bounds).unwrap();
        assert!(
            rect.min.x >= edge && rect.width() > 20. && rect.max.x <= size.x,
            "{rect:?}"
        );
        edge = rect.max.x;
    }
    for (id, selected) in [(panel.fire_debug, 6), (panel.fire_warmup, 1)] {
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .selected()),
            Some(Some(selected))
        );
    }
}

#[test]
fn hierarchy_panel_lays_out_search_toolbar_and_tree_without_overlap() {
    let (root, panel) = ParticleHierarchyPanel::new();
    let mut scene = UiScene::from_boxed(root);
    for width in [220., 300.] {
        let size = Vec2::new(width, 500.);
        scene.update(size, UiInput::default());

        let search = scene.with_widget(panel.search, Widget::bounds).unwrap();
        let systems = [panel.add_particle, panel.add_fire, panel.add_fluid]
            .map(|id| scene.with_widget(id, Widget::bounds).unwrap());
        assert!(systems[0].min.y >= search.max.y && systems[0].max.x <= systems[1].min.x);
        assert!(systems[1].max.x <= systems[2].min.x && systems[2].max.x <= width);
        let buttons: Vec<_> = [
            panel.solo,
            panel.show_all,
            panel.add_emitter,
            panel.add_path,
            panel.add_anchor,
        ]
        .into_iter()
        .map(|id| scene.with_widget(id, Widget::bounds).unwrap())
        .collect();
        let tree = scene.with_widget(panel.tree, Widget::bounds).unwrap();
        let footer = scene.with_widget(panel.footer, Widget::bounds).unwrap();

        assert!(search.width() > 100. && search.height() >= 20.);
        for (i, btn) in buttons.iter().enumerate() {
            assert!(
                btn.min.y >= systems[1].max.y,
                "button {i} overlaps system buttons: {btn:?} vs {systems:?}"
            );
            assert!(
                (btn.min.y - buttons[0].min.y).abs() < 0.5,
                "button {i} not on same toolbar row: {btn:?} vs {:?}",
                buttons[0]
            );
            assert!(btn.width() > 0. && btn.height() >= 18.);
            if i > 0 {
                assert!(
                    btn.min.x >= buttons[i - 1].max.x - 0.5,
                    "button {i} overlaps previous button: {btn:?} vs {:?}",
                    buttons[i - 1]
                );
            }
        }
        let toolbar_bottom = buttons.iter().map(|b| b.max.y).fold(0.0_f32, f32::max);
        let scroll = scene
            .with_widget(panel.drag_host, |w| {
                w.as_any()
                    .downcast_ref::<EffectHierarchyDragHost>()
                    .unwrap()
                    .scroll
                    .bounds()
            })
            .expect("hierarchy scroll view");
        assert!(
            scroll.min.y >= toolbar_bottom,
            "scroll overlaps toolbar: {scroll:?} vs toolbar_bottom={toolbar_bottom}"
        );
        assert!(
            scroll.max.y <= footer.min.y + 0.5,
            "scroll overlaps footer: {scroll:?} vs {footer:?}"
        );
        assert!(
            scroll.height() > 350.,
            "scroll/tree area should fill remaining space, got height={}",
            scroll.height()
        );
        assert!(
            tree.min.y >= toolbar_bottom,
            "tree overlaps toolbar: {tree:?} vs toolbar_bottom={toolbar_bottom}"
        );
    }
}
