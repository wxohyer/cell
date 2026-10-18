//! CPU input/layout proof over exact frozen current UI assets and real Runtime owners.
use super::*;
use crate::{
    run_compile::RunEntryKind,
    run_input::{FrozenRunInput, RunReadPolicy},
};
use ui_editor::layout_document::IntoStoredSlot;
use ui_editor::layout_document::{LayoutDocument, UiLayoutNode};
use ui_editor::resource_instance::UiResourceInstance;
fn fixture() -> (
    RuntimeUiHost,
    RunSession,
    OwnerHandle,
    Vec<RuntimeUiStaticChildPlan>,
    UiNodeId,
) {
    fixture_mode(false)
}
fn fixture_mode(
    with_contents: bool,
) -> (
    RuntimeUiHost,
    RunSession,
    OwnerHandle,
    Vec<RuntimeUiStaticChildPlan>,
    UiNodeId,
) {
    fixture_setup(with_contents, false, false)
}
fn fixture_setup(
    with_contents: bool,
    wheels: bool,
    protected: bool,
) -> (
    RuntimeUiHost,
    RunSession,
    OwnerHandle,
    Vec<RuntimeUiStaticChildPlan>,
    UiNodeId,
) {
    let mut ids = SystemIdGenerator;
    let project = ids.generate();
    let asset = ids.generate();
    let child_asset = ids.generate();
    let registry = WidgetFactoryRegistry::default();
    let mut child = LayoutDocument::new(
        "child",
        UiLayoutNode::new(if wheels {
            "ScrollView"
        } else if with_contents {
            "VBox"
        } else {
            "TextInput"
        }),
    );
    if protected {
        child
            .nodes
            .get_mut(&child.root)
            .unwrap()
            .attributes
            .insert("password".into(), "true".into());
    }
    let slot = ids.generate();
    if with_contents {
        child.public_slots.insert(
            slot,
            ui_editor::resource_instance::UiPublicSlot {
                id: slot,
                name: "Body".into(),
                target: child.root,
                layout: ui_editor::resource_instance::UiSlotLayout::Linear,
                cardinality: ui_editor::resource_instance::UiSlotCardinality::Multiple,
            },
        );
    }
    let mut field = child.root;
    let mut parent = LayoutDocument::new(
        "parent",
        UiLayoutNode::new(if wheels { "ScrollView" } else { "HBox" }),
    );
    let parent_target = if wheels {
        let content = UiLayoutNode::new("OverlayPanel");
        let root = content.id;
        // OneChild documents must be constructed atomically before validation.
        parent.nodes.insert(root, content);
        parent.nodes.get_mut(&parent.root).unwrap().children.push(
            ui_editor::layout_document::ChildLink {
                child: root,
                slot: ui_editor::layout_document::StoredSlot::Content {},
                public_slot: None,
            },
        );
        let body = UiLayoutNode::new("OverlayPanel");
        let body_id = body.id;
        child.nodes.insert(body_id, body);
        child.nodes.get_mut(&child.root).unwrap().children.push(
            ui_editor::layout_document::ChildLink {
                child: body_id,
                slot: ui_editor::layout_document::StoredSlot::Content {},
                public_slot: None,
            },
        );
        let mut label = UiLayoutNode::new("Label");
        label.text = "Scrollable frozen child".into();
        field = label.id;
        child
            .add_node(
                body_id,
                0,
                label,
                eui::OverlaySlot {
                    item: eui::ItemLayout {
                        size: eui::LayoutSize {
                            width: eui::LayoutLength::Pixels(220.),
                            height: eui::LayoutLength::Pixels(1000.),
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                }
                .into_stored(),
                &registry,
                Default::default(),
            )
            .unwrap();
        root
    } else {
        parent.root
    };
    for i in 0..2 {
        let mut node = UiLayoutNode::new("ResourceInstance");
        node.resource_instance = Some(UiResourceInstance {
            instance: ids.generate(),
            resource: cell_project::ProjectDomainAssetReference {
                asset: child_asset,
                expected_kind: Some(db::AssetKind::Custom("ui".into())),
                pinned_revision: None,
            },
            properties: Default::default(),
        });
        if with_contents {
            let content = UiLayoutNode::new("TextInput");
            if i == 0 {
                field = content.id;
            }
            node.children.push(ui_editor::layout_document::ChildLink {
                child: content.id,
                public_slot: Some(slot),
                slot: eui::LinearSlot {
                    grow: 1.,
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                }
                .into_stored(),
            });
            parent.nodes.insert(content.id, content);
        }
        if with_contents {
            let id = node.id;
            parent.nodes.insert(id, node);
            parent.nodes.get_mut(&parent.root).unwrap().children.push(
                ui_editor::layout_document::ChildLink {
                    child: id,
                    public_slot: None,
                    slot: eui::LinearSlot {
                        grow: 1.,
                        cross_align: eui::Align::Stretch,
                        ..Default::default()
                    }
                    .into_stored(),
                },
            );
            continue;
        }
        parent
            .add_node(
                parent_target,
                i,
                node,
                if wheels {
                    eui::OverlaySlot {
                        item: eui::ItemLayout {
                            margin: eui::Insets {
                                left: i as f32 * 260.,
                                ..Default::default()
                            },
                            size: eui::LayoutSize {
                                width: eui::LayoutLength::Pixels(250.),
                                height: eui::LayoutLength::Pixels(700.),
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                    .into_stored()
                } else {
                    eui::LinearSlot {
                        grow: 1.,
                        cross_align: eui::Align::Stretch,
                        ..Default::default()
                    }
                    .into_stored()
                },
                &registry,
                Default::default(),
            )
            .unwrap();
    }
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut assets = BTreeMap::new();
    for (id, doc) in [(asset, parent), (child_asset, child)] {
        let key = FrozenAssetKey {
            asset: id,
            pinned: None,
        };
        let bytes = adapter.encode_layout(&doc).unwrap();
        let fingerprint = db::BlobId::for_bytes(&bytes);
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(format!("{}.eui", id.into_raw())).unwrap(),
                kind: db::AssetKind::Custom("ui".into()),
                domain: "cell.ui".into(),
                saved_revision: None,
                author_revision: Some(0),
                dirty: false,
                bytes: Arc::new(bytes),
                fingerprint,
                references: vec![],
                blobs: Default::default(),
            },
        );
    }
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let fingerprint = assets[&key].fingerprint;
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(1),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        assets,
        fingerprint,
        floating: BTreeMap::from([
            (asset, key),
            (
                child_asset,
                FrozenAssetKey {
                    asset: child_asset,
                    pinned: None,
                },
            ),
        ]),
        payload_bytes_limit: 64 * 1024 * 1024,
        author_cursor: None,
    });
    let resources = frozen
        .assets
        .keys()
        .map(|key| frozen_reference(&frozen, key.asset, key.pinned).unwrap())
        .collect::<Vec<_>>();
    let input = Arc::new(PreparedRunInput {
        compiled: cell_publish::compile::CompiledRunInput {
            library_catalog: Arc::new(crate::builtin_function_libraries::catalog().to_vec()),
            frozen,
            entry: RunEntryKind::Ui,
            programs: Default::default(),
            resources: resources.clone(),
            compiler_fingerprint: fingerprint,
            binding_plans: Default::default(),
        },
        function_libraries: Arc::default(),
        sync_functions: Default::default(),
        trial_graph: None,
        scenes: Default::default(),
    });
    let mut host = RuntimeUiHost::new(
        input,
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(resources).unwrap();
    let app = session.create_owner(OwnerKind::Application, None).unwrap();
    session.prepare_owner(app, &mut host).unwrap();
    session.mount_owner(app, &mut host).unwrap();
    let resource = frozen_reference(&host.input.frozen, asset, None).unwrap();
    let root = host
        .prepare_instance(&mut session, app, resource, Default::default())
        .unwrap();
    host.set_region_size("main", Vec2::new(600., 300.)).unwrap();
    host.mount_prepared(&mut session, root, "main").unwrap();
    let plans = host.static_child_plans(root).unwrap();
    (host, session, root, plans, field)
}
fn children(
    host: &mut RuntimeUiHost,
    session: &mut RunSession,
    root: OwnerHandle,
    plans: &[RuntimeUiStaticChildPlan],
) -> Vec<OwnerHandle> {
    let mut result = vec![];
    for plan in plans {
        let child = session.create_owner(OwnerKind::Ui, Some(root)).unwrap();
        host.stage_static_child(child, root, plan).unwrap();
        session.prepare_owner(child, host).unwrap();
        let asset = host.input.frozen.assets[&plan.key].clone();
        let sources = host.prepare_asset(child, &asset).unwrap();
        let mut objects = vec![];
        for source in sources {
            objects.push((
                source,
                session.register_local_object(child, source).unwrap(),
            ));
        }
        host.bind_objects(child, &objects).unwrap();
        session.mount_owner(child, host).unwrap();
        result.push(child);
    }
    host.children_ready(root).unwrap();
    host.arrange(root, Vec2::new(600., 300.)).unwrap();
    result
}
fn pointer(
    host: &mut RuntimeUiHost,
    session: &mut RunSession,
    root: OwnerHandle,
    point: Vec2,
    down: bool,
) {
    let lease = host.input_lease(root).unwrap();
    let before_capture = host.input_captures();
    let views = host.mounted_content_geometry();
    host.update_with_lease(
        session,
        Vec2::new(600., 300.),
        UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed: down,
                released: !down,
            }),
            pointer_pressed: down,
            window_focused: Some(true),
            ..Default::default()
        },
        None,
        lease,
    ).unwrap_or_else(|error| panic!("pointer down={down} point={point:?}: {error:?}; before={before_capture:?} views={views:?}; capture={:?} retired={:?} current={:?}",host.input_captures(),host.invalidated_capture_owners(),host.input_lease(root)));
}
#[test]
fn two_resource_instances_keep_private_state_and_real_input_separate() {
    let (mut host, mut session, root, plans, field) = fixture();
    let child = children(&mut host, &mut session, root, &plans);
    assert_ne!(child[0], child[1]);
    assert_ne!(
        host.widget_handle(child[0], field).unwrap(),
        host.widget_handle(child[1], field).unwrap()
    );
    assert_eq!(host.driver(root).unwrap().node_ids().len(), 3);
    let a = host.mount_rect(child[0]).unwrap();
    let b = host.mount_rect(child[1]).unwrap();
    assert!(a.width() > 0. && b.width() > 0.);
    assert!(a.max.x <= b.min.x || b.max.x <= a.min.x);
    let point = (a.min + a.max) * 0.5;
    pointer(&mut host, &mut session, root, point, true);
    pointer(&mut host, &mut session, root, point, false);
    let lease = host.input_lease(root).unwrap();
    host.update_with_lease(
        &mut session,
        Vec2::new(600., 300.),
        UiInput {
            window_focused: Some(true),
            ..Default::default()
        },
        Some(UiEventKind::Text(eui::UiTextEvent { text: "A".into() })),
        lease,
    )
    .unwrap();
    assert_eq!(host.driver(child[0]).unwrap().get_text(field).unwrap(), "A");
    assert_eq!(host.driver(child[1]).unwrap().get_text(field).unwrap(), "");
    let old = host.input_lease(child[0]).unwrap();
    let point = (b.min + b.max) * 0.5;
    let lease = host.input_lease(root).unwrap();
    let frame = host
        .update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput::default(),
            Some(UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., 24.),
            })),
            lease,
        )
        .unwrap();
    assert!(frame.events.is_empty());
    assert!(
        frame.frame.ime_position.is_some(),
        "passive sibling input retains the focused editor's IME rectangle"
    );
    assert_eq!(host.effective_focused_owner(root), Some(child[0]));
    assert_eq!(host.input_lease(child[0]).unwrap(), old);
    assert!(host.scene(child[0]).unwrap().is_window_focused());
    assert!(!host.scene(child[1]).unwrap().is_window_focused());
    pointer(&mut host, &mut session, root, point, true);
    pointer(&mut host, &mut session, root, point, false);
    assert_ne!(host.input_lease(child[0]).unwrap(), old);
    assert_eq!(host.effective_focused_owner(root), Some(child[1]));
    assert!(!host.scene(child[0]).unwrap().is_window_focused());
    session.close_owner(child[0], &mut host).unwrap();
    assert!(host.input_lease(child[0]).is_err());
    assert!(
        host.update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            Some(UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., 24.)
            })),
            old
        )
        .is_err()
    );
    assert!(host.driver(child[1]).is_ok());
}
#[test]
fn composition_cycle_and_aggregate_node_budget_reject_before_mount() {
    let (mut host, mut session, root, plans, _) = fixture();
    host.set_node_budget(3);
    let child = session.create_owner(OwnerKind::Ui, Some(root)).unwrap();
    host.stage_static_child(child, root, &plans[0]).unwrap();
    session.prepare_owner(child, &mut host).unwrap();
    let asset = host.input.frozen.assets[&plans[0].key].clone();
    assert!(
        host.prepare_asset(child, &asset)
            .unwrap_err()
            .contains("Budget")
    );
    assert_eq!(host.instance_count(), 1);
    let mut cycle = plans[0].clone();
    cycle.key = host.owner_asset(root).unwrap();
    let other = session.create_owner(OwnerKind::Ui, Some(root)).unwrap();
    assert!(host.stage_static_child(other, root, &cycle).is_err());
}

#[test]
fn public_slot_contents_keep_caller_model_owner_and_switch_one_real_focus() {
    let (mut host, mut session, root, plans, field) = fixture_mode(true);
    let child = children(&mut host, &mut session, root, &plans);
    assert_eq!(host.driver(root).unwrap().node_ids().len(), 5);
    assert!(host.widget_handle(root, field).is_ok());
    assert!(host.widget_handle(child[0], field).is_err());
    // Plans use persistent-key ordering; authored sibling order is not ID order.
    let a_index = plans
        .iter()
        .position(|plan| plan.contents[0].child == field)
        .unwrap();
    let b_index = 1 - a_index;
    let other = plans[b_index].contents[0].child;
    let a = host.mount_rect(child[a_index]).unwrap();
    let b = host.mount_rect(child[b_index]).unwrap();
    let bounds = host
        .observe_automation(root)
        .unwrap()
        .nodes
        .into_iter()
        .find(|node| node.source == field)
        .unwrap()
        .bounds;
    let point = (bounds.min + bounds.max) * 0.5;
    pointer(&mut host, &mut session, root, point, true);
    pointer(&mut host, &mut session, root, point, false);
    assert_eq!(host.driver(root).unwrap().current_view(), field);
    let lease = host.input_lease(root).unwrap();
    let frame = host
        .update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            Some(UiEventKind::Text(eui::UiTextEvent {
                text: "caller A".into(),
            })),
            lease,
        )
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    assert_eq!(frame.events[0].source, field);
    assert_eq!(
        host.driver(root).unwrap().get_text(field).unwrap(),
        "caller A"
    );
    assert_eq!(host.driver(root).unwrap().get_text(other).unwrap(), "");
    let old = host.input_lease(root).unwrap();
    let bounds = host
        .observe_automation(root)
        .unwrap()
        .nodes
        .into_iter()
        .find(|node| node.source == other)
        .unwrap()
        .bounds;
    assert!(bounds.min.x >= b.min.x && bounds.max.x <= b.max.x);
    let point = (bounds.min + bounds.max) * 0.5;
    pointer(&mut host, &mut session, root, point, true);
    pointer(&mut host, &mut session, root, point, false);
    assert_ne!(host.input_lease(root).unwrap(), old);
    assert_eq!(host.driver(root).unwrap().current_view(), other);
    assert!(
        !host
            .driver(root)
            .unwrap()
            .view_scene(field)
            .unwrap()
            .is_window_focused()
    );
    assert!(
        host.driver(root)
            .unwrap()
            .view_scene(other)
            .unwrap()
            .is_window_focused()
    );
    assert!(
        host.update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput::default(),
            Some(UiEventKind::Text(eui::UiTextEvent {
                text: "stale".into()
            })),
            old
        )
        .is_err()
    );
    let observation = host.observe_automation(root).unwrap();
    let node = observation
        .nodes
        .iter()
        .find(|n| n.source == field)
        .unwrap();
    assert!(node.visible);
    assert!(node.bounds.min.x >= a.min.x && node.bounds.max.x <= a.max.x);
    host.driver_mut(root)
        .unwrap()
        .set_text(field, "VM parent setter")
        .unwrap();
    host.arrange(root, Vec2::new(600., 300.)).unwrap();
    assert_eq!(
        host.driver(root).unwrap().get_text(field).unwrap(),
        "VM parent setter"
    );
    assert_eq!(host.driver(root).unwrap().get_text(other).unwrap(), "");
}
#[test]
fn fresh_virtual_ax_routes_once_to_exact_child_and_retired_target_cannot_hit_sibling() {
    let (mut host, mut session, root, plans, field) = fixture();
    let child = children(&mut host, &mut session, root, &plans);
    host.focus_composed_root(root).unwrap();
    host.driver_mut(root).unwrap().set_host_focus(true).unwrap();
    fn fields(node: &eui::SemanticsNode, output: &mut Vec<eui::WidgetId>) {
        if node.semantics.role == eui::SemanticsRole::TextInput {
            output.push(node.id);
        }
        for child in &node.children {
            fields(child, output);
        }
    }
    let mut ids = vec![];
    fields(
        &host.scene(root).unwrap().semantics_tree().unwrap(),
        &mut ids,
    );
    assert_eq!(ids.len(), 2);
    let old = ids[0];
    let source = host.driver(root).unwrap().input_lease();
    host.driver_mut(root)
        .unwrap()
        .perform_proxy_semantics(
            Vec2::new(600., 300.),
            old,
            eui::SemanticsAction::SetValue("AX A".into()),
            source,
        )
        .unwrap();
    let lease = host.input_lease(root).unwrap();
    let frame = host
        .update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            lease,
        )
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    let changed = child
        .iter()
        .copied()
        .find(|owner| host.driver(*owner).unwrap().get_text(field).unwrap() == "AX A")
        .unwrap();
    let sibling = child
        .iter()
        .copied()
        .find(|owner| *owner != changed)
        .unwrap();
    assert_eq!(host.driver(sibling).unwrap().get_text(field).unwrap(), "");
    session.close_owner(changed, &mut host).unwrap();
    host.arrange(root, Vec2::new(600., 300.)).unwrap();
    let source = host.driver(root).unwrap().input_lease();
    host.driver_mut(root).unwrap().set_host_focus(true).unwrap();
    let result = host
        .driver_mut(root)
        .unwrap()
        .perform_proxy_semantics(
            Vec2::new(600., 300.),
            old,
            eui::SemanticsAction::SetValue("stale".into()),
            source,
        )
        .unwrap();
    assert!(result.events.is_empty());
    assert_eq!(host.driver(sibling).unwrap().get_text(field).unwrap(), "");
}

#[test]
fn mounted_resource_views_settle_without_cross_view_repaint_feedback() {
    let (mut host, mut session, root, plans, _) = fixture_mode(true);
    let child = children(&mut host, &mut session, root, &plans);
    host.refresh_resource_views(root).unwrap();
    host.refresh_resource_views(root).unwrap();
    let before = std::iter::once(root)
        .chain(child.iter().copied())
        .map(|owner| (owner, host.driver(owner).unwrap().paint_revision()))
        .collect::<Vec<_>>();
    host.refresh_resource_views(root).unwrap();
    for (owner, stamp) in before {
        assert_eq!(
            host.driver(owner).unwrap().paint_revision(),
            stamp,
            "a static resource projection must not invalidate itself through another caller partition"
        );
    }
    for geometry in host.mounted_content_geometry() {
        assert!(geometry.bounds.width() > 0.);
        assert!(geometry.bounds.height() > 0.);
    }
}

#[test]
fn resource_wheel_consumes_in_child_then_bubbles_at_boundary_without_focus_transfer() {
    let (mut host, mut session, root, plans, _) = fixture_setup(false, true, false);
    let children = children(&mut host, &mut session, root, &plans);
    let child = children[0];
    let bounds = host.mount_rect(child).unwrap();
    let point = bounds.min + Vec2::new(50., 50.);
    let offset = |host: &RuntimeUiHost, owner| {
        let driver = host.driver(owner).unwrap();
        let id = driver.widget_for(driver.main_view()).unwrap();
        host.scene(owner)
            .unwrap()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
                    .y
            })
            .unwrap()
    };
    let wheel = |host: &mut RuntimeUiHost, session: &mut RunSession, delta| {
        let lease = host.input_lease(root).unwrap();
        host.update_with_lease(
            session,
            Vec2::new(600., 300.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            Some(UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., delta),
            })),
            lease,
        )
        .unwrap()
    };
    let frame = wheel(&mut host, &mut session, 2000.);
    assert!(frame.frame.wheel_consumed);
    assert!(offset(&host, child) > 0.);
    assert_eq!(
        offset(&host, root),
        0.,
        "child consumed; parent must not also scroll"
    );
    let focused = host.effective_focused_owner(root);
    let other_before = offset(&host, children[1]);
    let frame = wheel(&mut host, &mut session, 40.);
    assert!(frame.frame.wheel_consumed);
    assert!(
        offset(&host, root) > 0.,
        "child at boundary returns wheel to its actual parent"
    );
    assert_eq!(offset(&host, children[1]), other_before);
    assert_eq!(host.effective_focused_owner(root), focused);
}

#[test]
fn keyboard_navigation_uses_real_resource_order_and_retires_closed_or_hidden_focus() {
    let (mut host, mut session, root, plans, field) = fixture();
    let children = children(&mut host, &mut session, root, &plans);
    let navigate = |host: &mut RuntimeUiHost, session: &mut RunSession, direction| {
        let lease = host.input_lease(root).unwrap();
        host.update_with_lease(
            session,
            Vec2::new(600., 300.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            Some(UiEventKind::FocusNavigation(direction)),
            lease,
        )
        .unwrap()
    };
    assert!(navigate(&mut host, &mut session, input::UiFocusNavigation::Next).navigation_consumed);
    let first = host.effective_focused_owner(root).unwrap();
    let expected = children
        .iter()
        .copied()
        .min_by(|a, b| {
            host.mount_rect(*a)
                .unwrap()
                .min
                .x
                .total_cmp(&host.mount_rect(*b).unwrap().min.x)
        })
        .unwrap();
    assert_eq!(first, expected);
    host.driver_mut(first)
        .unwrap()
        .set_text(field, "A")
        .unwrap();
    let old = host.input_lease(first).unwrap();
    assert!(navigate(&mut host, &mut session, input::UiFocusNavigation::Next).navigation_consumed);
    let second = host.effective_focused_owner(root).unwrap();
    assert_ne!(first, second);
    assert_eq!(host.driver(first).unwrap().get_text(field).unwrap(), "A");
    assert_eq!(host.driver(second).unwrap().get_text(field).unwrap(), "");
    assert_ne!(host.input_lease(first).unwrap(), old);
    assert!(
        navigate(&mut host, &mut session, input::UiFocusNavigation::Previous).navigation_consumed
    );
    assert_eq!(host.effective_focused_owner(root), Some(first));
    assert!(
        !navigate(&mut host, &mut session, input::UiFocusNavigation::Previous).navigation_consumed,
        "the outer ring remains available before the first real control"
    );
    host.driver_mut(second)
        .unwrap()
        .set_visible(field, false)
        .unwrap();
    host.arrange(root, Vec2::new(600., 300.)).unwrap();
    assert!(!navigate(&mut host, &mut session, input::UiFocusNavigation::Next).navigation_consumed);
    let closed_lease = host.input_lease(second).unwrap();
    session.close_owner(second, &mut host).unwrap();
    assert!(
        host.update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput::default(),
            Some(UiEventKind::FocusNavigation(input::UiFocusNavigation::Next)),
            closed_lease
        )
        .is_err()
    );
}

#[test]
fn keyboard_navigation_skips_disabled_controls_and_focuses_protected_without_reading_values() {
    let (mut host, mut session, root, plans, field) = fixture_setup(false, false, true);
    let children = children(&mut host, &mut session, root, &plans);
    let first = children
        .iter()
        .copied()
        .min_by(|a, b| {
            host.mount_rect(*a)
                .unwrap()
                .min
                .x
                .total_cmp(&host.mount_rect(*b).unwrap().min.x)
        })
        .unwrap();
    let enabled = children
        .iter()
        .copied()
        .find(|owner| *owner != first)
        .unwrap();
    host.driver_mut(first)
        .unwrap()
        .set_enabled(field, false)
        .unwrap();
    let lease = host.input_lease(root).unwrap();
    let frame = host
        .update_with_lease(
            &mut session,
            Vec2::new(600., 300.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            Some(UiEventKind::FocusNavigation(input::UiFocusNavigation::Next)),
            lease,
        )
        .unwrap();
    assert!(frame.navigation_consumed);
    assert_eq!(host.effective_focused_owner(root), Some(enabled));
    assert!(host.driver(enabled).unwrap().get_text(field).is_err());
    assert!(
        host.driver(enabled)
            .unwrap()
            .observe_automation()
            .unwrap()
            .nodes
            .iter()
            .all(|node| node.value.is_none())
    );
}

#[test]
fn native_accessibility_projects_real_nested_ui_and_rejects_resized_source_actions() {
    let (mut host, mut session, root, plans, field) = fixture();
    let children = children(&mut host, &mut session, root, &plans);
    let bounds = math::Rect::from_min_max(Vec2::new(50., 100.), Vec2::new(650., 400.));
    let tree = host.semantics_tree_in_regions(&[(root, bounds)]).unwrap();
    fn fields(node: &eui::SemanticsNode, out: &mut Vec<eui::WidgetId>) {
        if node.semantics.role == eui::SemanticsRole::TextInput {
            out.push(node.id);
        }
        for child in &node.children {
            fields(child, out);
        }
    }
    let mut targets = Vec::new();
    fields(&tree, &mut targets);
    assert_eq!(targets.len(), 2);
    assert_ne!(targets[0], targets[1]);
    host.queue_accessibility_action_after_input(
        eui::SemanticsActionRequest {
            target: targets[0],
            action: eui::SemanticsAction::SetValue("真实子UI".into()),
        },
        0,
    )
    .unwrap();
    let mut collector = input::UiInputCollector::default();
    let frame = collector.next_frame_with_delta(None, 0.);
    host.update_input_frame_in_region(&mut session, root, bounds, &frame, true)
        .unwrap();
    assert_eq!(
        children
            .iter()
            .filter(|owner| host.driver(**owner).unwrap().get_text(field).unwrap() == "真实子UI")
            .count(),
        1
    );
    let before = children
        .iter()
        .map(|owner| host.driver(*owner).unwrap().get_text(field).unwrap())
        .collect::<Vec<_>>();
    let current = host.semantics_tree_in_regions(&[(root, bounds)]).unwrap();
    let mut targets = Vec::new();
    fields(&current, &mut targets);
    host.queue_accessibility_action_after_input(
        eui::SemanticsActionRequest {
            target: targets[0],
            action: eui::SemanticsAction::SetValue("过期动作".into()),
        },
        0,
    )
    .unwrap();
    host.set_region_size("main", Vec2::new(700., 300.)).unwrap();
    host.update_input_frame_in_region(
        &mut session,
        root,
        math::Rect::from_min_max(bounds.min, bounds.min + Vec2::new(700., 300.)),
        &collector.next_frame_with_delta(None, 0.),
        true,
    )
    .unwrap();
    assert_eq!(
        children
            .iter()
            .map(|owner| host.driver(*owner).unwrap().get_text(field).unwrap())
            .collect::<Vec<_>>(),
        before
    );
}
